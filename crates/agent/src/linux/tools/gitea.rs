//! Keep host ownership records outside the two container bind mounts. Installing
//! can resume after staging, creating the container, starting it or creating the
//! administrator. Inspection never pulls, starts, creates or runs a container.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::Read,
    net::{TcpListener, TcpStream},
    os::unix::fs::chown,
    time::{Duration, Instant},
};
use wslctl_engine::Gitea;

const ROOT: &str = "/var/lib/wslctl/gitea";
const NAME: &str = "wslctl-gitea";
const LABEL: &str = "io.wslctl.gitea";
const CLI: &str = "/usr/local/bin/gitea";
const ADMIN: &str = "wslctl-admin";
const EMAIL: &str = "wslctl-admin@example.invalid";
const SECRETS: [&str; 3] = ["SECRET_KEY", "INTERNAL_TOKEN", "JWT_SECRET"];
const MOUNTS: [(&str, &str, bool); 2] =
    [("data", "/data", true), ("conf", "/data/gitea/conf", false)];

fn docker(limit: &str) -> Command {
    command(
        "root",
        &[
            "/usr/bin/timeout",
            "--kill-after=5s",
            limit,
            "/usr/bin/docker",
            "--host",
            "unix:///var/run/docker.sock",
        ],
    )
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output()?;
    require(out.status.success())?;
    Ok(String::from_utf8(out.stdout)
        .map_err(io::Error::other)?
        .trim()
        .to_owned())
}

fn silent(cmd: &mut Command) -> Result<()> {
    require(cmd.stdout(Stdio::null()).status()?.success())
}

fn daemon_route(data: &str, proxy: Option<&str>) -> bool {
    let mut items = serde_json::Deserializer::from_str(data).into_iter::<String>();
    let (Some(Ok(https)), Some(Ok(bypass)), None) = (items.next(), items.next(), items.next())
    else {
        return false;
    };
    https.trim_end_matches('/') == proxy.unwrap_or("")
        && (proxy.is_none()
            || bypass
                .split(',')
                .all(|v| matches!(v.trim(), "" | "localhost" | "127.0.0.1" | "::1")))
}

#[test]
fn reject_mismatched_daemon_and_no_proxy_bypass() {
    assert!(daemon_route(r#""" """#, None));
    let proxy = Some("http://172.18.0.1:1080");
    assert!(daemon_route(
        r#""http://172.18.0.1:1080" "localhost,127.0.0.1""#,
        proxy
    ));
    assert!(!daemon_route(r#""http://172.18.0.1:1080" "*""#, proxy));
    assert!(!daemon_route(r#""http://172.18.0.1:9000" """#, proxy));
    assert!(!daemon_route(r#""http://172.18.0.1:9000" """#, None));
}

struct Image {
    reference: String,
    manifest: String,
    config: String,
}

impl Image {
    fn pinned() -> Result<Self> {
        let catalog = Catalog::embedded().map_err(io::Error::other)?;
        let docker = catalog
            .base
            .items
            .iter()
            .find(|i| i.id == "docker")
            .ok_or_else(|| io::Error::other("docker"))?;
        let manifest = format!("sha256:{}", docker.sha256["gitea"]);
        Ok(Self {
            reference: format!("docker.io/gitea/gitea@{manifest}"),
            manifest,
            config: format!("sha256:{}", docker.sha256["giteaImage"]),
        })
    }

    // Docker's classic store identifies an image by config digest. The
    // containerd store can report the manifest digest for the same image.
    fn matches(&self, id: &str) -> bool {
        id == self.config || id == self.manifest
    }

    fn verify(&self, pull: bool, proxy: Option<&str>) -> Result<()> {
        let inspect = || {
            output(docker("20s").args([
                "image",
                "inspect",
                "--format",
                "{{.Id}} {{.Os}} {{.Architecture}}",
                &self.reference,
            ]))
        };
        let info = match inspect() {
            Err(_) if pull => {
                if proxy.is_some_and(|p| p.starts_with("socks4://")) {
                    return Err(io::Error::other(ComponentIssue::new(
                        "gitea",
                        "docker-socks4",
                        false,
                    )));
                }
                // Docker CLI flags do not control outbound registry traffic.
                // Only contact the registry through a daemon with a matching route.
                let data = output(docker("20s").args([
                    "info",
                    "--format",
                    "{{json .HTTPSProxy}} {{json .NoProxy}}",
                ]))?;
                if !daemon_route(&data, proxy) {
                    return Err(io::Error::other(ComponentIssue::new(
                        "gitea",
                        "daemon-route",
                        false,
                    )));
                }
                silent(docker("600s").args([
                    "pull",
                    "--platform",
                    "linux/amd64",
                    &self.reference,
                ]))?;
                inspect()?
            }
            result => result?,
        };
        require(
            info.strip_suffix(" linux amd64")
                .is_some_and(|id| self.matches(id)),
        )
    }
}

fn config(cfg: &Gitea) -> String {
    let host = cfg.lan_host.as_deref().unwrap_or("localhost");
    let protocol = if cfg.lan_host.is_some() {
        "https\nCERT_FILE = /data/gitea/conf/cert.pem\nKEY_FILE = /data/gitea/conf/key.pem"
    } else {
        "http"
    };
    format!(
        "RUN_MODE = prod
RUN_USER = git
WORK_PATH = /data/gitea
[repository]
ROOT = /data/git/repositories
[server]
APP_DATA_PATH = /data/gitea
PROTOCOL = {protocol}
DOMAIN = {host}
ROOT_URL = {}
HTTP_PORT = 3000
SSH_DOMAIN = {host}
SSH_PORT = {}
SSH_LISTEN_PORT = 22
DISABLE_SSH = false
LFS_START_SERVER = false
[database]
DB_TYPE = sqlite3
PATH = /data/gitea/gitea.db
[log]
MODE = console
[security]
INSTALL_LOCK = true
SECRET_KEY_URI = file:///data/gitea/conf/SECRET_KEY
INTERNAL_TOKEN_URI = file:///data/gitea/conf/INTERNAL_TOKEN
[oauth2]
JWT_SECRET_URI = file:///data/gitea/conf/JWT_SECRET
[service]
DISABLE_REGISTRATION = true
",
        cfg.url(),
        cfg.ssh_port
    )
}

fn protect(path: &Path, uid: u32, mode: u32) -> Result<()> {
    chown(path, Some(uid), Some(1000))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

fn check_dir(path: &Path, uid: u32) -> Result<()> {
    let m = path.symlink_metadata()?;
    require(m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
}

fn conf_files(lan: bool) -> impl Iterator<Item = &'static str> {
    ["app.ini"]
        .into_iter()
        .chain(SECRETS)
        .chain(lan.then_some(["cert.pem", "key.pem"]).into_iter().flatten())
}

// Files are root-owned, group readable by the image's git account, under a
// root-only parent on the host. Never take ownership of an existing directory.
fn generation(root: &Path, cfg: &Gitea) -> Result<String> {
    check_dir(root, 0)?;
    require(root.symlink_metadata()?.mode() & 0o077 == 0)?;
    check_dir(&root.join("data"), 0)?;
    check_dir(&root.join("data/gitea"), 1000)?;
    check_dir(&root.join("data/gitea/conf"), 0)?;
    let conf = root.join("conf");
    check_dir(&conf, 0)?;
    let mut digest = Sha256::new();
    for name in conf_files(cfg.lan_host.is_some()) {
        let path = conf.join(name);
        let m = path.symlink_metadata()?;
        require(
            m.is_file()
                && m.nlink() == 1
                && m.uid() == 0
                && m.gid() == 1000
                && m.mode() & 0o777 == 0o440
                && (32..=16384).contains(&m.len()),
        )?;
        let bytes = fs::read(path)?;
        if name == "app.ini" {
            require(bytes == config(cfg).as_bytes())?;
        }
        digest.update(Sha256::digest(bytes));
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn provision(root: &Path, cfg: &Gitea, image: &Image) -> Result<()> {
    let stage = tempfile::Builder::new()
        .prefix(".gitea-")
        .tempdir_in(root.parent().unwrap())?;
    let base = stage.path();
    fs::set_permissions(base, fs::Permissions::from_mode(0o700))?;
    fs::create_dir_all(base.join("data/gitea/conf"))?;
    fs::set_permissions(base.join("data"), fs::Permissions::from_mode(0o755))?;
    protect(&base.join("data/gitea"), 1000, 0o755)?;
    fs::set_permissions(
        base.join("data/gitea/conf"),
        fs::Permissions::from_mode(0o755),
    )?;
    let conf = base.join("conf");
    fs::create_dir(&conf)?;
    protect(&conf, 1000, 0o700)?;
    let helper = || {
        let mut cmd = docker("60s");
        cmd.args([
            "run",
            "--rm",
            "--pull=never",
            "--network=none",
            "--log-driver=none",
            "--user",
            "git",
            "--entrypoint",
            CLI,
        ]);
        cmd
    };
    if let Some(host) = &cfg.lan_host {
        silent(helper().args([
            "--mount",
            &format!("type=bind,src={},dst=/keys", conf.display()),
            &image.reference,
            "cert",
            "--host",
            host,
            "--out",
            "/keys/cert.pem",
            "--keyout",
            "/keys/key.pem",
        ]))?;
    }
    protect(&conf, 0, 0o750)?;
    for name in SECRETS {
        // No secret travels through an argument, an environment variable or a Docker log.
        let file = fs::File::create_new(conf.join(name))?;
        require(
            helper()
                .args([&image.reference, "generate", "secret", name])
                .stdout(file)
                .status()?
                .success(),
        )?;
    }
    fs::File::create_new(conf.join("app.ini"))?.write_all(config(cfg).as_bytes())?;
    for name in conf_files(cfg.lan_host.is_some()) {
        protect(&conf.join(name), 0, 0o440)?;
    }
    managed(&base.join("owner"), &generation(base, cfg)?, true)?;
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        base,
        rustix::fs::CWD,
        root,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    let _ = stage.keep();
    Ok(())
}

fn cert_digest(pem: &str) -> Result<String> {
    let body = pem
        .trim()
        .strip_prefix("-----BEGIN CERTIFICATE-----")
        .and_then(|s| s.strip_suffix("-----END CERTIFICATE-----"))
        .ok_or_else(|| io::Error::other("certificate"))?;
    let der = STANDARD
        .decode(body.split_ascii_whitespace().collect::<String>())
        .map_err(io::Error::other)?;
    require(!der.is_empty())?;
    Ok(format!("{:x}", Sha256::digest(der)))
}

pub(crate) fn fingerprint() -> Result<String> {
    let file = Path::new(ROOT).join("conf/cert.pem");
    require(regular(&file)? && file.symlink_metadata()?.len() <= 16384)?;
    cert_digest(&fs::read_to_string(file)?)
}

fn bind_ip(cfg: &Gitea) -> &'static str {
    if cfg.lan_host.is_some() {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    }
}

fn ports(cfg: &Gitea) -> [(&'static str, u16); 2] {
    [("3000/tcp", cfg.web_port), ("22/tcp", cfg.ssh_port)]
}

fn check_ports(cfg: &Gitea) -> Result<()> {
    for (_, port) in ports(cfg) {
        TcpListener::bind((bind_ip(cfg), port))?;
    }
    Ok(())
}

fn create(cfg: &Gitea, image: &Image, owner: &str) -> Result<String> {
    let mut cmd = docker("60s");
    cmd.args([
        "create",
        "--pull=never",
        "--network=bridge",
        "--name",
        NAME,
        "--restart",
        "unless-stopped",
        "--label",
        &format!("{LABEL}={owner}"),
    ]);
    for (inside, outside) in ports(cfg) {
        cmd.args(["--publish", &format!("{}:{outside}:{inside}", bind_ip(cfg))]);
    }
    for (src, dst, writable) in MOUNTS {
        let flags = if writable { "" } else { ",readonly" };
        cmd.args([
            "--mount",
            &format!("type=bind,src={ROOT}/{src},dst={dst}{flags}"),
        ]);
    }
    output(cmd.arg(&image.reference))
}

// The name is only used for discovery. After validation, address the immutable
// container ID for every command, including the one that receives a password.
fn running(c: &Value, id: &str, cfg: &Gitea, image: &Image, owner: &str) -> Result<bool> {
    let host = &c["HostConfig"];
    let bindings = &host["PortBindings"];
    // The entrypoint reads USER_* and GITEA__* settings before the service
    // starts, so a container with extra environment overrides is not ours.
    let env = c["Config"]["Env"]
        .as_array()
        .ok_or_else(|| io::Error::other("environment"))?;
    require(
        env.len() == 3
            && [
                "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                "USER=git",
                "GITEA_CUSTOM=/data/gitea",
            ]
            .iter()
            .all(|v| env.iter().any(|e| e == v)),
    )?;
    require(
        c["Id"] == id
            && c["Name"] == format!("/{NAME}")
            && c["Image"].as_str().is_some_and(|s| image.matches(s))
            && c["Config"]["Labels"][LABEL] == owner
            && c["Config"]["Entrypoint"] == json!(["/usr/bin/entrypoint"])
            && c["Config"]["Cmd"] == json!(["/usr/bin/s6-svscan", "/etc/s6"])
            && host["RestartPolicy"]["Name"] == "unless-stopped"
            && host["NetworkMode"] == "bridge"
            && host["Privileged"] == false
            && bindings.as_object().is_some_and(|b| b.len() == 2),
    )?;
    for (inside, outside) in ports(cfg) {
        require(
            bindings[inside] == json!([{"HostIp": bind_ip(cfg), "HostPort": outside.to_string()}]),
        )?;
    }
    let mounts = c["Mounts"]
        .as_array()
        .ok_or_else(|| io::Error::other("mounts"))?;
    require(mounts.len() == MOUNTS.len())?;
    for (src, dst, writable) in MOUNTS {
        require(mounts.iter().any(|m| {
            m["Type"] == "bind"
                && m["Source"] == format!("{ROOT}/{src}")
                && m["Destination"] == dst
                && m["RW"] == writable
        }))?;
    }
    match c["State"]["Status"].as_str() {
        Some("running") => Ok(true),
        Some("created" | "exited") => Ok(false),
        _ => Err(io::Error::other("container state")),
    }
}

fn check_health(body: &str) -> Result<()> {
    // The unconfigured installation wizard can return HTTP 200 and "pass",
    // but it never reports a successful database or cache check.
    let report: Value = serde_json::from_str(body).map_err(|_| io::Error::other("health"))?;
    require(
        report["status"] == "pass"
            && ["database:ping", "cache:ping"]
                .iter()
                .all(|name| report["checks"][*name][0]["status"] == "pass"),
    )
}

fn healthy(cfg: &Gitea) -> Result<()> {
    // Always connect directly to the guest's loopback. In LAN mode preserve
    // the chosen TLS name and validate the staged certificate without -k.
    let mut curl = command(
        "root",
        &[
            "/usr/bin/curl",
            "-q",
            "--silent",
            "--fail",
            "--noproxy",
            "*",
            "--connect-timeout",
            "1",
            "--max-time",
            "2",
            "--max-filesize",
            "16384",
            "--connect-to",
            &format!("::127.0.0.1:{}", cfg.web_port),
        ],
    );
    if cfg.lan_host.is_some() {
        curl.args(["--cacert", &format!("{ROOT}/conf/cert.pem")]);
    }
    check_health(&output(curl.arg(format!("{}api/healthz", cfg.url())))?)?;
    let timeout = Duration::from_secs(2);
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], cfg.ssh_port).into(), timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    let mut banner = [0; 8];
    stream.read_exact(&mut banner)?;
    require(&banner == b"SSH-2.0-")
}

fn has_admin(list: &str) -> Result<bool> {
    let mut rows = list
        .lines()
        .map(|line| line.split_ascii_whitespace().collect::<Vec<_>>());
    require(rows.next().is_some_and(|cols| {
        cols == [
            "ID", "Username", "Email", "IsActive", "IsAdmin", "2FA", "Type",
        ]
    }))?;
    let Some(row) = rows.next() else {
        return Ok(false);
    };
    require(row.starts_with(&["1", ADMIN, EMAIL, "true", "true"]) && rows.next().is_none())?;
    Ok(true)
}

fn admin_command(id: &str) -> Command {
    let mut cmd = docker("60s");
    cmd.args([
        "exec",
        "--interactive",
        "--user",
        "git",
        id,
        CLI,
        "admin",
        "user",
        "create",
        "--username",
        ADMIN,
        "--email",
        EMAIL,
        "--admin",
        "--must-change-password=true",
        "--password-file",
        "-",
    ]);
    cmd.stdin(Stdio::piped()).stdout(Stdio::null());
    cmd
}

fn initialize_admin(id: &str, password: &str) -> Result<()> {
    let exists = || {
        has_admin(&output(docker("30s").args([
            "exec", "--user", "git", id, CLI, "admin", "user", "list",
        ]))?)
    };
    // A timeout after the DB commit must never result in a password reset.
    if !exists()? {
        let mut child = admin_command(id).spawn()?;
        let sent = child.stdin.take().unwrap().write_all(password.as_bytes());
        require(child.wait()?.success())?;
        sent?;
        require(exists()?)?;
    }
    Ok(())
}

fn database(root: &Path) -> Result<()> {
    let db = root.join("data/gitea/gitea.db").symlink_metadata()?;
    require(db.is_file() && db.uid() == 1000 && db.nlink() == 1 && db.len() > 0)
}

fn needs_bootstrap(present: bool, saved: bool, ready: bool, can_initialize: bool) -> Result<bool> {
    match (present, saved, ready) {
        (true, true, true) => Ok(false),
        // Staged only, or interrupted between docker create and saving its ID.
        (_, false, false) | (true, true, false) if can_initialize => Ok(true),
        _ => Err(io::Error::other("incomplete Gitea installation")),
    }
}

pub(super) fn ensure(write: bool, req: &Request) -> Result<()> {
    let cfg = req
        .gitea
        .as_ref()
        .filter(|c| c.valid())
        .ok_or_else(|| io::Error::other("gitea"))?;
    let password = req.gitea_password.as_deref();
    let root = Path::new(ROOT);
    check_dir(root.parent().unwrap(), 0)?;
    let mut id = output(docker("20s").args([
        "container",
        "ls",
        "--all",
        "--no-trunc",
        "--filter",
        &format!("name=^/{NAME}$"),
        "--format",
        "{{.ID}}",
    ]))?;
    let image = Image::pinned()?;
    match root.symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            require(write && password.is_some() && id.is_empty())?;
            check_ports(cfg)?;
            image.verify(true, req.proxy.as_deref())?;
            provision(root, cfg, &image)?;
        }
        result => {
            result?;
            image.verify(false, None)?;
        }
    }
    let owner = generation(root, cfg)?;
    managed(&root.join("owner"), &owner, false)?;
    let saved = root.join("container");
    let ready = root.join("ready");
    let bootstrap = needs_bootstrap(
        !id.is_empty(),
        regular(&saved)?,
        regular(&ready)?,
        write && password.is_some(),
    )?;
    if !bootstrap {
        database(root)?;
        managed(&ready, &id, false)?;
    }
    if id.is_empty() {
        check_ports(cfg)?;
        id = create(cfg, &image, &owner)?;
    }
    require(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let inspect = || -> Result<bool> {
        let info =
            output(docker("20s").args(["container", "inspect", "--format", "{{json .}}", &id]))?;
        let c = serde_json::from_str(&info).map_err(|_| io::Error::other("container"))?;
        running(&c, &id, cfg, &image, &owner)
    };
    let started = inspect()?;
    managed(&saved, &id, bootstrap)?;
    if !started {
        require(write)?;
        check_ports(cfg)?;
        silent(docker("60s").args(["start", &id]))?;
    }
    let deadline = Instant::now() + Duration::from_secs(if write { 90 } else { 10 });
    while let Err(err) = healthy(cfg) {
        if Instant::now() >= deadline {
            return Err(err);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    require(inspect()?)?;
    database(root)?;
    if bootstrap {
        initialize_admin(&id, password.ok_or_else(|| io::Error::other("admin"))?)?;
        managed(&ready, &id, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_only_initial_install_and_reject_a_lost_container() {
        for (container, saved) in [(false, false), (true, false), (true, true)] {
            assert!(needs_bootstrap(container, saved, false, true).unwrap());
            assert!(needs_bootstrap(container, saved, false, false).is_err());
        }
        for may_write in [true, false] {
            assert!(!needs_bootstrap(true, true, true, may_write).unwrap());
            assert!(needs_bootstrap(false, true, false, may_write).is_err());
            assert!(needs_bootstrap(false, true, true, may_write).is_err());
            assert!(needs_bootstrap(true, false, true, may_write).is_err());
        }
    }

    #[test]
    fn installation_wizard_is_not_a_healthy_service() {
        let mut reply = json!({"status": "pass"});
        assert!(check_health(&reply.to_string()).is_err());
        reply["checks"] =
            json!({"database:ping":[{"status":"pass"}],"cache:ping":[{"status":"pass"}]});
        assert!(check_health(&reply.to_string()).is_ok());
        reply["checks"]["database:ping"][0]["status"] = json!("fail");
        assert!(check_health(&reply.to_string()).is_err());
    }

    #[test]
    fn locked_sqlite_install_with_distinct_local_and_lan_endpoints() {
        let mut cfg = Gitea::default();
        assert_eq!(bind_ip(&cfg), "127.0.0.1");
        assert_eq!(ports(&cfg), [("3000/tcp", 3000), ("22/tcp", 2222)]);
        let local = config(&cfg);
        assert!(local.contains("ROOT_URL = http://localhost:3000/"));
        assert!(!local.contains("CERT_FILE"));
        cfg.lan_host = Some("git.lan".into());
        cfg.web_port = 443;
        cfg.ssh_port = 2400;
        let lan = config(&cfg);
        assert_eq!(bind_ip(&cfg), "0.0.0.0");
        assert!(lan.contains("PROTOCOL = https\nCERT_FILE = /data/gitea/conf/cert.pem"));
        assert!(lan.contains("ROOT_URL = https://git.lan:443/"));
        assert!(lan.contains("SSH_DOMAIN = git.lan\nSSH_PORT = 2400"));
        for text in [local, lan] {
            for key in [
                "DB_TYPE = sqlite3",
                "INSTALL_LOCK = true",
                "DISABLE_REGISTRATION = true",
            ] {
                assert!(text.contains(key));
            }
            for name in SECRETS {
                assert!(text.contains(&format!("{name}_URI = file:///data/gitea/conf/{name}")));
            }
            assert!(!text.contains("PASSWD"));
        }
    }

    #[test]
    fn container_must_match_owner_image_command_bindings_and_mounts() {
        let cfg = Gitea::default();
        let image = Image::pinned().unwrap();
        assert!(image.reference.starts_with("docker.io/gitea/gitea@sha256:"));
        assert!(image.matches(&image.manifest));
        let c = json!({
            "Id": "fixture", "Name": "/wslctl-gitea", "Image": image.config,
            "Config": {
                "Labels": {"io.wslctl.gitea":"ours"}, "Entrypoint":["/usr/bin/entrypoint"],
                "Env":["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin","USER=git","GITEA_CUSTOM=/data/gitea"],
                "Cmd":["/usr/bin/s6-svscan", "/etc/s6"]
            },
            "State": {"Status":"running"},
            "HostConfig": {
                "RestartPolicy":{"Name":"unless-stopped"}, "Privileged":false, "NetworkMode":"bridge",
                "PortBindings": {
                    "3000/tcp":[{"HostIp":"127.0.0.1","HostPort":"3000"}],
                    "22/tcp":[{"HostIp":"127.0.0.1","HostPort":"2222"}]
                }
            },
            "Mounts":[
                {"Type":"bind","Source":format!("{ROOT}/data"),"Destination":"/data","RW":true},
                {"Type":"bind","Source":format!("{ROOT}/conf"),"Destination":"/data/gitea/conf","RW":false}
            ]
        });
        let verify = |data: &Value| running(data, "fixture", &cfg, &image, "ours");
        assert!(verify(&c).unwrap());
        let mut stopped = c.clone();
        stopped["State"]["Status"] = json!("exited");
        assert!(!verify(&stopped).unwrap());
        for field in [
            "/Id",
            "/Image",
            "/Config/Labels/io.wslctl.gitea",
            "/Config/Entrypoint/0",
            "/Config/Env/2",
            "/HostConfig/NetworkMode",
            "/HostConfig/PortBindings/22~1tcp/0/HostIp",
            "/HostConfig/RestartPolicy/Name",
            "/Mounts/0/Source",
            "/Mounts/1/RW",
            "/State/Status",
        ] {
            let mut foreign = c.clone();
            *foreign.pointer_mut(field).unwrap() = json!("foreign");
            assert!(verify(&foreign).is_err(), "{field}");
        }
    }

    #[test]
    fn only_create_in_an_empty_install_and_resume_after_the_database_commit() {
        let header = "ID  Username Email IsActive IsAdmin 2FA Type";
        let ours = format!("{header}\n1 {ADMIN} {EMAIL} true true false Individual");
        assert!(!has_admin(header).unwrap());
        assert!(has_admin(&ours).unwrap());
        for invalid in [
            "",
            "error",
            &ours.replace(ADMIN, "other"),
            &ours.replace("true", "false"),
            &format!("{ours}\n2 other other@invalid true true false Individual"),
        ] {
            assert!(has_admin(invalid).is_err());
        }
        let cmd = admin_command("immutable-id");
        let args = cmd
            .get_args()
            .map(|v| v.to_str().unwrap())
            .collect::<Vec<_>>();
        assert!(args.ends_with(&["--must-change-password=true", "--password-file", "-"]));
        assert!(!args.contains(&"--password"));
        assert!(args.contains(&"--interactive"));
    }

    #[test]
    fn fingerprint_hashes_der_and_rejects_a_private_key_or_chain() {
        let sample = "-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n";
        assert_eq!(
            cert_digest(sample).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(cert_digest(&sample.replace("CERTIFICATE", "PRIVATE KEY")).is_err());
        assert!(cert_digest(&sample.repeat(2)).is_err());
    }
}
