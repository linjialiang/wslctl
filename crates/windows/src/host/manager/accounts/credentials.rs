//! Keep host keys, public-key ownership, and aliases scoped to one registration.
//! No private material is sent into WSL. User-edited keys or stanzas are never
//! silently replaced, even if they happen to use our file names.
use super::*;
use crate::{
    accounts::{
        alias,
        transactions::{Managed, Pending, Phase, RETRY, Swap, Target},
    },
    ssh::material::{self, KEY, Pair},
};
use std::io::Write;
use wslctl_protocol::ssh::{self, Authorization};

fn base(guid: &str) -> Result<PathBuf> {
    Ok(native::profile()?
        .join(r".ssh\key\wslctl")
        .join(guid.trim_matches(['{', '}'])))
}
fn ensure(ctx: &Context<'_>) -> Result<PathBuf> {
    let path = base(ctx.root.guid)?;
    path_check(&path)?;
    fs::create_dir_all(path.parent().ok_or(KEY)?).map_err(|_| KEY)?;
    if !keys::exists(&path)? {
        native::private_directory(&path, &ctx.h.sid)?;
    }
    keys::open(&path, true, false, &ctx.h.sid)?;
    Ok(path)
}
fn account_dir(ctx: &Context<'_>, user: &User) -> Result<PathBuf> {
    Ok(base(ctx.root.guid)?.join(format!("uid-{}", user.uid)))
}

fn private_read(path: &Path, sid: &str) -> Result<Option<String>> {
    if !keys::exists(path)? {
        return Ok(None);
    }
    let file = keys::open(path, false, false, sid)?;
    let mut s = String::new();
    file.take(65537).read_to_string(&mut s).map_err(|_| KEY)?;
    if s.len() > 65536 {
        return Err(CONFLICT);
    }
    Ok(Some(s))
}
fn write(path: &Path, was: Option<&str>, value: &str, sid: Option<&str>) -> Result<()> {
    if was == Some(value) {
        return Ok(());
    }
    path_check(path)?;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(KEY)?).map_err(|_| KEY)?;
    if sid.is_some_and(|s| !native::private_handle(file.as_file(), s, false)) {
        return Err(CONFLICT);
    }
    file.write_all(value.as_bytes())
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| KEY)?;
    if let Some(old) = was {
        if checked_read(path)?.as_deref() != Some(old.as_bytes()) {
            return Err(CONFLICT);
        }
        file.persist(path).map_err(|_| KEY)?;
    } else {
        file.persist_noclobber(path).map_err(|_| KEY)?;
    }
    Ok(())
}
fn saved_path(ctx: &Context<'_>, u: &User) -> Result<PathBuf> {
    Ok(base(ctx.root.guid)?.join(format!("account-{}.json", u.uid)))
}
fn identity_stamp(ctx: &Context<'_>, user: &User) -> Result<String> {
    // The inode and creation time additionally distinguish reused UIDs after a
    // distro recreates a deleted user's home. Device numbers can change on reboot.
    let out = ctx.root.read(&["stat", "-c", "%u:%i:%W", &user.home])?;
    if !out.trim().starts_with(&format!("{}:", user.uid)) {
        return Err(CONFLICT);
    }
    Ok(out.trim().to_owned())
}
fn load(ctx: &Context<'_>, u: &User) -> Result<(Managed, Option<Pair>)> {
    let dir = account_dir(ctx, u)?;
    let pair = keys::load(&dir, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?;
    let old = private_read(&saved_path(ctx, u)?, &ctx.h.sid)?;
    let item = if let Some(s) = old {
        let item: Managed = serde_json::from_str(&s).map_err(|_| CONFLICT)?;
        if item.scope != ctx.scope
            || item.uid != u.uid
            || item.home != u.home
            || item.name != u.name
            || item.inode != identity_stamp(ctx, u)?
        {
            return Err(CONFLICT);
        }
        item
    } else {
        let mut item = Managed {
            scope: ctx.scope.clone(),
            uid: u.uid,
            name: u.name.clone(),
            home: u.home.clone(),
            ..Default::default()
        };
        // A legacy identity has a checked binding and exactly one owned line.
        if let Some(k) = &pair {
            let guest = Guest {
                guid: ctx.root.guid,
                user: Some(&u.name),
            };
            if guest.check(&u.home, u.uid, &k.public)? {
                let data = guest.read(&["cat", &format!("{}/.ssh/authorized_keys", u.home)])?;
                if data.lines().any(|l| l == format!("{} wslctl", k.public)) {
                    item.added.push(k.public.clone());
                }
            }
        }
        item
    };
    Ok((item, pair))
}

fn save(ctx: &Context<'_>, u: &User, item: &mut Managed) -> Result<()> {
    ensure(ctx)?;
    let path = saved_path(ctx, u)?;
    let current = private_read(&path, &ctx.h.sid)?;
    let stamp = identity_stamp(ctx, u)?;
    if !item.inode.is_empty() && item.inode != stamp {
        return Err(CONFLICT);
    }
    item.inode = stamp;
    let next = serde_json::to_string(item).map_err(|_| KEY)?;
    if next.len() > 65536 {
        return Err(KEY);
    }
    write(&path, current.as_deref(), &next, Some(&ctx.h.sid))
}
pub(super) fn remember(ctx: &Context<'_>, u: &User) -> Result<()> {
    if !keys::exists(&saved_path(ctx, u)?)? {
        let (mut item, _) = load(ctx, u)?;
        save(ctx, u, &mut item)?;
    }
    Ok(())
}
fn alias_name(ctx: &Context<'_>, u: &User) -> String {
    format!("{}-{}", ctx.instance.name, u.name).to_ascii_lowercase()
}
fn alias_id(ctx: &Context<'_>, u: &User) -> String {
    format!("{}-{}", ctx.scope, u.uid)
}
fn read_config() -> Result<(PathBuf, Option<String>)> {
    let p = native::profile()?.join(r".ssh\config");
    let text = checked_read(&p)?
        .map(String::from_utf8)
        .transpose()
        .map_err(|_| alias::CONFLICT)?;
    Ok((p, text))
}
fn server_key(root: &Guest<'_>) -> Result<String> {
    alias::canonical(&root.read(&["cat", "/etc/ssh/ssh_host_ed25519_key.pub"])?).map_err(|_| SSH)
}
/// Confirm the key served by localhost belongs to the inspected WSL instance.
/// Failure (including a missing Windows OpenSSH client) is shown as unverified.
pub(super) fn verified(root: &Guest<'_>, p: u16) -> bool {
    let Ok(public) = server_key(root) else {
        return false;
    };
    let Ok(out) = super::super::super::run(
        r"OpenSSH\ssh-keyscan.exe",
        &[
            "-T",
            "2",
            "-t",
            "ed25519",
            "-p",
            &p.to_string(),
            "127.0.0.1",
        ],
        4,
    ) else {
        return false;
    };
    out.code == 0
        && out
            .text
            .lines()
            .any(|l| l.split_once(' ').is_some_and(|(_, k)| k == public))
}

fn section(ctx: &Context<'_>, u: &User, m: &Managed, port: u16) -> Result<String> {
    let key = server_key(&ctx.root)?;
    let name = format!(
        "wslctl-{}",
        ctx.root.guid.trim_matches(['{', '}']).to_ascii_lowercase()
    );
    let hostfile = ensure(ctx)?.join("known_hosts");
    let known = private_read(&hostfile, &ctx.h.sid)?;
    let pin = format!("{name} {key}\n");
    if known.as_ref().is_some_and(|s| s != &pin) {
        return Err(CONFLICT);
    }
    write(&hostfile, known.as_deref(), &pin, Some(&ctx.h.sid))?;
    let identity = if let Some((path, _)) = &m.external {
        PathBuf::from(path)
    } else {
        account_dir(ctx, u)?.join("id_ed25519")
    };
    let quote = |p: &Path| -> Result<String> {
        let s = p.to_str().ok_or(CONFLICT)?.replace('\\', "/");
        if s.contains(['"', '\r', '\n', '$', '%', '\0']) {
            return Err(CONFLICT);
        }
        Ok(format!("\"{s}\""))
    };
    Ok(format!(
        "    HostName 127.0.0.1\n    Port {port}\n    User {}\n    IdentityFile {}\n    IdentitiesOnly yes\n    HostKeyAlias {name}\n    UserKnownHostsFile {}\n    StrictHostKeyChecking yes\n",
        u.name,
        quote(&identity)?,
        quote(&hostfile)?
    ))
}
fn sync(ctx: &Context<'_>, u: &User, item: &mut Managed, port: Option<u16>) -> Result<()> {
    let (path, old) = read_config()?;
    preflight_alias(
        ctx,
        u,
        item,
        old.as_deref().unwrap_or_default(),
        port.is_some(),
    )?;
    let block = port.map(|p| section(ctx, u, item, p)).transpose()?;
    let next = alias::render(
        old.as_deref().unwrap_or_default(),
        &alias_id(ctx, u),
        &alias_name(ctx, u),
        block.as_deref(),
    )?;
    if old.is_some() || !next.is_empty() {
        write(&path, old.as_deref(), &next, None)?;
    }
    item.port = port;
    save(ctx, u, item)
}
pub(super) fn inspect(ctx: &Context<'_>, u: &mut User) -> Result<()> {
    let (m, pair) = load(ctx, u)?;
    u.binding = material::bind(&ctx.scope, &u.name, u.uid, pair.as_ref());
    if let Some(pending) = &m.pending {
        u.pending_key = true;
        u.pending_action = Some(match pending.target {
            Target::Local => "authorize",
            Target::External(_) => "bind",
            Target::Rotate(_) => "rotate",
        });
        if let Target::External(path) = &pending.target {
            u.public_key = path.clone();
        } else {
            let mut path = account_dir(ctx, u)?;
            if let Some(s) = staged(ctx, u, pending)?
                && s.phase != Phase::Switched
            {
                path = s.next;
            }
            let k = keys::load(&path, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?.ok_or(CONFLICT)?;
            if k.public != pending.public {
                return Err(CONFLICT);
            }
            u.private_key = path.join("id_ed25519").to_string_lossy().into_owned();
            u.public_key = path.join("id_ed25519.pub").to_string_lossy().into_owned();
            u.encrypted = k.encrypted;
        }
        let k = ssh_key::PublicKey::from_openssh(&pending.public).map_err(|_| CONFLICT)?;
        u.fingerprint = k.fingerprint(ssh_key::HashAlg::Sha256).to_string();
        u.authorized = Guest {
            guid: ctx.root.guid,
            user: Some(&u.name),
        }
        .check(&u.home, u.uid, &pending.public)?;
        // Do not advertise a successful shortcut while an old grant remains.
        return Ok(());
    }
    let active = if let Some((path, public)) = &m.external {
        u.public_key = path.clone();
        let key = ssh_key::PublicKey::from_openssh(public).map_err(|_| CONFLICT)?;
        u.fingerprint = key.fingerprint(ssh_key::HashAlg::Sha256).to_string();
        Some(public)
    } else if let Some(k) = &pair {
        let path = account_dir(ctx, u)?;
        u.private_key = path.join("id_ed25519").to_string_lossy().into_owned();
        u.public_key = path.join("id_ed25519.pub").to_string_lossy().into_owned();
        u.fingerprint = k.fingerprint.clone();
        u.encrypted = k.encrypted;
        Some(&k.public)
    } else {
        None
    };
    if let Some(public) = active {
        u.authorized = Guest {
            guid: ctx.root.guid,
            user: Some(&u.name),
        }
        .check(&u.home, u.uid, public)?;
        if m.port.is_some()
            && u.authorized
            && policy::interactive(&u.shell)
            && alias::owned(
                read_config()?.1.as_deref().unwrap_or_default(),
                &alias_id(ctx, u),
                &alias_name(ctx, u),
            )?
        {
            u.alias = alias_name(ctx, u);
        }
    }
    Ok(())
}

fn authorize(ctx: &Context<'_>, u: &User, key: &str, grant: bool) -> Result<()> {
    ctx.verify()?;
    let guest = Guest {
        guid: ctx.root.guid,
        user: Some(&u.name),
    };
    if guest.check(&u.home, u.uid, key)? == grant {
        return Ok(());
    }
    let request = Authorization {
        user: u.name.clone(),
        uid: u.uid,
        public: key.to_owned(),
    };
    let (cmd, reply) = if grant {
        (ssh::AUTHORIZE, "authorized")
    } else {
        (policy::REVOKE, "revoked")
    };
    guest.invoke(u.uid, &request, cmd, reply)?;
    if guest.check(&u.home, u.uid, key)? != grant {
        return Err(CONFLICT);
    }
    Ok(())
}
fn remove_pair(ctx: &Context<'_>, u: &User, path: &Path, expected: &Pair) -> Result<()> {
    let actual = keys::load(path, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?.ok_or(CONFLICT)?;
    if actual.public != expected.public {
        return Err(CONFLICT);
    }
    for file in ["id_ed25519", "id_ed25519.pub", "binding"] {
        fs::remove_file(path.join(file)).map_err(|_| KEY)?;
    }
    fs::remove_dir(path).map_err(|_| KEY)
}
fn preflight_alias(
    ctx: &Context<'_>,
    u: &User,
    item: &Managed,
    text: &str,
    enable: bool,
) -> Result<()> {
    alias::preflight(
        text,
        &alias_id(ctx, u),
        &alias_name(ctx, u),
        enable,
        item.port.is_some() || item.pending.is_some(),
    )
}

fn clear(ctx: &Context<'_>, u: &User, delete: bool, retire: bool) -> Result<()> {
    let (mut m, pair) = load(ctx, u)?;
    if pair.is_none() && !keys::exists(&saved_path(ctx, u)?)? {
        return Ok(());
    }
    preflight_alias(
        ctx,
        u,
        &m,
        read_config()?.1.as_deref().unwrap_or_default(),
        false,
    )?;
    for key in &m.added {
        authorize(ctx, u, key, false)?;
    }
    // If interrupted between directory renames restore the previous active
    // key. Keep the other private key unless deletion was explicitly requested.
    let mut spare = None;
    let dir = account_dir(ctx, u)?;
    if let Some(pending) = &m.pending
        && let Some(swap) = staged(ctx, u, pending)?
    {
        if swap.phase == Phase::BetweenRenames {
            fs::rename(&swap.previous, &dir).map_err(|_| KEY)?;
        }
        spare = Some(if swap.phase == Phase::Switched {
            swap.previous
        } else {
            swap.next
        });
    }
    m.added.clear();
    m.external = None;
    // Leave the pending marker in place until the alias is gone.
    sync(ctx, u, &mut m, None)?;
    m.pending = None;
    save(ctx, u, &mut m)?;
    for path in [Some(dir), spare].into_iter().flatten() {
        if let Some(k) = keys::load(&path, &ctx.h.sid, &ctx.scope, &u.name, u.uid)? {
            if delete {
                remove_pair(ctx, u, &path, &k)?;
            } else if retire {
                let target = path.with_file_name(format!(
                    "retired-{}-{:x}",
                    u.uid,
                    getrandom::u64().map_err(|_| KEY)?
                ));
                fs::rename(path, target).map_err(|_| KEY)?;
            }
        }
    }
    if retire {
        fs::remove_file(saved_path(ctx, u)?).map_err(|_| KEY)?;
    }
    Ok(())
}
pub(super) fn delete(ctx: &Context<'_>, u: &User) -> Result<()> {
    clear(ctx, u, false, true)
}

struct Staged {
    phase: Phase,
    next: PathBuf,
    previous: PathBuf,
}

fn staged(ctx: &Context<'_>, u: &User, pending: &Pending) -> Result<Option<Staged>> {
    let Target::Rotate(Some(swap)) = &pending.target else {
        return Ok(None);
    };
    let dir = account_dir(ctx, u)?;
    let next = dir.with_file_name(format!("next-{}-{:x}", u.uid, swap.token));
    let previous = dir.with_file_name(format!("previous-{}-{:x}", u.uid, swap.token));
    let public = |path: &Path| -> Result<Option<String>> {
        Ok(keys::load(path, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?.map(|p| p.public))
    };
    let phase = pending.phase(
        public(&dir)?.as_deref(),
        public(&next)?.as_deref(),
        public(&previous)?.as_deref(),
    )?;
    Ok(Some(Staged {
        phase,
        next,
        previous,
    }))
}

fn prepare(
    ctx: &Context<'_>,
    u: &User,
    action: Action<'_>,
    old: Option<&Pair>,
    pending: Option<&Pending>,
) -> Result<Pending> {
    if let Action::Bind(_, path) = action {
        if !crate::validate_location(path) || !path.to_ascii_lowercase().ends_with(".pub") {
            return Err(INPUT);
        }
        let text =
            String::from_utf8(checked_read(Path::new(path))?.ok_or(INPUT)?).map_err(|_| INPUT)?;
        return Ok(Pending {
            public: alias::canonical(&text)?,
            target: Target::External(path.to_owned()),
        });
    }
    let (rotate, pass) = match action {
        Action::Rotate(_, pass) => (true, pass),
        Action::Authorize(_, pass) => (false, pass),
        _ => return Err(INPUT),
    };
    if pass.contains(['\n', '\r', '\0']) || pass.len() > 1024 {
        return Err(INPUT);
    }
    let dir = account_dir(ctx, u)?;
    if let Some(pending) = pending {
        if !matches!(
            (&pending.target, rotate),
            (Target::Local, false) | (Target::Rotate(_), true)
        ) {
            return Err(RETRY);
        }
        let mut path = dir;
        if let Some(swap) = staged(ctx, u, pending)?
            && swap.phase != Phase::Switched
        {
            path = swap.next;
        }
        let pair = keys::load(&path, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?.ok_or(CONFLICT)?;
        if pair.public != pending.public {
            return Err(CONFLICT);
        }
        // Never silently use a different passphrase on retry.
        if !pass.is_empty()
            && (!pair.encrypted
                || ssh_key::PrivateKey::from_openssh(pair.private.as_bytes())
                    .and_then(|k| k.decrypt(pass.as_bytes()))
                    .is_err())
        {
            return Err(RETRY);
        }
        return Ok(pending.clone());
    }
    let mut path = dir;
    let target = match old {
        Some(k) if !rotate => {
            if !pass.is_empty() {
                return Err(INPUT);
            }
            return Ok(Pending {
                public: k.public.clone(),
                target: Target::Local,
            });
        }
        Some(k) => {
            let token = getrandom::u64().map_err(|_| KEY)?;
            path = path.with_file_name(format!("next-{}-{token:x}", u.uid));
            Target::Rotate(Some(Swap {
                token,
                old: k.public.clone(),
            }))
        }
        None if rotate => Target::Rotate(None),
        None => Target::Local,
    };
    let pair = keys::publish(&path, &ctx.h.sid, &ctx.scope, &u.name, u.uid, pass)?;
    Ok(Pending {
        public: pair.public,
        target,
    })
}

pub(super) fn key(
    ctx: &Context<'_>,
    u: &User,
    port: Option<u16>,
    action: Action<'_>,
) -> Result<()> {
    if let Action::Clear { delete_files, .. } = action {
        return clear(ctx, u, delete_files, false);
    }
    let (mut m, old) = load(ctx, u)?;
    preflight_alias(
        ctx,
        u,
        &m,
        read_config()?.1.as_deref().unwrap_or_default(),
        port.is_some(),
    )?;
    let pending = prepare(ctx, u, action, old.as_ref(), m.pending.as_ref())?;
    let guest = Guest {
        guid: ctx.root.guid,
        user: Some(&u.name),
    };
    m.begin(
        pending.clone(),
        guest.check(&u.home, u.uid, &pending.public)?,
    )?;
    // Journal public intent *before* the guest may change. Retrying an
    // interrupted operation reuses that exact key, never another generation.
    save(ctx, u, &mut m)?;
    m.external = if let Target::External(path) = &pending.target {
        Some((path.clone(), pending.public.clone()))
    } else {
        None
    };
    if let Some(port) = port {
        section(ctx, u, &m, port)?;
    }
    if m.added.contains(&pending.public) {
        authorize(ctx, u, &pending.public, true)?;
    } else if !guest.check(&u.home, u.uid, &pending.public)? {
        // A manually supplied grant disappeared since preflight. Never insert
        // an untracked replacement.
        return Err(CONFLICT);
    }
    let swap = staged(ctx, u, &pending)?;
    if let Some(s) = &swap {
        let dir = account_dir(ctx, u)?;
        if s.phase == Phase::Staged {
            fs::rename(&dir, &s.previous).map_err(|_| KEY)?;
        }
        if s.phase != Phase::Switched {
            fs::rename(&s.next, &dir).map_err(|_| KEY)?;
        }
    }
    sync(ctx, u, &mut m, port)?;
    m.finish(|old| authorize(ctx, u, old, false))?;
    save(ctx, u, &mut m)?;
    if let Some(s) = swap
        && let Target::Rotate(Some(expected)) = &pending.target
    {
        let prior =
            keys::load(&s.previous, &ctx.h.sid, &ctx.scope, &u.name, u.uid)?.ok_or(CONFLICT)?;
        if prior.public != expected.old {
            return Err(CONFLICT);
        }
        remove_pair(ctx, u, &s.previous, &prior)?;
    }
    Ok(())
}

pub(super) fn check_reserved(
    h: &WindowsManager,
    all: &[Instance],
    own: Option<&str>,
    port: u16,
) -> Result<()> {
    for i in all.iter().filter(|i| i.backup() && i.version == 2) {
        if Some(i.id.as_str()) != own
            && let Some(s) = private_read(&base(&i.id)?.join("port"), &h.sid)?
            && s == format!("{} {port}", token(&h.sid, i))
        {
            return Err(PORT);
        }
        if i.kind == Kind::Managed
            && let Some(data) = checked_read(&h.receipt(&i.name, false))?
        {
            let task: Task = serde_json::from_slice(&data).map_err(|_| CONFLICT)?;
            if task
                .software
                .gitea
                .is_some_and(|v| v.web_port == port || v.ssh_port == port)
            {
                return Err(PORT);
            }
        }
    }
    Ok(())
}
pub(super) fn sync_port(ctx: &Context<'_>, snapshot: &Snapshot, port: u16) -> Result<()> {
    let file = ensure(ctx)?.join("port");
    let old = private_read(&file, &ctx.h.sid)?;
    write(
        &file,
        old.as_deref(),
        &format!("{} {port}", ctx.scope),
        Some(&ctx.h.sid),
    )?;
    for u in &snapshot.users {
        if u.authorized && !u.pending_key {
            let (mut m, _) = load(ctx, u)?;
            sync(ctx, u, &mut m, Some(port))?;
        }
    }
    Ok(())
}
