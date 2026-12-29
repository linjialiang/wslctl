//! One verified instance and account per operation. Private key material never
//! crosses the WSL boundary. Publish a complete credential directory at once.
use super::super::ssh_guest;
use super::*;
use crate::{
    library::policy::{select, token},
    ssh::{Request as KeyRequest, Status, material::*},
};
use std::{fs::OpenOptions, io::Write};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use zeroize::Zeroizing;

fn open(path: &Path, dir: bool, write: bool, sid: &str) -> Result<File> {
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
fn exists(path: &Path) -> Result<bool> {
    path_check(path)?;
    path.try_exists().map_err(|_| CONFLICT)
}
fn load(folder: &Path, sid: &str, scope: &str, user: &str, uid: u32) -> Result<Option<Pair>> {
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
fn publish(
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

pub(crate) fn run(req: KeyRequest<'_>) -> Result<Status> {
    wizard::platform::gate()?;
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    path_check(&h.state.join("task.lock"))?;
    let _guard = if req.apply {
        Some(Store::lock(&h.state).map_err(|_| busy())?)
    } else {
        None
    };
    if wizard::checked_task(&h.state, &h.sid)?.is_some() {
        return Err(busy());
    }
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    let i = select(&all, req.name, req.registration).map_err(|_| CONFLICT)?;
    if i.version != 2 {
        return Err(Failure::new(
            "ssh",
            "ssh.version",
            "登录密钥管理需要 WSL 2 实例。",
        ));
    }
    let target = Target {
        distro: i.name.clone(),
        location: i.location.clone(),
    };
    if identity(&target)? != i.id {
        return Err(CONFLICT);
    }
    let scope = token(&h.sid, i);
    let (user, uid) = ssh_guest::account(&i.id, req.root)?;
    if (uid == 0) != req.root || (user == "root") != req.root {
        return Err(CONFLICT);
    }
    let folder = native::profile()?
        .join(r".ssh\key\wslctl")
        .join(i.id.trim_matches(['{', '}']))
        .join(format!("uid-{uid}"));
    let mut key = load(&folder, &h.sid, &scope, &user, uid)?;
    let preview = bind(&scope, &user, uid, key.as_ref());
    if req.binding.is_some_and(|b| b != preview) {
        return Err(CONFLICT);
    }
    let created = req.apply && key.is_none();
    if req.apply {
        if identity(&target)? != i.id {
            return Err(CONFLICT);
        }
        if created {
            key = Some(publish(
                &folder,
                &h.sid,
                &scope,
                &user,
                uid,
                req.passphrase,
            )?);
        } else if !req.passphrase.is_empty() {
            return Err(Failure::new(
                "ssh",
                "ssh.exists",
                "密钥已存在。补配会复用原密钥，请清空新密钥口令。",
            ));
        }
    }
    let authorized = if let Some(k) = key.as_ref() {
        if identity(&target)? != i.id
            || (req.apply && ssh_guest::account(&i.id, req.root)? != (user.clone(), uid))
        {
            return Err(CONFLICT);
        }
        if req.apply {
            let current = load(&folder, &h.sid, &scope, &user, uid)?.ok_or(CONFLICT)?;
            if bind(&scope, &user, uid, Some(k)) != bind(&scope, &user, uid, Some(&current)) {
                return Err(CONFLICT);
            }
        }
        ssh_guest::authorize(&i.id, &user, uid, &k.public, req.apply)?
    } else {
        false
    };
    if req.apply && !authorized {
        return Err(CONFLICT);
    }
    let port = ssh_guest::listening(&i.id);
    if identity(&target)? != i.id {
        return Err(CONFLICT);
    }
    Ok(Status {
        created,
        authorized,
        encrypted: key.as_ref().is_some_and(|k| k.encrypted),
        public_key: key.as_ref().map(|k| k.public.clone()),
        fingerprint: key.as_ref().map(|k| k.fingerprint.clone()),
        binding: bind(&scope, &user, uid, key.as_ref()),
        identity_file: folder.join("id_ed25519").to_string_lossy().into_owned(),
        listening_port: port,
        user,
        uid,
    })
}
