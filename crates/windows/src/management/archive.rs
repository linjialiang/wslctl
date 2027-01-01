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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<InstanceInfo>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InstanceInfo {
    location: String,
    kind: Kind,
    was_running: bool,
    was_default: bool,
    autostart: Option<bool>,
    distribution: Option<String>,
    release: Option<String>,
    architecture: Option<String>,
}

fn system_info(file: File, info: &mut InstanceInfo) {
    // Examine only small, regular files inside the already exported TAR.
    // Do not start the guest, follow links, extract paths or evaluate shell data.
    let mut archive = tar::Archive::new(file);
    let Ok(entries) = archive.entries_with_seek() else {
        return;
    };
    for mut entry in entries.map_while(|e| e.ok()) {
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Ok(path) = entry.path() else { continue };
        let path = path.strip_prefix(".").unwrap_or(&path);
        if matches!(path.to_str(), Some("usr/lib/os-release" | "etc/os-release"))
            && entry.size() <= 16384
        {
            let mut data = String::new();
            if entry.read_to_string(&mut data).is_err() {
                continue;
            }
            let field = |key: &str| {
                data.lines()
                    .find_map(|l| l.strip_prefix(key))
                    .map(|s| s.trim_matches(['"', '\'']))
                    .filter(|s| {
                        !s.is_empty()
                            && s.len() <= 64
                            && s.bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                    })
                    .map(str::to_owned)
            };
            info.distribution = field("ID=");
            info.release = field("VERSION_ID=");
        } else if matches!(
            path.to_str(),
            Some("usr/bin/env" | "usr/bin/dpkg" | "bin/bash" | "usr/bin/bash")
        ) {
            let mut header = [0u8; 20];
            if entry.read_exact(&mut header).is_ok() && header.starts_with(b"\x7fELF\x02\x01") {
                info.architecture = match u16::from_le_bytes([header[18], header[19]]) {
                    62 => Some("x86_64".into()),
                    183 => Some("aarch64".into()),
                    _ => None,
                };
            }
        }
        if info.distribution.is_some() && info.architecture.is_some() {
            break;
        }
    }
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
    if !matches!((m.schema, m.instance.is_some()), (1, false) | (2, true))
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
    autostart: Option<bool>,
    preview: Option<u64>,
    export: impl FnOnce(&Path) -> Result<()>,
) -> Result<(std::path::PathBuf, Metadata)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| IO)?;
    let generated = preview.map(|t| root.join(backup_name(&item.name, t)));
    if let Some(path) = &generated
        && path.try_exists().map_err(|_| IO)?
    {
        return Err(IO);
    }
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
    let mut info = InstanceInfo {
        location: item.location.clone(),
        kind: item.kind,
        was_running: item.running,
        was_default: item.default,
        autostart,
        distribution: None,
        release: None,
        architecture: None,
    };
    system_info(open(&tar)?, &mut info);
    let m = Metadata {
        schema: 2,
        instance: Some(info),
        tool: env!("CARGO_PKG_VERSION").into(),
        created: now.as_secs(),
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
    let dest = generated.unwrap_or_else(|| {
        root.join(format!(
            "{}-{}",
            backup_name(&item.name, now.as_millis() as u64),
            name.trim_start_matches(".partial-")
        ))
    });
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
