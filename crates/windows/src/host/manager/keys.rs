//! One verified instance and account per operation. Private key material never
//! crosses the WSL boundary. Publish a complete credential directory at once.
use super::*;
use crate::{
    accounts,
    ssh::{Request as KeyRequest, Status, material::*},
};
use std::{fs::OpenOptions, io::Write};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use zeroize::Zeroizing;

pub(super) fn open(path: &Path, dir: bool, write: bool, sid: &str) -> Result<File> {
    path_check(path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(write)
        .create_new(write)
        .share_mode(if dir {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        })
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | if dir { FILE_FLAG_BACKUP_SEMANTICS } else { 0 },
        )
        .open(path)
        .map_err(|_| CONFLICT)?;
    if !native::private_handle(&file, sid, dir) {
        return Err(CONFLICT);
    }
    Ok(file)
}
pub(super) fn exists(path: &Path) -> Result<bool> {
    path_check(path)?;
    path.try_exists().map_err(|_| CONFLICT)
}
pub(super) fn load(
    folder: &Path,
    sid: &str,
    scope: &str,
    user: &str,
    uid: u32,
) -> Result<Option<Pair>> {
    if !exists(folder)? {
        return Ok(None);
    }
    let _base = open(folder.parent().ok_or(CONFLICT)?, true, false, sid)?;
    let _guard = open(folder, true, false, sid)?;
    let read = |filename: &str| -> Result<Zeroizing<String>> {
        let mut text = Zeroizing::new(String::new());
        let f = open(&folder.join(filename), false, false, sid)?;
        if f.metadata().map_err(|_| CONFLICT)?.len() > 8192 {
            return Err(CONFLICT);
        }
        f.take(8193)
            .read_to_string(&mut text)
            .map_err(|_| CONFLICT)?;
        if text.len() > 8192 {
            return Err(CONFLICT);
        }
        Ok(text)
    };
    let k = parse(read("id_ed25519")?)?;
    if read("binding")?.as_str() != bind(scope, user, uid, Some(&k))
        || read("id_ed25519.pub")?.trim_end() != k.public
    {
        return Err(CONFLICT);
    }
    Ok(Some(k))
}
pub(super) fn publish(
    folder: &Path,
    sid: &str,
    scope: &str,
    user: &str,
    uid: u32,
    password: &str,
) -> Result<Pair> {
    let base = folder.parent().ok_or(KEY)?;
    let keys = base.parent().ok_or(KEY)?;
    path_check(keys)?;
    fs::create_dir_all(keys).map_err(|_| KEY)?;
    path_check(keys)?;
    if !exists(base)? {
        native::private_directory(base, sid).map_err(|_| KEY)?;
    }
    let _guard = open(base, true, false, sid)?;
    let staging = tempfile::Builder::new()
        .prefix("creating-")
        .tempdir_in(base)
        .map_err(|_| KEY)?;
    let key = generate(password)?;
    {
        let _dir = open(staging.path(), true, false, sid)?;
        for (filename, bytes) in [
            ("id_ed25519", key.private.as_bytes()),
            ("id_ed25519.pub", format!("{}\n", key.public).as_bytes()),
            ("binding", bind(scope, user, uid, Some(&key)).as_bytes()),
        ] {
            let mut out = open(&staging.path().join(filename), false, true, sid)?;
            out.write_all(bytes)
                .and_then(|_| out.sync_all())
                .map_err(|_| KEY)?;
        }
    }
    if exists(folder)? {
        return Err(CONFLICT);
    }
    // On Windows rename will not replace an existing directory.
    fs::rename(staging.path(), folder).map_err(|_| KEY)?;
    let _ = staging.keep();
    let loaded = load(folder, sid, scope, user, uid)?.ok_or(KEY)?;
    if loaded.public != key.public {
        return Err(CONFLICT);
    }
    Ok(loaded)
}

// Keep the original CLI/API receipt and use exactly the same authorization,
// alias and UID safeguards as the account management UI.
pub(crate) fn run(req: KeyRequest<'_>) -> Result<Status> {
    let before = accounts::list(req.name, req.registration)?;
    let account = before
        .users
        .iter()
        .find(|u| {
            if req.root {
                u.uid == 0
            } else {
                u.default && u.uid != 0
            }
        })
        .ok_or_else(|| {
            error(
                "ssh",
                "ssh.account",
                "未找到可确认的登录账号。请先完成发行版首次初始化，核对默认普通用户后再补配密钥。",
            )
        })?;
    account.verified()?;
    if !wslctl_protocol::accounts::interactive(&account.shell)
        || req.binding.is_some_and(|b| b != account.binding)
    {
        return Err(CONFLICT);
    }
    let uid = account.uid;
    let name = &account.name;
    let dir = native::profile()?
        .join(r".ssh\key\wslctl")
        .join(before.registration.trim_matches(['{', '}']))
        .join(format!("uid-{uid}"));
    let sid = native::sid()?;
    let old = load(&dir, &sid, &before.scope, name, uid)?;
    let created = req.apply && old.is_none();
    let after = req
        .apply
        .then(|| {
            accounts::apply(
                req.name,
                req.registration,
                &before,
                accounts::Action::Authorize(uid, req.passphrase),
            )
        })
        .transpose()?;
    let snapshot = after.as_ref().unwrap_or(&before);
    let user = snapshot
        .users
        .iter()
        .find(|u| u.uid == uid && u.name == *name)
        .ok_or(CONFLICT)?;
    let key = load(&dir, &sid, &snapshot.scope, name, uid)?;
    if req.apply && (!user.authorized || key.is_none())
        || user.binding != bind(&snapshot.scope, name, uid, key.as_ref())
    {
        return Err(CONFLICT);
    }
    Ok(Status {
        user: user.name.clone(),
        uid,
        created,
        authorized: user.authorized,
        encrypted: user.encrypted,
        fingerprint: (!user.fingerprint.is_empty()).then(|| user.fingerprint.clone()),
        public_key: if user.public_key.is_empty() {
            None
        } else {
            let raw = checked_read(Path::new(&user.public_key))?.ok_or(CONFLICT)?;
            Some(accounts::alias::canonical(
                std::str::from_utf8(&raw).map_err(|_| CONFLICT)?,
            )?)
        },
        binding: user.binding.clone(),
        listening_port: snapshot.port,
        identity_file: if user.public_key.is_empty() {
            dir.join("id_ed25519").to_string_lossy().into_owned()
        } else {
            user.private_key.clone()
        },
    })
}
