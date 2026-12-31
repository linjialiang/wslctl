//! Register through the WSL client. Never adopt an unrecorded installation.
use super::*;

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

fn residual() -> Failure {
    error(
        "import",
        "windows.install-residual",
        "WSL 安装后已有同名注册或目录内容，无法确认归属。请保留实例和进度，导出报告并核对实例清单，切勿重复安装。",
    )
}

pub(super) fn no_receipt(dir: &Path, name: &str) -> Result<()> {
    for prefix in ["instance", "restored"] {
        let path = dir.join(format!("{prefix}-{name}.json"));
        path_check(&path)?;
        if path
            .try_exists()
            .map_err(|e| crate::recovery::io_error(e, "state.read"))?
        {
            return Err(conflict());
        }
    }
    Ok(())
}

pub(super) fn vacant(t: &Task) -> Result<()> {
    let destination = Path::new(&t.target.location);
    if wslctl_engine::validate_new_instance(&t.target.distro).is_err()
        || t.target.location.split('\\').any(|segment| {
            matches!(
                segment.to_ascii_lowercase().as_str(),
                "docker" | "dockerdesktop" | "docker-desktop" | "rancher-desktop" | "podman"
            )
        })
    {
        return Err(conflict());
    }
    let state = native::local()?.join("state-v3");
    no_receipt(&state, &t.target.distro)?;
    manager::ensure_unlinked(&state, &t.target.location)?;
    let occupied = if t.phase == Phase::Import {
        residual()
    } else {
        conflict()
    };
    if registration(&t.target.distro)?.is_some() {
        return Err(occupied);
    }
    // WSL can have a second name for a path. Also reject descendants of an
    // existing installation, including an otherwise empty child directory.
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(LXSS) {
        Ok(root) => {
            let path = format!(
                "{}\\",
                t.target.location.trim_end_matches('\\').to_lowercase()
            );
            for item in root.enum_keys() {
                let id = item.map_err(|_| invalid())?;
                if !id.starts_with('{') {
                    continue;
                }
                let key = root.open_subkey(id).map_err(|_| invalid())?;
                let registered: String = key.get_value("BasePath").map_err(|_| invalid())?;
                let base = format!(
                    "{}\\",
                    registered
                        .trim_start_matches(r"\\?\")
                        .trim_end_matches('\\')
                        .to_lowercase()
                );
                if path.starts_with(&base) || base.starts_with(&path) {
                    return Err(occupied);
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(_) => return Err(invalid()),
    }
    path_check(destination)?;
    empty(destination).map_err(|_| occupied)
}

pub(super) fn default_manifest() -> Result<()> {
    let unsupported = error(
        "import",
        "windows.wsl-source",
        "WSL 发行版清单已被覆盖、追加或无法读取。请让管理员核对 DistributionListUrl 和 DistributionListUrlAppend，未修改注册表。",
    );
    let key = match RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(LXSS) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(unsupported),
    };
    for name in ["DistributionListUrl", "DistributionListUrlAppend"] {
        match key.get_raw_value(name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(unsupported),
        }
    }
    Ok(())
}

pub(super) fn install(t: &Task) -> Result<String> {
    let distribution = t
        .distribution
        .as_deref()
        .filter(|name| wslctl_storage::valid_distribution(name))
        .ok_or(debian::CHOICE)?;
    progress::send(Event::Stage("核对 Debian 安装目标"));
    default_manifest()?;
    vacant(t)?;
    let parent = Path::new(&t.target.location)
        .parent()
        .ok_or_else(conflict)?;
    fs::create_dir_all(parent).map_err(|e| crate::recovery::io_error(e, "state.write"))?;
    vacant(t)?;
    default_manifest()?;
    progress::send(Event::Stage("使用 WSL 下载并安装 Debian"));
    let result = register(t, distribution);
    if !matches!(&result, Ok(out) if out.code == 0) {
        // A nonzero exit may still have created resources. Never retry the
        // external command, even on a transient network or transport error.
        vacant(t)?;
        result?;
        return Err(error(
            "import",
            "windows.install-debian",
            "WSL 下载或安装 Debian 失败。请查看报告中的 wsl.exit，核对发行版清单、下载网络和安装盘空间。目标仍空，可手动继续。",
        ));
    }
    progress::send(Event::Stage("核验 Debian 注册信息"));
    identity(&t.target).map_err(|_| residual())
}

pub(super) fn probe(task: &Task, args: &[&str]) -> Result<Output> {
    probe_timeout(task, args, 90)
}
pub(super) fn probe_timeout(task: &Task, args: &[&str], timeout: u64) -> Result<Output> {
    if Some(identity(&task.target)?) != task.registration {
        return Err(invalid());
    }
    let mut cmd = vec![
        "--distribution",
        task.target.distro.as_str(),
        "--user",
        "root",
        "--cd",
        "/",
        "--exec",
    ];
    cmd.extend_from_slice(args);
    run("wsl.exe", &cmd, timeout)
}

pub(super) fn verify(t: &Task) -> Result<debian::DebianInfo> {
    progress::send(Event::Stage("读取 Debian 系统信息"));
    if matches!(t.phase, Phase::Inspect | Phase::Verify) {
        no_receipt(&native::local()?.join("state-v3"), &t.target.distro)?;
    }
    if t.registration.as_deref() != Some(identity(&t.target)?.as_str())
        || !matches!(runtime()?,Runtime::Installed(v) if Some(v)>=t.runtime)
    {
        return Err(invalid());
    }
    let os_error = error(
        "verify",
        "windows.os-release",
        "无法核实 Debian 身份、VERSION_ID 或 VERSION_CODENAME。请检查目标实例的 /etc/os-release，保留注册信息后重试核验。",
    );
    let release = probe(t, &["/bin/cat", "/etc/os-release"])?;
    if release.code != 0 {
        return Err(os_error);
    }
    let info = debian::DebianInfo::parse(&release.text).ok_or(os_error)?;
    crate::diagnostics::distro_version(&info.codename, &info.version_id);
    if !info.matches(t) {
        return Err(os_error);
    }
    for (cmd, expected) in [
        (["/usr/bin/uname", "-m"], "x86_64"),
        (["/usr/bin/dpkg", "--print-architecture"], "amd64"),
    ] {
        let output = probe(t, &cmd)?;
        if output.code != 0 || output.text.trim() != expected {
            return Err(error(
                "verify",
                "windows.architecture",
                "无法确认目标为 Debian amd64 和 x86_64 内核。未安装任何软件，请核对发行版和系统架构。",
            ));
        }
    }
    if Some(identity(&t.target)?) != t.registration {
        return Err(invalid());
    }
    Ok(info)
}

pub(super) fn account_probe() -> Failure {
    error(
        "guest",
        "account.probe",
        "无法核实 Debian 账号、组或主目录。已停止创建，请检查目标实例后重试。",
    )
}

pub(super) fn exists(task: &Task, path: &str) -> Result<bool> {
    // Include dangling symlinks. A failed WSL invocation is not absence.
    for test in ["-e", "-L"] {
        let result = probe(task, &["/usr/bin/test", test, path])?;
        match result.code {
            0 => return Ok(true),
            1 if result.text.is_empty() && result.diagnostic.is_empty() => (),
            _ => return Err(account_probe()),
        }
    }
    Ok(false)
}

pub(super) fn present(task: &Task, database: &str, key: &str) -> Result<bool> {
    let result = probe(task, &["/usr/bin/getent", database, key])?;
    debian::account_exists(database, key, result.code, &result.text, &result.diagnostic)
        .ok_or_else(account_probe)
}

pub(super) fn unbound(t: &Task) -> Result<()> {
    if exists(t, "/var/lib/wslctl/base-user")? || exists(t, "/var/lib/wslctl/account")? {
        return Err(error(
            "guest",
            "account.bound",
            "已存在账号绑定记录，无法修改日常用户名。请保留原账号并导出报告。",
        ));
    }
    Ok(())
}

pub(super) fn check_account(t: &Task, user: &str) -> Result<()> {
    progress::send(Event::Stage("检查 Debian 日常账号"));
    if let Err(msg) = wslctl_engine::validate_new_user(user) {
        return Err(error("guest", "account.reserved", msg));
    }
    if let Err(err) = unbound(t) {
        // A configure retry after a failed standalone operation still has the
        // old import-only receipt. Let the agent revalidate its own binding.
        if t.phase == Phase::Complete && t.base_user.is_none() && err.reason == "account.bound" {
            let path = "/var/lib/wslctl/base-user";
            // GNU stat's %f includes the file type. Accept only a regular
            // root-owned file with exactly the permissions set by the agent.
            let stat = probe(t, &["/usr/bin/stat", "-c", "%u:%f", path])?;
            if stat.code != 0 || stat.text.trim() != format!("0:{:x}", 0o100644) {
                return Err(err);
            }
            let result = probe(t, &["/bin/cat", path])?;
            if result.code == 0 && result.text == user {
                return Ok(());
            }
        }
        return Err(err);
    }
    check_vacant(t, user)
}
pub(super) fn check_vacant(t: &Task, user: &str) -> Result<()> {
    wslctl_engine::validate_new_user(user)
        .map_err(|msg| error("guest", "account.reserved", msg))?;
    if present(t, "passwd", user)? {
        return Err(error(
            "guest",
            "account.taken",
            "Debian 中已存在同名账号，请换用其他用户名。",
        ));
    }
    if present(t, "group", user)? {
        return Err(error(
            "guest",
            "account.group",
            "Debian 中已有同名用户组，请换用其他用户名。",
        ));
    }
    if exists(t, &format!("/home/{user}"))? {
        return Err(error(
            "guest",
            "account.home",
            "Debian 主目录已被占用，请换用其他用户名。",
        ));
    }
    check_uid(t)
}
pub(super) fn check_uid(t: &Task) -> Result<()> {
    let conf = "/etc/wsl-distribution.conf";
    if exists(t, conf)? {
        let result = probe(t, &["/bin/cat", conf])?;
        if result.code != 0 {
            return Err(account_probe());
        }
        if let Some(uid) = debian::default_uid(&result.text).map_err(|_| account_probe())?
            && uid != 0
            && (uid != 1000 || present(t, "passwd", "1000")?)
        {
            return Err(error(
                "guest",
                "account.uid",
                "发行版初始化所需的默认 UID 不可用。请核对已有账号与 OOBE 状态，程序未接管任何账号。",
            ));
        }
    }
    Ok(())
}

pub(super) fn catalog(
    settings: &crate::preferences::Settings,
) -> Result<std::collections::BTreeMap<String, (String, String)>> {
    let url = crate::preferences::MANIFEST;
    default_manifest()?;
    let raw = https::metadata(
        settings.proxy_for(url)?.as_deref(),
        url,
        downloaded,
        attempt,
        native::stopped,
    )
    .map_err(|e| download_err("wslCatalog", e))?;
    distributions::parse(&raw)
}

pub(super) fn register(task: &Task, source: &str) -> Result<Output> {
    use sha2::{Digest, Sha256};
    let settings = crate::preferences::load()?;
    let mut args = debian::install_args(&task.target, source);
    if !settings.controlled()? {
        return run("wsl.exe", &args, 0);
    }
    // The CLI cannot inherit an explicit route reliably. Keep registration
    // local, and never fall back to the Store on a network or digest error.
    let (url, digest) = catalog(&settings)?
        .remove(source)
        .ok_or(debian::UNAVAILABLE)?;
    let file = https::distribution(
        settings.proxy_for(&url)?.as_deref(),
        &url,
        downloaded,
        attempt,
        native::stopped,
    )
    .map_err(|e| download_err("wslDistribution", e))?
    .into_temp_path();
    path_check(&file)?;
    let mut guard = File::options()
        .read(true)
        .share_mode(1)
        .open(&file)
        .map_err(|_| STATE)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        native::checkpoint()?;
        let n = guard.read(&mut buf).map_err(|_| STATE)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if format!("{:x}", hash.finalize()) != digest {
        return Err(error(
            "import",
            "windows.distribution-hash",
            "发行版文件与微软清单摘要不符，已停止安装",
        ));
    }
    vacant(task)?;
    default_manifest()?;
    args[1] = "--from-file";
    args[2] = file.to_str().ok_or(STATE)?;
    run("wsl.exe", &args, 0)
}
