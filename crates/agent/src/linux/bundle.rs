//! Private, transient transfer for the current invocation. Only the offline
//! GUI carries these files; all variants of the helper verify the same pins.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs::File, path::PathBuf};
use wslctl_protocol::bundle::{FILES, directory};

pub(super) fn path(req: &Request, name: &str) -> Result<PathBuf> {
    require(
        FILES
            .iter()
            .any(|&(id, file)| name == file && req.needs_bundle(id)),
    )?;
    let dir = req
        .bundle
        .as_deref()
        .and_then(directory)
        .ok_or_else(|| io::Error::other("offline directory unavailable"))?;
    let parent = fs::symlink_metadata("/opt")?;
    require(parent.is_dir() && parent.uid() == 0 && parent.mode() & 0o022 == 0)?;
    let stat = fs::symlink_metadata(&dir)?;
    require(stat.is_dir() && stat.uid() == 0 && stat.mode() & 0o777 == 0o700)?;
    let path = Path::new(&dir).join(name);
    let file = fs::symlink_metadata(&path)?;
    require(
        file.is_file()
            && file.nlink() == 1
            && file.uid() == 0
            && file.mode() & 0o777 == 0o600
            && (1..=128 << 20).contains(&file.len()),
    )?;
    Ok(path)
}

pub(super) fn verified(req: &Request, name: &str, digest: &str) -> Result<PathBuf> {
    let p = path(req, name)?;
    let mut hash = Sha256::new();
    io::copy(&mut File::open(&p)?, &mut hash)?;
    require(format!("{:x}", hash.finalize()) == digest)?;
    Ok(p)
}
