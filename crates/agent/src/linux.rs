use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::{Command, ExitCode, Stdio},
};
use tempfile::NamedTempFile;
use wslctl_catalog::{Catalog, Component};
use wslctl_protocol::{Action, ComponentIssue, Receipt, Request, VERSION};
mod accounts;
mod apt;
mod bundle;
pub(crate) mod manage;
mod omz;
mod tools;

type Result<T> = io::Result<T>;
fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("precondition"))
    }
}
const SYSTEM_PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";
const OWNER: &str = "/var/lib/wslctl/base-user";
const UPGRADED: &str = "/var/lib/wslctl/apt-ready";
const DOCKER: &str = "/var/lib/wslctl/docker";
fn command(user: &str, args: &[&str]) -> Command {
    let home = if user == "root" {
        "/root".to_owned()
    } else {
        format!("/home/{user}")
    };
    let mut cmd = if user == "root" {
        Command::new("/usr/bin/env")
    } else {
        let mut c = Command::new("/usr/sbin/runuser");
        c.args(["-u", user, "--", "/usr/bin/env"]);
        c
    };
    cmd.current_dir("/")
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .args([
            "-i",
            "LC_ALL=C",
            "DEBIAN_FRONTEND=noninteractive",
            "GIT_TERMINAL_PROMPT=0",
        ])
        .arg(format!("HOME={home}"))
        .arg(format!("USER={user}"))
        .arg(format!("FNM_DIR={home}/.fnm"))
        .arg(if user == "root" {
            format!("PATH={SYSTEM_PATH}")
        } else {
            format!("PATH={home}/.fnm/aliases/default/bin:/usr/local/bin:{SYSTEM_PATH}")
        })
        .args((args.first() == Some(&"/usr/bin/apt")).then_some("UCF_FORCE_CONFFOLD=1"))
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    cmd
}
fn run_as(user: &str, args: &[&str]) -> Result<String> {
    let out = command(user, args).output()?;
    require(out.status.success())?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
fn run(args: &[&str]) -> Result<String> {
    run_as("root", args)
}
fn apply(args: &[&str]) -> Result<()> {
    require(
        command("root", args)
            .stdout(Stdio::null())
            .status()?
            .success(),
    )
}
fn regular(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(m) => {
            require(m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0)?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn managed(path: &Path, body: &str, write: bool) -> Result<()> {
    if regular(path)? {
        return require(fs::read_to_string(path)? == body);
    }
    require(write)?;
    let mut f = NamedTempFile::new_in(path.parent().unwrap())?;
    f.write_all(body.as_bytes())?;
    f.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    f.as_file().sync_all()?;
    f.persist_noclobber(path)?;
    Ok(())
}
fn detail(id: &str) {
    eprintln!("wslctl:detail:{id}");
}
fn installed(p: &str) -> bool {
    matches!(run(&["dpkg-query","-W","-f=${db:Status-Status}",p]), Ok(s) if s=="installed")
}
fn packages(c: &Component, write: bool, req: &Request, user: &str) -> Result<()> {
    // Mandatory prerequisites first. Optional utilities and extensions need
    // separate transactions so one missing archive never implicates a group.
    let mut groups: Vec<(Option<&str>, Vec<&str>)> = vec![(None, vec![])];
    for p in &c.packages {
        let owner = req.package_owner(&c.id, p);
        if c.id == "fnm" && p == "curl" && owner.is_none() {
            continue;
        }
        if !installed(p) {
            require(write)?;
            if let Some((_, packages)) = groups.iter_mut().find(|(id, _)| *id == owner) {
                packages.push(p);
            } else {
                groups.push((owner, vec![p]));
            }
        } else if write {
            detail(&format!("installed-{p}"));
        }
    }
    for (owner, names) in groups {
        let missing: Vec<_> = names.into_iter().filter(|n| !installed(n)).collect();
        if missing.is_empty() {
            continue;
        }
        if let Some(id) = owner {
            apt::optional(id, &missing, req, user)?;
        } else {
            let mut args = vec!["-y", "--no-remove", "--no-install-recommends", "install"];
            args.extend_from_slice(&missing);
            apt::install(&args, false, req)?;
        }
        for name in missing {
            require(installed(name))?;
            detail(&format!("installed-{name}"));
        }
    }
    Ok(())
}
// Change only the two owned settings. Ambiguous duplicates must be resolved manually.
fn wsl_text(text: &str, user: &str) -> Result<String> {
    let mut out = text.to_owned();
    for (section, key, value) in [("boot", "systemd", "true"), ("user", "default", user)] {
        let mut lines: Vec<_> = out.lines().map(str::to_string).collect();
        let mut start = None;
        let mut found = None;
        let mut active = false;
        for (i, line) in lines.iter().enumerate() {
            let l = line.trim();
            if l.starts_with('[') {
                active = l.eq_ignore_ascii_case(&format!("[{section}]"));
                if active {
                    require(start.is_none())?;
                    start = Some(i + 1)
                }
            } else if active
                && let Some((k, v)) = l.split_once('=')
                && k.trim().eq_ignore_ascii_case(key)
            {
                require(found.is_none())?;
                found = Some((i, v.trim() == value));
            }
        }
        let entry = format!("{key}={value}");
        match (start, found) {
            (_, Some((_, true))) => continue,
            (_, Some((i, false))) => lines[i] = entry,
            (Some(i), None) => lines.insert(i, entry),
            (None, None) => {
                lines.push(format!("[{section}]"));
                lines.push(entry)
            }
        }
        out = lines.join("\n") + "\n";
    }
    Ok(out)
}
fn wsl(user: &str, write: bool) -> Result<bool> {
    let path = Path::new("/etc/wsl.conf");
    let existed = regular(path)?;
    let old = if existed {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let new = wsl_text(&old, user)?;
    if new != old {
        require(write)?;
        if existed {
            managed(Path::new("/etc/wsl.conf.wslctl.bak"), &old, true)?
        }
        let mut tmp = NamedTempFile::new_in("/etc")?;
        tmp.write_all(new.as_bytes())?;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        return Ok(true);
    }
    let systemd = fs::read_to_string("/proc/1/comm")?.trim() == "systemd";
    require(systemd || write)?;
    Ok(!systemd)
}
// Avoid silently following a new Debian major release when sources use "stable".
fn same_suite(policy: &str, code: &str) -> bool {
    let mut main = false;
    for line in policy
        .lines()
        .filter_map(|s| s.trim().strip_prefix("release "))
    {
        if !line.split(',').any(|f| f == "o=Debian") {
            continue;
        }
        let Some(suite) = line.split(',').find_map(|s| s.strip_prefix("n=")) else {
            return false;
        };
        if suite == code {
            main = true
        } else if !suite.starts_with(&format!("{code}-")) {
            return false;
        }
    }
    main
}
fn valid_upgrade_marker(marker: &str) -> bool {
    wslctl_engine::compatible_previous_release(marker)
        || matches!(
            marker,
            VERSION
                | "3.0.0-alpha.16"
                | "3.0.0-alpha.17"
                | "3.0.0-alpha.18"
                | "3.0.0-alpha.19"
                | "3.0.0-alpha.20"
                | "3.0.0-alpha.21"
                | "3.0.0-alpha.22"
                | "3.0.0-alpha.23"
                | "3.0.0-alpha.24"
                | "3.0.0-alpha.25"
                | "0.1.0-rc.1"
        )
}

fn step(c: &Component, user: &str, action: Action, req: &Request) -> Result<bool> {
    let prepare = action == Action::Prepare;
    let finish = action == Action::Finish;
    if c.id == "apt" {
        accounts::prepare(user, false)?;
        if prepare {
            apt::prepare(req, &c.components)?;
        } else if finish && !req.update {
            apt::resume(req, &c.components)?;
        }
    }
    if c.id == "docker" {
        verify_docker_owner(user, finish)?;
    }
    if c.id == "apt" && prepare {
        let mut essentials = c.clone();
        essentials
            .packages
            .retain(|p| matches!(p.as_str(), "ca-certificates" | "adduser" | "sudo"));
        packages(&essentials, true, req, user)?;
    } else {
        if c.id == "apt" && finish {
            detail("apt-tools");
        }
        let write = if matches!(c.id.as_str(), "user" | "wsl") {
            prepare
        } else {
            finish
        };
        packages(c, write, req, user)?;
    }
    if c.id == "docker" {
        managed(Path::new(DOCKER), user, false)?;
    }
    match c.id.as_str() {
        "apt" => (),
        "user" => accounts::configure(user, prepare)?,
        "wsl" => return wsl(user, prepare),
        _ => tools::component(c, user, finish, req)?,
    }
    Ok(false)
}
fn verify_docker_owner(user: &str, allow_new: bool) -> Result<()> {
    if !allow_new || regular(Path::new(DOCKER))? {
        return managed(Path::new(DOCKER), user, false);
    }
    for p in [
        "/run/docker.sock",
        "/etc/docker/daemon.json",
        "/var/lib/docker",
        "/usr/bin/docker",
        "/usr/local/bin/docker",
        "/usr/bin/dockerd",
        "/etc/systemd/system/docker.service",
    ] {
        require(matches!(fs::symlink_metadata(p),Err(e) if e.kind()==io::ErrorKind::NotFound))?;
    }
    Ok(())
}
fn execute(
    items: &[Component],
    action: Action,
    user: &str,
    updating: bool,
    mut operation: impl FnMut(&Component, &str, Action) -> Result<bool>,
) -> Receipt {
    let mut r = Receipt::new(action, user);
    let n = if action == Action::Prepare {
        3
    } else {
        items.len()
    };
    for component in &items[..n] {
        eprintln!("wslctl:{}:{}", action.name(), component.id);
        match operation(component, user, action) {
            Ok(restart) => {
                r.restart |= restart;
                if action == Action::Check {
                    eprintln!("wslctl:verified:{}", component.id);
                } else if !updating
                    && ((action == Action::Prepare && component.id != "apt")
                        || (action == Action::Finish
                            && (component.id == "apt" || r.passed.len() >= 3)))
                {
                    eprintln!("wslctl:done:{}", component.id);
                }
                r.passed.push(component.id.clone())
            }
            Err(e) => {
                r.component = e
                    .get_ref()
                    .and_then(|err| err.downcast_ref::<ComponentIssue>())
                    .cloned();
                r.apt = apt::issue(&e)
                    .or_else(|| r.component.as_ref().and_then(ComponentIssue::apt_issue));
                if r.apt.is_some() {
                    r.apt_result = apt::failure();
                }
                r.failed = Some(component.id.clone());
                break;
            }
        }
    }
    r
}

fn start() -> Result<Receipt> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [mode, user, distro, version] = args.as_slice() else {
        return Err(io::Error::other("arguments"));
    };
    let action = match mode.as_str() {
        "initialize" => Action::Initialize,
        "prepare" => Action::Prepare,
        "finish" => Action::Finish,
        "check" => Action::Check,
        _ => return Err(io::Error::other("action")),
    };
    let c = Catalog::embedded().map_err(io::Error::other)?;
    wslctl_engine::plan(&c, Some(distro), Some(user)).map_err(io::Error::other)?;
    require(
        version == VERSION
            && env::var("WSL_DISTRO_NAME").as_ref() == Ok(distro)
            && fs::read_to_string("/proc/sys/kernel/osrelease")?
                .to_lowercase()
                .contains("microsoft")
            && fs::read_to_string("/etc/os-release")?
                .lines()
                .any(|l| l == "ID=debian" || l == "ID=\"debian\"")
            && run(&["id", "-u"])? == "0"
            && run(&["dpkg", "--print-architecture"])? == "amd64",
    )?;
    let req = read_request(io::stdin().lock())?;
    require(
        req.selection.valid()
            && req.valid_services(action)
            && req.sources.valid()
            && req.proxy.as_deref().is_none_or(wslctl_engine::valid_proxy)
            && req
                .offline
                .iter()
                .chain(&req.cached_packages)
                .chain(&req.baseline)
                .all(|id| req.selection.has(id))
            && (!req.pending || req.selection.has("git"))
            && req
                .identity
                .as_ref()
                .is_none_or(|i| i.valid() && req.selection.has("git")),
    )?;
    let items = req.install_items(&c);
    if req.update {
        let component = if req.update_fnm { "fnm" } else { "ohmyzsh" };
        require(
            action == Action::Finish
                && (req.update_fnm || !req.pending)
                && req.selection.has(component),
        )?;
    }
    if action == Action::Initialize {
        let mut r = Receipt::new(action, user);
        r.bind(&req);
        if let Err(e) = accounts::initialize(user, &req) {
            r.failed = Some("user".into());
            r.apt = apt::issue(&e);
            r.apt_result = apt::failure();
        } else {
            r.passed.push("user".into());
        }
        return Ok(r);
    }
    let mut r = execute(&items, action, user, req.update, |c, u, a| {
        if req.update || (a == Action::Finish && c.id != "apt" && req.rechecked.contains(&c.id)) {
            step(c, u, Action::Check, &req)
        } else {
            step(c, u, a, &req)
        }
    });
    r.bind(&req);
    if r.failed.is_none()
        && matches!(action, Action::Finish | Action::Check)
        && req.selection.has("upgrade")
    {
        let marker = Path::new(UPGRADED);
        if action == Action::Finish && !req.update && !regular(marker)? {
            detail("apt-upgrade");
            if let Err(e) = apt::upgrade(&req) {
                r.component = e
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<ComponentIssue>())
                    .cloned();
                r.apt = apt::issue(&e)
                    .or_else(|| r.component.as_ref().and_then(ComponentIssue::apt_issue));
                if r.apt.is_some() {
                    r.apt_result = apt::failure();
                }
                r.failed = Some("upgrade".into());
            } else {
                managed(marker, VERSION, true)?;
            }
        }
        if r.failed.is_none()
            && (!regular(marker)? || !valid_upgrade_marker(&fs::read_to_string(marker)?))
        {
            r.failed = Some("upgrade".into());
        }
    }
    if req.update_fnm && r.failed.is_none() {
        eprintln!("wslctl:finish:fnm");
        if let Err(e) = tools::runtime::update_fnm(user, &req) {
            r.apt = apt::issue(&e);
            if r.apt.is_some() {
                r.apt_result = apt::failure();
            }
            require(r.passed.pop().as_deref() == Some("fnm"))?;
            r.failed = Some("fnm".into());
        } else {
            eprintln!("wslctl:done:fnm");
        }
    } else if req.update && r.failed.is_none() {
        let zsh = items.iter().find(|c| c.id == "zsh").unwrap();
        eprintln!("wslctl:finish:zsh");
        if omz::install(&zsh.versions["ohmyzsh"], true, &req).is_err() {
            r.passed.truncate(
                r.passed
                    .iter()
                    .position(|id| id == "zsh")
                    .unwrap_or_default(),
            );
            r.failed = Some("zsh".into());
        } else {
            eprintln!("wslctl:done:zsh");
        }
    }
    if r.passed.iter().any(|v| v == "zsh") && req.selection.has("ohmyzsh") {
        r.ohmyzsh = Some(omz::status()?);
    }
    if r.requires_fingerprint() {
        r.gitea_fingerprint = Some(tools::gitea::fingerprint()?);
    }
    Ok(r)
}
fn read_request(source: impl io::BufRead) -> Result<Request> {
    use io::BufRead;
    // Leave stdin available for single-byte cancellation of this transfer.
    let mut bytes = Vec::new();
    let count = source.take(16385).read_until(b'\n', &mut bytes)?;
    require(count <= 16384)?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn entry() -> ExitCode {
    match start() {
        Ok(r) => {
            println!("{}", serde_json::to_string(&r).expect("receipt"));
            if r.failed.is_none() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_known_upgrade_markers() {
        assert!(valid_upgrade_marker(VERSION));
        assert!(valid_upgrade_marker("3.0.0-alpha.16"));
        assert!(valid_upgrade_marker("3.0.0-alpha.17"));
        assert!(valid_upgrade_marker("3.0.0-alpha.18"));
        assert!(valid_upgrade_marker("3.0.0-alpha.25"));
        assert!(valid_upgrade_marker("0.1.0-rc.1"));
        assert!(valid_upgrade_marker("0.1.0-rc.2"));
        for value in [
            "",
            "0.1.0-rc.2\n",
            "0.1.0-rc.02",
            "0.1.0-rc.999999",
            "3.0.0-alpha.16\n",
            "3.0.0-alpha.18\n",
            "3.0.0-alpha.15",
            "4.0.0",
        ] {
            assert!(!valid_upgrade_marker(value));
        }
    }
    #[test]
    fn major_version_boundary() {
        let current = "release o=Debian,a=stable,n=trixie,l=Debian";
        assert!(same_suite(
            &format!("{current}\n release o=Debian,n=trixie-security"),
            "trixie"
        ));
        assert!(!same_suite(current, "bookworm"));
        assert!(!same_suite("release a=now", "trixie"));
    }
    #[test]
    fn merge_and_repeat() {
        let before =
            "[interop]\nenabled=false\n[boot]\ncommand=keep\nsystemd=false\n[user]\ndefault=root\n";
        let body = wsl_text(before, "dev").unwrap();
        assert!(body.contains("enabled=false") && body.contains("command=keep"));
        assert!(body.contains("systemd=true") && body.contains("default=dev"));
        assert_eq!(body, wsl_text(&body, "dev").unwrap());
        assert_eq!(
            wsl_text("", "dev").unwrap(),
            "[boot]\nsystemd=true\n[user]\ndefault=dev\n"
        );
        assert!(wsl_text("[boot]\n[BOOT]\n", "dev").is_err());
        assert!(wsl_text("[user]\ndefault=a\ndefault=b", "dev").is_err());
    }
    #[test]
    fn fail_fast() {
        let c = Catalog::embedded().unwrap();
        let r = execute(&c.base.items, Action::Finish, "dev", false, |item, _, _| {
            assert!(!matches!(item.id.as_str(), "docker" | "fnm"));
            require(item.id != "ssh")?;
            Ok(false)
        });
        assert_eq!(r.failed.as_deref(), Some("ssh"));
        assert_eq!(r.passed.len(), 5);
        assert!(!r.matches(&c, Action::Finish, "dev"));
    }
    #[test]
    fn separate_phases() {
        let c = Catalog::embedded().unwrap();
        for a in [Action::Check, Action::Prepare, Action::Finish] {
            let r = execute(&c.base.items, a, "dev", false, |item, user, action| {
                assert_eq!(action, a);
                assert_eq!(user, "dev");
                Ok(action == Action::Prepare && item.id == "wsl")
            });
            assert!(r.matches(&c, a, "dev"));
            assert_eq!(r.restart, a == Action::Prepare);
        }
    }
    #[test]
    fn user_execution_drops_privileges() {
        let cmd = command("dev", &["node", "--version"]);
        assert_eq!(cmd.get_program(), "/usr/sbin/runuser");
        let args = cmd
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(&args[..5], ["-u", "dev", "--", "/usr/bin/env", "-i"]);
        assert!(args.contains(&"HOME=/home/dev"));
        assert!(!cmd.get_args().any(|v| v == "-c"));
    }
    #[test]
    fn no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("conf");
        assert!(managed(&p, "x", false).is_err());
        assert!(!p.exists());
        fs::write(&p, "external").unwrap();
        assert!(managed(&p, "x", true).is_err());
        assert_eq!(fs::read_to_string(p).unwrap(), "external");
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn control_byte_stays_available_after_bounded_request() {
        let mut data = serde_json::to_vec(&Request::default()).unwrap();
        data.extend(b"\nB");
        let mut input = data.as_slice();
        read_request(&mut input).unwrap();
        let mut byte = [0];
        input.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"B");
        let long = vec![b' '; 16385];
        assert!(read_request(long.as_slice()).is_err());
    }

    #[test]
    fn failed_node_is_distinct_from_failed_fnm_and_no_later_actions_run() {
        let catalog = Catalog::embedded().unwrap();
        let req = Request {
            selection: wslctl_engine::Selection::parse("pnpm").unwrap(),
            ..Default::default()
        };
        let items = req.selection.items(&catalog, false);
        let mut receipt = execute(&items, Action::Finish, "dev", false, |c, _, _| {
            if c.id == "fnm" {
                return Err(io::Error::other(ComponentIssue::new(
                    "node", "network", false,
                )));
            }
            Ok(false)
        });
        receipt.selection = req.selection.clone();
        assert!(receipt.bound(&req, Action::Finish, "dev"));
        assert!(receipt.matches_failure(&items, Action::Finish, "dev"));
        assert_eq!(receipt.passed, ["apt", "user", "wsl"]);
        assert_eq!(receipt.component.unwrap().id, "node");
    }
}
