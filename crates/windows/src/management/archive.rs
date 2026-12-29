use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const TAR: &str = "filesystem.tar";
const META: &str = "metadata.json";
const SUM: &str = "SHA256SUMS";
pub(super) const BAD: Failure = Failure {
    stage: "backup",
    reason: "backup.invalid",
    message: "备份不完整或校验失败，请保留原实例并检查备份文件",
    code: 1,
};
const IO: Failure = Failure {
    stage: "backup",
    reason: "backup.io",
    message: "备份读写失败，请检查目录权限和剩余空间",
    code: 1,
};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Metadata {
    schema: u8,
    tool: String,
    created: u64,
    distro: String,
    registration: String,
    pub version: u32,
    pub bytes: u64,
    pub sha256: String,
}
fn open(p: &Path) -> Result<File> {
    if !fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) {
        return Err(BAD);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        if fs::symlink_metadata(p).map_err(|_| BAD)?.file_attributes() & 0x400 != 0 {
            return Err(BAD);
        }
        File::options()
            .read(true)
            .share_mode(1)
            .open(p)
            .map_err(|_| BAD)
    }
    #[cfg(not(windows))]
    File::open(p).map_err(|_| BAD)
}
fn read_small(p: &Path) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    open(p)?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD)?;
    if bytes.len() > 65536 {
        return Err(BAD);
    }
    Ok(bytes)
}
fn write(p: &Path, data: &[u8]) -> Result<()> {
    let mut f = File::create_new(p).map_err(|_| IO)?;
    f.write_all(data).and_then(|_| f.sync_all()).map_err(|_| IO)
}
fn checksums(meta: &Metadata, raw: &[u8]) -> String {
    format!(
        "{}  {TAR}\n{:x}  {META}\n",
        meta.sha256,
        Sha256::digest(raw)
    )
}
pub(super) fn read(dir: &Path) -> Result<Metadata> {
    let raw = read_small(&dir.join(META))?;
    let m: Metadata = serde_json::from_slice(&raw).map_err(|_| BAD)?;
    if m.schema != 1
        || !matches!(m.version, 1 | 2)
        || m.bytes == 0
        || m.sha256.len() != 64
        || !m.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        || read_small(&dir.join(SUM))? != checksums(&m, &raw).as_bytes()
        || open(&dir.join(TAR))?.metadata().map_err(|_| BAD)?.len() != m.bytes
    {
        return Err(BAD);
    }
    Ok(m)
}
fn hash(file: &mut File) -> Result<(u64, String)> {
    let mut h = Sha256::new();
    let n = io::copy(file, &mut h).map_err(|_| IO)?;
    Ok((n, format!("{:x}", h.finalize())))
}
pub(super) fn verify(dir: &Path) -> Result<(Metadata, File)> {
    let m = read(dir)?;
    let mut file = open(&dir.join(TAR))?;
    stage("核对 SHA256 和 TAR 结构");
    let (size, digest) = hash(&mut file)?;
    if size != m.bytes || digest != m.sha256 || size % 512 != 0 {
        return Err(BAD);
    }
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::End(-1024)).map_err(|_| BAD)?;
    let mut end = [0; 1024];
    file.read_exact(&mut end).map_err(|_| BAD)?;
    if end != [0; 1024] {
        return Err(BAD);
    }
    file.rewind().map_err(|_| BAD)?;
    let mut archive = tar::Archive::new(&mut file);
    let mut entries = archive.entries_with_seek().map_err(|_| BAD)?;
    let mut nonempty = false;
    for entry in &mut entries {
        let e = entry.map_err(|_| BAD)?;
        if e.raw_file_position()
            .saturating_add(e.header().entry_size().map_err(|_| BAD)?)
            > size - 1024
        {
            return Err(BAD);
        }
        nonempty = true;
    }
    if !nonempty {
        return Err(BAD);
    }
    Ok((m, file))
}
pub(super) fn create(
    root: &Path,
    item: &Instance,
    export: impl FnOnce(&Path) -> Result<()>,
) -> Result<(std::path::PathBuf, Metadata)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| IO)?
        .as_secs();
    let temp = tempfile::Builder::new()
        .prefix(".partial-")
        .tempdir_in(root)
        .map_err(|_| IO)?;
    let dir = temp.path();
    let tar = dir.join(TAR);
    export(&tar)?;
    File::options()
        .write(true)
        .open(&tar)
        .and_then(|f| f.sync_all())
        .map_err(|_| IO)?;
    stage("生成备份摘要");
    let (bytes, sha256) = hash(&mut open(&tar)?)?;
    let m = Metadata {
        schema: 1,
        tool: env!("CARGO_PKG_VERSION").into(),
        created: now,
        distro: item.name.clone(),
        registration: item.id.clone(),
        version: item.version,
        bytes,
        sha256,
    };
    let raw = serde_json::to_vec_pretty(&m).map_err(|_| IO)?;
    write(&dir.join(META), &raw)?;
    write(&dir.join(SUM), checksums(&m, &raw).as_bytes())?;
    let name = dir.file_name().and_then(|s| s.to_str()).ok_or(IO)?;
    let dest = root.join(format!(
        "backup-{now}-{}",
        name.trim_start_matches(".partial-")
    ));
    if dest.try_exists().map_err(|_| IO)? {
        return Err(IO);
    }
    // Move the directory only after closing verification handles on Windows.
    if verify(dir)?.0 != m {
        return Err(BAD);
    }
    fs::rename(dir, &dest).map_err(|_| IO)?;
    let _ = temp.keep();
    if read(&dest)? != m {
        return Err(BAD);
    }
    Ok((dest, m))
}

// Deny Windows writes and deletes of all three files until unregister completes.
pub(super) fn seal(dir: &Path, expected: &Metadata) -> Result<[File; 3]> {
    let info = open(&dir.join(META))?;
    let sums = open(&dir.join(SUM))?;
    let (actual, tar) = verify(dir)?;
    if &actual != expected {
        return Err(BAD);
    }
    Ok([info, sums, tar])
}
