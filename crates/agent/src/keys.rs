//! Single-purpose entry for a WSL guest. Never changes the execution identity,
//! installs packages, starts services, or touches Debian installation records.
use rustix::{
    fs::{self, FlockOperation, Mode, OFlags},
    process::{geteuid, getuid},
};
use std::{
    fs::{File, Metadata},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, Path},
    process::ExitCode,
};
use wslctl_protocol::ssh::{self, Authorization};

const TARGET: &str = "authorized_keys";

fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

fn directory(parent: &File, name: &std::ffi::OsStr) -> io::Result<File> {
    Ok(fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?
    .into())
}

fn home(path: &Path, uid: u32) -> io::Result<File> {
    require(path.is_absolute())?;
    let mut current = File::open("/")?;
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let parent = current.metadata()?;
        require(parent.uid() == 0 && parent.mode() & 0o022 == 0)?;
        current = directory(&current, name)?;
    }
    check_home(&current, uid)?;
    Ok(current)
}

fn check_home(dir: &File, uid: u32) -> io::Result<()> {
    let m = dir.metadata()?;
    require(m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
}

fn ssh_dir(parent: &File, uid: u32) -> io::Result<File> {
    let dir = directory(parent, ".ssh".as_ref())?;
    let m = dir.metadata()?;
    require(m.uid() == uid && m.mode() & 0o7777 == 0o700)?;
    Ok(dir)
}

fn current(dir: &File, uid: u32) -> io::Result<Option<(File, Metadata)>> {
    let fd = match fs::openat(
        dir,
        TARGET,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let m = fd.metadata()?;
    require(
        m.is_file()
            && m.uid() == uid
            && m.mode() & 0o7777 == 0o600
            && m.nlink() == 1
            && m.len() <= ssh::MAX_AUTHORIZED as u64,
    )?;
    Ok(Some((fd, m)))
}

fn unchanged(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.len() == b.len()
}

#[cfg(test)]
fn install(parent: &File, uid: u32, public: &str) -> io::Result<()> {
    update(parent, uid, public, false)
}
fn update(parent: &File, uid: u32, public: &str, revoke: bool) -> io::Result<()> {
    require(ssh::payload(public).is_some())?;
    check_home(parent, uid)?;
    match fs::mkdirat(parent, ".ssh", Mode::RWXU) {
        Ok(()) => parent.sync_all()?,
        Err(rustix::io::Errno::EXIST) => (),
        Err(e) => return Err(e.into()),
    }
    let dir = ssh_dir(parent, uid)?;
    fs::flock(&dir, FlockOperation::NonBlockingLockExclusive)?;
    let previous = current(&dir, uid)?;
    let mut bytes = Vec::new();
    if let Some((fd, snapshot)) = &previous {
        fs::flock(fd, FlockOperation::NonBlockingLockExclusive)?;
        fd.take(ssh::MAX_AUTHORIZED as u64 + 1)
            .read_to_end(&mut bytes)?;
        require(unchanged(snapshot, &fd.metadata()?))?;
    }
    let found = ssh::authorized(&bytes, public).ok_or(io::ErrorKind::InvalidData)?;
    if revoke {
        if !found {
            return Ok(());
        }
        let owned = format!("{public} wslctl");
        let mut next = Vec::new();
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            if line.strip_suffix(b"\n").unwrap_or(line) != owned.as_bytes() {
                next.extend_from_slice(line);
            }
        }
        require(ssh::authorized(&next, public) == Some(false))?;
        bytes = next;
    } else {
        if found {
            return Ok(());
        }
        if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
            bytes.push(b'\n');
        }
        writeln!(&mut bytes, "{public} wslctl")?;
    }
    require(bytes.len() <= ssh::MAX_AUTHORIZED)?;
    // The directory stays pinned even if an ancestor is renamed. Never stage
    // the updated file in a shared or cross-filesystem temporary directory.
    let base = std::path::PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    let mut tmp = tempfile::NamedTempFile::new_in(&base)?;
    tmp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    let dest = base.join(TARGET);
    check_home(parent, uid)?;
    require(unchanged(
        &dir.metadata()?,
        &ssh_dir(parent, uid)?.metadata()?,
    ))?;
    if let Some((_, snapshot)) = &previous {
        let (_, now) = current(&dir, uid)?.ok_or(io::ErrorKind::NotFound)?;
        require(unchanged(snapshot, &now))?;
        tmp.persist(dest).map_err(|e| e.error)?;
    } else {
        tmp.persist_noclobber(dest).map_err(|e| e.error)?;
    }
    dir.sync_all()?;
    let (fd, _) = current(&dir, uid)?.ok_or(io::ErrorKind::NotFound)?;
    let mut result = Vec::new();
    fd.take(ssh::MAX_AUTHORIZED as u64 + 1)
        .read_to_end(&mut result)?;
    require(result == bytes)
}

fn apply(revoke: bool) -> io::Result<()> {
    require(
        std::env::args_os().len() == 2
            && std::fs::read_to_string("/proc/sys/kernel/osrelease")?
                .to_ascii_lowercase()
                .contains("microsoft"),
    )?;
    let mut input = Vec::new();
    io::stdin().lock().take(4097).read_to_end(&mut input)?;
    require(input.len() <= 4096)?;
    let req: Authorization = serde_json::from_slice(&input)?;
    require(getuid() == geteuid() && getuid().as_raw() == req.uid)?;
    let mut passwd = String::new();
    File::open("/etc/passwd")?
        .take(ssh::MAX_PASSWD as u64 + 1)
        .read_to_string(&mut passwd)?;
    let user = wslctl_protocol::accounts::users(&passwd)
        .and_then(|users| {
            users
                .into_iter()
                .find(|u| u.uid == req.uid && u.name == req.user)
        })
        .ok_or(io::ErrorKind::InvalidData)?;
    let parent = home(Path::new(&user.home), req.uid)?;
    update(&parent, req.uid, &req.public, revoke)
}

pub(super) fn entry() -> ExitCode {
    if apply(false).is_ok() {
        println!("authorized");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub(super) fn revoke() -> ExitCode {
    if apply(true).is_ok() {
        println!("revoked");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs as stdfs, os::unix::fs::symlink};
    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    fn fixture() -> (tempfile::TempDir, File, u32) {
        let t = tempfile::tempdir().unwrap();
        stdfs::set_permissions(t.path(), stdfs::Permissions::from_mode(0o700)).unwrap();
        let parent = File::open(t.path()).unwrap();
        (t, parent, getuid().as_raw())
    }
    #[test]
    fn append_once_preserves_bytes_modes_and_unrelated_options() {
        let _guard = crate::TEST_FORK_BARRIER.read().unwrap();
        let (t, parent, uid) = fixture();
        install(&parent, uid, KEY).unwrap();
        let dir = t.path().join(".ssh");
        let path = dir.join(TARGET);
        assert_eq!(dir.metadata().unwrap().mode() & 0o7777, 0o700);
        let old = b"# non-utf8 \xff\r\nrestrict ssh-ed25519 unrelated";
        stdfs::write(&path, old).unwrap();
        install(&parent, uid, KEY).unwrap();
        let after = stdfs::read(&path).unwrap();
        assert_eq!(
            after,
            [old.as_slice(), format!("\n{KEY} wslctl\n").as_bytes()].concat()
        );
        let original = path.metadata().unwrap();
        assert_eq!(original.mode() & 0o7777, 0o600);
        install(&parent, uid, KEY).unwrap();
        assert!(unchanged(&original, &path.metadata().unwrap()));
        assert_eq!(stdfs::read(&path).unwrap(), after);
    }
    #[test]
    fn refuses_wrong_user_links_permissions_and_restricted_duplicate() {
        let _guard = crate::TEST_FORK_BARRIER.read().unwrap();
        let (t, parent, uid) = fixture();
        let dir = t.path().join(".ssh");
        assert!(install(&parent, uid + 1, KEY).is_err());
        assert!(install(&parent, uid, "ssh-ed25519 bad\n").is_err());
        assert!(!dir.exists());
        let other = t.path().join("other");
        stdfs::create_dir(&other).unwrap();
        symlink(&other, &dir).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        assert!(!other.join(TARGET).exists());
        stdfs::remove_file(&dir).unwrap();
        install(&parent, uid, KEY).unwrap();
        let path = dir.join(TARGET);
        let old = format!("restrict {KEY}");
        stdfs::write(&path, &old).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        assert_eq!(stdfs::read_to_string(&path).unwrap(), old);
        stdfs::write(&path, b"untouched").unwrap();
        let second = other.join(TARGET);
        stdfs::hard_link(&path, &second).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        stdfs::remove_file(&path).unwrap();
        symlink(&second, &path).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        assert_eq!(stdfs::read(&second).unwrap(), b"untouched");
        stdfs::remove_file(&path).unwrap();
        stdfs::rename(&second, &path).unwrap();
        stdfs::set_permissions(&path, stdfs::Permissions::from_mode(0o644)).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        assert_eq!(stdfs::read(&path).unwrap(), b"untouched");
        stdfs::set_permissions(&path, stdfs::Permissions::from_mode(0o600)).unwrap();
        stdfs::set_permissions(&dir, stdfs::Permissions::from_mode(0o750)).unwrap();
        assert!(install(&parent, uid, KEY).is_err());
    }
    #[test]
    fn revoke_preserves_unrelated_and_refuses_unowned() {
        let _guard = crate::TEST_FORK_BARRIER.read().unwrap();
        let (t, parent, uid) = fixture();
        install(&parent, uid, KEY).unwrap();
        let file = t.path().join(".ssh/authorized_keys");
        stdfs::write(&file, format!("# example\n{KEY} wslctl\n# other")).unwrap();
        update(&parent, uid, KEY, true).unwrap();
        assert_eq!(stdfs::read(&file).unwrap(), b"# example\n# other");
        stdfs::write(&file, format!("{KEY} outside")).unwrap();
        assert!(update(&parent, uid, KEY, true).is_err());
        assert_eq!(
            stdfs::read_to_string(&file).unwrap(),
            format!("{KEY} outside")
        );
    }
    #[test]
    fn concurrent_installer_does_not_truncate() {
        let _guard = crate::TEST_FORK_BARRIER.read().unwrap();
        let (t, parent, uid) = fixture();
        install(&parent, uid, KEY).unwrap();
        let dir = ssh_dir(&parent, uid).unwrap();
        fs::flock(&dir, FlockOperation::NonBlockingLockExclusive).unwrap();
        let path = t.path().join(".ssh").join(TARGET);
        stdfs::write(&path, b"unchanged").unwrap();
        assert!(install(&parent, uid, KEY).is_err());
        assert_eq!(stdfs::read(&path).unwrap(), b"unchanged");
    }
}
