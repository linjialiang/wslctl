//! Access is serialized by the Windows task lock. Persist only a DPAPI blob,
//! and verify the instance binding again before consuming it.
use crate::{Failure, Result};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

pub(crate) fn unavailable() -> Failure {
    Failure::new(
        "state",
        "gitea.password",
        "Gitea 初始密码不可用或已显示，请核对账号和实例",
    )
}

pub(crate) fn access(
    path: &Path,
    key: &str,
    reveal: bool,
    dpapi: impl Fn(&[u8], bool) -> Result<Vec<u8>>,
) -> Result<String> {
    if !path.try_exists().map_err(|_| unavailable())? && !reveal {
        let mut random = Zeroizing::new([0u8; 16]);
        getrandom::fill(random.as_mut()).map_err(|_| unavailable())?;
        let mut raw = Zeroizing::new(String::with_capacity(key.len() + 36));
        raw.push_str(key);
        for byte in random.iter() {
            use std::fmt::Write;
            write!(raw, "{byte:02x}").map_err(|_| unavailable())?;
        }
        raw.push_str("aA1!");
        let sealed = dpapi(raw.as_bytes(), true)?;
        let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(unavailable)?)
            .map_err(|_| unavailable())?;
        file.write_all(&sealed).map_err(|_| unavailable())?;
        file.as_file().sync_all().map_err(|_| unavailable())?;
        file.persist_noclobber(path).map_err(|_| unavailable())?;
    }
    let file = File::open(path).map_err(|_| unavailable())?;
    let mut sealed = Vec::new();
    file.take(4097)
        .read_to_end(&mut sealed)
        .map_err(|_| unavailable())?;
    let raw = Zeroizing::new(dpapi(&sealed, false).map_err(|_| unavailable())?);
    let value = std::str::from_utf8(&raw)
        .ok()
        .and_then(|s| s.strip_prefix(key))
        .filter(|s| wslctl_protocol::valid_initial_password(s))
        .ok_or_else(unavailable)?;
    if reveal {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(value.to_owned())
}

#[test]
fn resume_reuses_the_secret_and_only_one_bound_read_succeeds() {
    use std::cell::RefCell;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.dpapi");
    // The real adapter is Windows-only. This stub keeps all plaintext in memory.
    let memory = RefCell::new(Vec::new());
    let fake = |data: &[u8], protect| {
        if protect {
            memory.replace(data.to_vec());
            Ok(b"opaque".to_vec())
        } else if data == b"opaque" {
            Ok(memory.borrow().clone())
        } else {
            Err(unavailable())
        }
    };
    assert!(access(&path, "A", true, fake).is_err());
    assert!(!path.exists());
    let pw = access(&path, "A", false, fake).unwrap();
    assert!(wslctl_protocol::valid_initial_password(&pw));
    assert_eq!(fs::read(&path).unwrap(), b"opaque");
    assert_eq!(access(&path, "A", false, fake).unwrap(), pw);
    assert!(access(&path, "B", true, fake).is_err());
    assert_eq!(access(&path, "A", true, fake).unwrap(), pw);
    assert!(access(&path, "A", true, fake).is_err());
    assert!(!path.exists());
    fs::write(&path, "corrupt").unwrap();
    assert!(access(&path, "A", false, fake).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
}
