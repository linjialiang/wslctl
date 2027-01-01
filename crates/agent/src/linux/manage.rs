//! Explicit WSL 2 mutations, independent of the Debian component installer.
//! Passwords arrive on stdin only, never as child arguments or progress text.
use super::*;
use std::io::Read;
use wslctl_protocol::accounts::{self as policy, Change, Edit, Identity};

const ACCOUNT: &str = "/var/lib/wslctl/account";
const MANAGED: &str = "/var/lib/wslctl";

fn secure_directory(p: &str) -> Result<()> {
    let m = fs::symlink_metadata(p)?;
    require(m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0)
}
fn data_directory() -> Result<()> {
    secure_directory("/var")?;
    secure_directory("/var/lib")?;
    match fs::create_dir(MANAGED) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    secure_directory(MANAGED)
}

fn read(p: &str) -> Result<Option<String>> {
    let p = Path::new(p);
    if !regular(p)? {
        return Ok(None);
    }
    let m = fs::symlink_metadata(p)?;
    require(m.nlink() == 1 && m.len() <= 1 << 20)?;
    fs::read_to_string(p).map(Some)
}

fn replace(p: &str, old: Option<&str>, body: &str) -> Result<()> {
    let path = Path::new(p);
    let mut tmp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(body.as_bytes())?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    tmp.as_file().sync_all()?;
    require(read(p)?.as_deref() == old)?;
    if old.is_some() {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}
fn check_shell(shell: &str) -> Result<()> {
    require(policy::shell_path(shell))?;
    let m = fs::metadata(shell)?;
    require(m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0 && m.mode() & 0o111 != 0)?;
    let standard = matches!(
        shell,
        "/bin/sh"
            | "/bin/false"
            | "/usr/bin/false"
            | "/bin/nologin"
            | "/usr/bin/nologin"
            | "/sbin/nologin"
            | "/usr/sbin/nologin"
    );
    require(standard || read("/etc/shells")?.is_some_and(|s| s.lines().any(|v| v.trim() == shell)))
}
fn users() -> Result<Vec<Identity>> {
    policy::users(&fs::read_to_string("/etc/passwd")?)
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}
fn check(u: &Identity) -> Result<()> {
    require(users()?.contains(u))?;
    let record = run(&["getent", "passwd", &u.name])?;
    let resolved = run(&["getent", "passwd", &u.uid.to_string()])?;
    require(
        record == resolved
            && fs::read_to_string("/etc/passwd")?
                .lines()
                .any(|l| l == record && l.starts_with(&format!("{}:", u.name))),
    )
}
fn marker(user: &Identity) -> String {
    format!("{MANAGED}/login-shell-{}", user.uid)
}
pub(super) fn custom_shell(name: &str) -> Result<bool> {
    let u = users()?
        .into_iter()
        .find(|u| u.name == name)
        .ok_or(io::ErrorKind::InvalidData)?;
    let Some(text) = read(&marker(&u))? else {
        return Ok(false);
    };
    require(text == format!("{}:{}", u.name, u.shell))?;
    Ok(true)
}

// A userdel without -r leaves a directory owned by the previous UID. Never
// recycle that UID, or the new account could read all of its predecessor's data.
fn free_uid(passwd: &str, homes: impl IntoIterator<Item = u32>) -> Result<u32> {
    let mut taken = homes.into_iter().collect::<std::collections::HashSet<_>>();
    for line in passwd
        .lines()
        .filter(|s| !s.is_empty() && !s.starts_with(['#', '+', '-']))
    {
        let uid = line
            .split(':')
            .nth(2)
            .and_then(|v| v.parse().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        taken.insert(uid);
    }
    (1000..=60000)
        .find(|id| !taken.contains(id))
        .ok_or_else(|| io::ErrorKind::AlreadyExists.into())
}

fn create_user(name: &str, shell: &str) -> Result<()> {
    require(wslctl_engine::validate_new_user(name).is_ok())?;
    check_shell(shell)?;
    secure_directory("/home")?;
    let home = format!("/home/{name}");
    require(fs::symlink_metadata(&home).is_err_and(|e| e.kind() == io::ErrorKind::NotFound))?;
    for db in ["passwd", "group"] {
        let out = command("root", &["getent", db, name]).output()?;
        require(out.status.code() == Some(2) && out.stdout.is_empty())?;
    }
    let mut owners = vec![];
    for entry in fs::read_dir("/home")? {
        owners.push(fs::symlink_metadata(entry?.path())?.uid());
    }
    let uid = free_uid(&fs::read_to_string("/etc/passwd")?, owners)?;
    let indexed = command("root", &["getent", "passwd", &uid.to_string()]).output()?;
    require(indexed.status.code() == Some(2) && indexed.stdout.is_empty())?;
    apply(&[
        "useradd",
        "-m",
        "-U",
        "-u",
        &uid.to_string(),
        "-d",
        &home,
        "-s",
        shell,
        name,
    ])?;
    let user = users()?
        .into_iter()
        .find(|u| u.name == name)
        .ok_or(io::ErrorKind::InvalidData)?;
    check(&user)?;
    let m = fs::symlink_metadata(home)?;
    require(user.uid == uid && user.shell == shell && m.is_dir() && m.uid() == user.uid)?;
    data_directory()?;
    managed(
        Path::new(&marker(&user)),
        &format!("{}:{}", user.name, user.shell),
        true,
    )
}
fn password(user: &Identity, value: &str) -> Result<()> {
    require(policy::valid_password(value))?;
    let mut child = command("root", &["chpasswd"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let sent = writeln!(
        child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?,
        "{}:{}",
        user.name,
        value
    );
    require(child.wait()?.success())?;
    sent
}

fn default_text(text: &str, name: &str) -> Result<String> {
    let mut lines = text.lines().map(String::from).collect::<Vec<_>>();
    let mut section = None;
    let mut found = None;
    let mut active = false;
    for (i, l) in lines.iter().enumerate() {
        let line = l.split(['#', ';']).next().unwrap_or("").trim();
        if line.starts_with('[') {
            active = line.eq_ignore_ascii_case("[user]");
            if active {
                require(section.replace(i + 1).is_none())?
            }
        } else if active
            && line
                .split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("default"))
        {
            require(found.replace(i).is_none())?;
        }
    }
    let set = format!("default={name}");
    match (found, section) {
        (Some(index), _) => lines[index] = set,
        (_, Some(index)) => lines.insert(index, set),
        _ => lines.extend(["[user]".to_owned(), set]),
    }
    Ok(lines.join("\n") + "\n")
}

fn switch_user(u: &Identity, previous: Option<Identity>) -> Result<()> {
    require(u.uid != 0 && policy::interactive(&u.shell))?;
    let path = "/etc/wsl.conf";
    let old = read(path)?;
    let next = default_text(old.as_deref().unwrap_or_default(), &u.name)?;
    if let Some(prev) = previous {
        check(&prev)?;
        require(
            wslctl_engine::validate_user_syntax(&u.name).is_ok()
                && u.home == format!("/home/{}", u.name)
                && (1000..65534).contains(&u.uid),
        )?;
        secure_directory(MANAGED)?;
        let old_bound = format!("{}:{}", prev.name, prev.uid);
        let new_bound = format!("{}:{}", u.name, u.uid);
        let m = fs::symlink_metadata(&u.home)?;
        let gid = run(&["id", "-g", &u.name])?;
        let primary = run(&["getent", "group", &u.name])?;
        require(
            m.is_dir()
                && m.uid() == u.uid
                && gid != "0"
                && primary.split(':').nth(2) == Some(gid.as_str()),
        )?;
        let owner = read(OWNER)?.ok_or(io::ErrorKind::InvalidData)?;
        let account = read(ACCOUNT)?.ok_or(io::ErrorKind::InvalidData)?;
        require(
            (owner == prev.name || owner == u.name)
                && (account == old_bound || account == new_bound),
        )?;
        // Replacements can be resumed if either durable marker was committed.
        replace(OWNER, Some(&owner), &u.name)?;
        replace(ACCOUNT, Some(&account), &new_bound)?;
    }
    if old.as_ref() != Some(&next) {
        replace(path, old.as_deref(), &next)?;
    }
    Ok(())
}

fn delete_user(user: &Identity, write: bool) -> Result<()> {
    require(user.uid >= 1000)?;
    if read(ACCOUNT)?.as_deref() == Some(&format!("{}:{}", user.name, user.uid)) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let shell_marker = marker(user);
    let remove = custom_shell(&user.name)?;
    // userdel (without -r and without -f) preserves the home directory. Check
    // every real/effective UID too, including background processes.
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        let text = match fs::read_to_string(entry.path().join("status")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other?,
        };
        let ids = text
            .lines()
            .find_map(|l| l.strip_prefix("Uid:"))
            .ok_or(io::ErrorKind::InvalidData)?;
        require(
            !ids.split_ascii_whitespace()
                .any(|v| v.parse::<u32>() == Ok(user.uid)),
        )?;
    }
    check(user)?;
    if !write {
        return Ok(());
    }
    let mirror_path = policy::Mirrors::path(user.uid);
    let remove_mirrors =
        read(&mirror_path)?.is_some_and(|script| policy::Mirrors::read(user, &script).is_some());
    apply(&["userdel", &user.name])?;
    if remove_mirrors {
        fs::remove_file(mirror_path)?;
    }
    if remove {
        fs::remove_file(shell_marker)?;
    }
    Ok(())
}
fn operation(change: Change) -> Result<()> {
    match change {
        Change::Create { name, shell } => create_user(&name, &shell),
        Change::Ssh { port, proxy } => ssh::configure(port, proxy.as_deref()),
        Change::Modify { user, edit } => {
            check(&user)?;
            match edit {
                Edit::Default { replace } => switch_user(&user, replace),
                Edit::Mirrors { expected, desired } => mirrors::apply(&user, &expected, &desired),
                Edit::CheckDelete => delete_user(&user, false),
                Edit::Delete => delete_user(&user, true),
                Edit::Password(value) => password(&user, &value),
                // An invalid password hash removes the password without
                // enabling empty passwords or deleting any authorized key.
                Edit::DisablePassword => apply(&["usermod", "--password", "*", &user.name]),
                Edit::Shell(shell) => {
                    require(user.uid != 0)?;
                    check_shell(&shell)?;
                    data_directory()?;
                    let path = marker(&user);
                    let old = read(&path)?;
                    require(
                        old.as_ref()
                            .is_none_or(|v| v == &format!("{}:{}", user.name, user.shell)),
                    )?;
                    apply(&["usermod", "--shell", &shell, &user.name])?;
                    replace(&path, old.as_deref(), &format!("{}:{}", user.name, shell))
                }
            }
        }
    }
}
fn execute() -> Result<()> {
    use rustix::process::{geteuid, getuid};
    require(
        getuid().is_root()
            && geteuid().is_root()
            && env::args_os().len() == 2
            && fs::read_to_string("/proc/sys/kernel/osrelease")?
                .to_ascii_lowercase()
                .contains("microsoft"),
    )?;
    let mut bytes = vec![];
    io::stdin().lock().take(8193).read_to_end(&mut bytes)?;
    require(bytes.len() <= 8192)?;
    let change = serde_json::from_slice(&bytes)?;
    bytes.fill(0);
    operation(change)
}
pub(crate) fn entry() -> ExitCode {
    if execute().is_ok() {
        println!("applied");
        ExitCode::SUCCESS
    } else {
        if let Some(r) = super::apt::failure()
            && r.valid()
            && let Ok(json) = serde_json::to_string(&r)
        {
            println!("{json}");
        }
        ExitCode::FAILURE
    }
}
pub(super) mod mirrors;
mod ssh;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deleted_home_owners_remain_reserved() {
        assert_eq!(
            free_uid(
                "root:x:0:0::/root:/bin/sh\nuser:x:1001:1001::/home/user:/bin/sh",
                [1000, 1002]
            )
            .unwrap(),
            1003
        );
    }
    #[test]
    fn only_default_changes() {
        let old = "[boot]\nsystemd=false\n[user]\ndefault=root\n[other]\nhello=1\n";
        assert_eq!(
            default_text(old, "dev").unwrap(),
            old.replace("default=root", "default=dev")
        );
        assert!(default_text("[user]\n[user]", "dev").is_err());
    }
}
