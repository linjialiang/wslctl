use super::*;
use wslctl_protocol::AptIssue::{AccountGroup, AccountHome, AccountProbe, AccountTaken};

const BINDING: &str = "/var/lib/wslctl/account";

fn probe<T>(r: Result<T>) -> Result<T> {
    r.map_err(|_| io::Error::other(AccountProbe))
}

fn lookup(db: &str, name: &str) -> Result<Option<String>> {
    let output = probe(
        command("root", &["getent", db, name])
            .stderr(Stdio::piped())
            .output(),
    )?;
    match output.status.code() {
        Some(2) if output.stdout.is_empty() && output.stderr.is_empty() => Ok(None),
        Some(0) => {
            let record =
                String::from_utf8(output.stdout).map_err(|_| io::Error::other(AccountProbe))?;
            let record = record.trim_end_matches('\n');
            if record.lines().count() != 1 || record.split(':').next() != Some(name) {
                return Err(io::Error::other(AccountProbe));
            }
            Ok(Some(record.into()))
        }
        _ => Err(io::Error::other(AccountProbe)),
    }
}

fn exists(home: &Path) -> Result<bool> {
    match home.symlink_metadata() {
        Ok(_) => Ok(true), // Including dangling links.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(io::Error::other(AccountProbe)),
    }
}

fn oobe_uid(text: &str) -> Result<Option<u32>> {
    let mut section = false;
    let mut uid = None;
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or_default().trim();
        if line.starts_with('[') {
            section = line.eq_ignore_ascii_case("[oobe]");
        } else if section
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("defaultUid")
        {
            probe(require(uid.is_none()))?;
            uid = Some(
                value
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| io::Error::other(AccountProbe))?,
            );
        }
    }
    match uid {
        None | Some(0) => Ok(None),
        Some(1000) => Ok(uid),
        Some(_) => Err(io::Error::other(AccountProbe)),
    }
}

fn available_uid() -> Result<Option<u32>> {
    let config = Path::new("/etc/wsl-distribution.conf");
    if !probe(regular(config))? {
        return Ok(None);
    }
    let expected = oobe_uid(&probe(fs::read_to_string(config))?)?;
    if let Some(uid) = expected {
        let result = probe(
            command("root", &["getent", "passwd", &uid.to_string()])
                .stderr(Stdio::piped())
                .output(),
        )?;
        if result.status.success() {
            return Err(io::Error::other(wslctl_protocol::AptIssue::AccountUid));
        }
        probe(require(
            result.status.code() == Some(2) && result.stdout.is_empty() && result.stderr.is_empty(),
        ))?;
    }
    Ok(expected)
}

fn vacant(
    user: &str,
    home: &Path,
    get: impl Fn(&str, &str) -> Result<Option<String>>,
) -> Result<()> {
    wslctl_engine::validate_new_user(user).map_err(|_| io::Error::other(AccountTaken))?;
    for (db, issue) in [("passwd", AccountTaken), ("group", AccountGroup)] {
        if get(db, user)?.is_some() {
            return Err(io::Error::other(issue));
        }
    }
    if exists(home)? {
        return Err(io::Error::other(AccountHome));
    }
    Ok(())
}

fn check_record(user: &str, record: &str, group: &str, home_owner: Option<u32>) -> Result<u32> {
    let p: Vec<_> = record.split(':').collect();
    let g: Vec<_> = group.split(':').collect();
    if p.len() != 7 || p[0] != user || p[5] != format!("/home/{user}") {
        return Err(io::Error::other(AccountTaken));
    }
    let uid = p[2]
        .parse::<u32>()
        .ok()
        .filter(|n| (1000..65534).contains(n))
        .ok_or_else(|| io::Error::other(AccountTaken))?;
    if g.len() != 4 || g[0] != user || g[2] != p[3] || !g[2].parse::<u32>().is_ok_and(|n| n > 0) {
        return Err(io::Error::other(AccountGroup));
    }
    if home_owner != Some(uid) {
        return Err(io::Error::other(AccountHome));
    }
    Ok(uid)
}

fn verify(user: &str, create_binding: bool, expected_uid: Option<u32>) -> Result<u32> {
    let get = |db| lookup(db, user)?.ok_or_else(|| io::Error::other(AccountProbe));
    let home = probe(fs::symlink_metadata(format!("/home/{user}")))?;
    let uid = check_record(
        user,
        &get("passwd")?,
        &get("group")?,
        home.is_dir().then(|| home.uid()),
    )?;
    probe(require(expected_uid.is_none_or(|n| n == uid)))?;
    probe(managed(
        Path::new(BINDING),
        &format!("{user}:{uid}"),
        create_binding,
    ))?;
    Ok(uid)
}

pub(super) fn prepare(user: &str, write: bool) -> Result<()> {
    let dir = Path::new("/var/lib/wslctl");
    if exists(dir)? {
        let meta = probe(dir.symlink_metadata())?;
        probe(require(
            meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
        ))?;
    }
    let home = probe(Path::new("/home").symlink_metadata())?;
    probe(require(
        home.is_dir() && home.uid() == 0 && home.mode() & 0o022 == 0,
    ))?;
    if probe(regular(Path::new(BINDING)))? {
        probe(managed(Path::new(OWNER), user, false))?;
        verify(user, false, None)?;
        return Ok(());
    }
    if !write {
        return Err(io::Error::other(AccountProbe));
    }
    detail("account-probe");
    vacant(user, Path::new(&format!("/home/{user}")), lookup)?;
    available_uid()?;
    if !exists(dir)? {
        probe(fs::create_dir(dir))?;
    }
    probe(managed(Path::new(OWNER), user, true))
}

pub(super) fn initialize(user: &str, req: &Request) -> Result<()> {
    prepare(user, true)?;
    let create = !probe(regular(Path::new(BINDING)))?;
    if create && !Path::new("/usr/sbin/adduser").is_file() {
        let minimal = Request {
            apt_source: req.apt_source,
            proxy: req.proxy.clone(),
            codename: req.codename.clone(),
            ..Default::default()
        };
        let c = Catalog::embedded().map_err(io::Error::other)?;
        apt::prepare(&minimal, &c.base.items[0].components)?;
        apt::install(
            &[
                "-y",
                "--no-remove",
                "--no-install-recommends",
                "install",
                "adduser",
            ],
            false,
            &minimal,
        )?;
    }
    let mut expected = None;
    if create {
        detail("account-probe");
        vacant(user, Path::new(&format!("/home/{user}")), lookup)?;
        expected = available_uid()?;
        detail("account-create");
        let mut args = vec!["adduser", "--disabled-password", "--comment", ""];
        if expected == Some(1000) {
            args.extend(["--uid", "1000"]);
        }
        args.push(user);
        apply(&args)?;
    }
    verify(user, create, expected)?;
    wsl(user, true)?;
    detail("account-ready");
    Ok(())
}

pub(super) fn configure(user: &str, write: bool) -> Result<()> {
    let uid = verify(user, false, None)?;
    let project = format!("/home/{user}/project");
    if write {
        apply(&["usermod", "-aG", "sudo", user])?;
        run_as(user, &["mkdir", "-p", "--", &project])?;
    }
    let meta = fs::symlink_metadata(&project)?;
    require(
        meta.is_dir()
            && meta.uid() == uid
            && run(&["id", "-nG", user])?
                .split_whitespace()
                .any(|g| g == "sudo"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distribution_uid_is_scoped_and_unambiguous() {
        assert_eq!(oobe_uid("[other]\ndefaultUid=1000").unwrap(), None);
        assert_eq!(
            oobe_uid("[oobe]\n defaultUid = 1000 # first").unwrap(),
            Some(1000)
        );
        assert!(oobe_uid("[oobe]\ndefaultUid=1000\ndefaultUid=1001").is_err());
        assert!(oobe_uid("[oobe]\ndefaultUid=invalid").is_err());
        assert!(oobe_uid("[oobe]\ndefaultUid=1001").is_err());
        assert_eq!(oobe_uid("[oobe]\ndefaultUid=0").unwrap(), None);
    }
    #[test]
    fn checks_nss_and_dangling_home_before_claiming_name() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("dev");
        vacant("dev", &home, |_, _| Ok(None)).unwrap();
        for (db, expected) in [("passwd", AccountTaken), ("group", AccountGroup)] {
            let e = vacant("dev", &home, |d, _| Ok((d == db).then(String::new))).unwrap_err();
            assert_eq!(apt::issue(&e), Some(expected));
        }
        let e = vacant("dev", &home, |_, _| Err(io::Error::other(AccountProbe))).unwrap_err();
        assert_eq!(apt::issue(&e), Some(AccountProbe));
        std::os::unix::fs::symlink(dir.path().join("missing"), &home).unwrap();
        let e = vacant("dev", &home, |_, _| Ok(None)).unwrap_err();
        assert_eq!(apt::issue(&e), Some(AccountHome));
    }
    #[test]
    fn existing_accounts_require_matching_uid_group_and_home() {
        let passwd = "dev:x:1001:1001::/home/dev:/bin/bash";
        let group = "dev:x:1001:";
        assert_eq!(
            check_record("dev", passwd, group, Some(1001)).unwrap(),
            1001
        );
        assert!(check_record("dev", passwd, "dev:x:1002:", Some(1001)).is_err());
        assert!(check_record("dev", passwd, group, Some(1000)).is_err());
        assert!(check_record("dev", passwd, group, None).is_err());
        assert!(check_record("dev", "dev:x:0:0::/home/dev:/bin/bash", group, Some(0)).is_err());
    }
}
