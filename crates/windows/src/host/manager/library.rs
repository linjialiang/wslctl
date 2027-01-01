//! All actions use the current account's Lxss registrations. Never unregister
//! a partially imported disk or reinterpret it as a fresh installation.
use super::*;
use crate::library::{DIRECTORY, Request, policy::*, safe_dir};
use std::io::Write;
use winreg::enums::{KEY_QUERY_VALUE, KEY_SET_VALUE};
use wslctl_storage::RuntimeUpdate;

const DISK: Failure = Failure::new(
    "import",
    "library.disk",
    "请使用已备份且未占用的 WSL 2 ext4.vhdx。请检查文件是否被移动、替换、链接、已注册或缺少访问权限，然后重新扫描。",
);
const PREPARE: Failure = Failure::new(
    "runtime",
    "library.prepare",
    "准备 WSL 需要管理员权限。请使用当前账号切换管理员模式，再安装或更新平台。",
);
const REGISTRATION: Failure = Failure::new(
    "import",
    "library.registration",
    "WSL 未完成注册或无法核实结果。请保留原盘，刷新实例列表并检查报告中的 wsl.exit、磁盘格式、权限及可用空间。请勿注销或重复安装。",
);
const SELECTION: Failure = Failure::new(
    "import",
    "library.selection",
    "未在当前微软 WSL 在线清单中找到指定的发行版，请刷新列表后重新选择。",
);

fn manager() -> Result<WindowsManager> {
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    path_check(&h.state)?;
    Ok(h)
}
pub(crate) fn platform() -> Result<(bool, crate::runtime::Action)> {
    let action = crate::runtime::plan(runtime()?)?;
    let mut enabled = !matches!(action, crate::runtime::Action::Install);
    if native::admin() {
        enabled = true;
        for name in &Catalog::embedded().map_err(|_| STATE)?.windows.items[0].features {
            enabled &= feature(name)? == "Enabled";
        }
    }
    Ok((enabled, action))
}
fn ready(notify: impl FnOnce(crate::runtime::Action)) -> Result<()> {
    crate::runtime::require_ready(runtime()?, notify)
}
fn online(notify: impl FnOnce(crate::runtime::Action)) -> Result<Vec<String>> {
    ready(notify)?;
    query_after_check()
}
fn query_after_check() -> Result<Vec<String>> {
    install::default_manifest()?;
    progress::send(Event::Stage("从微软 WSL 查询可安装发行版"));
    online_catalog()
}
pub(crate) fn catalog(notify: impl FnOnce(crate::runtime::Action)) -> Result<Value> {
    progress::probe(|| online(notify)).map(group_catalog)
}
fn group_catalog(names: Vec<String>) -> Value {
    let (debian, others): (Vec<_>, Vec<_>) = names
        .into_iter()
        .partition(|s| wslctl_storage::valid_distribution(s));
    json!({"debian":debian,"others":others})
}

fn restart(features: bool, reopen: Option<bool>, phase: RuntimeUpdate) -> Result<Value> {
    let registered = wizard::platform::save(features, reopen.unwrap_or(false), phase)?;
    if phase == RuntimeUpdate::Required {
        crate::diagnostics::mark("update.required", None);
    }
    Ok(json!({
        "platformStage": if features {"features"} else {"runtime"},
        "restartRequired":true,
        "runtimeUpdateRequired":phase!=RuntimeUpdate::Verify,
        "runtimeUpdatePendingVerification":phase==RuntimeUpdate::Verify,
        "checkpointSaved":true,
        "reopenRegistered":registered,
    }))
}
fn prepare(
    dry: bool,
    reopen: Option<bool>,
    update: bool,
    continuation: Option<String>,
    features_only: bool,
) -> Result<Value> {
    let c = Catalog::embedded().map_err(|_| STATE)?;
    let mut h = Windows {
        catalog: &c,
        store: None,
        wizard: false,
    };
    let mut pending = wizard::platform::pending()?;
    // A different executable can request a fresh update manually, but only
    // the same validated checkpoint can waive it in favour of verification.
    if pending == Some(RuntimeUpdate::Verify) && wizard::restore_platform(None).is_none() {
        pending = Some(RuntimeUpdate::Required);
    }
    if let Some(token) = continuation.as_deref()
        && (reopen != Some(true)
            || !native::admin()
            || pending.is_none()
            || wizard::restore_platform(Some(token)).is_none_or(|t| t.waiting))
    {
        return Err(STATE);
    }
    let force = pending.or(update.then_some(RuntimeUpdate::Retry));
    if dry {
        let (version, action) = match force {
            Some(RuntimeUpdate::Verify) => ("unknown".to_owned(), "verify-update"),
            Some(_) => ("unknown".to_owned(), "update-required"),
            None => crate::runtime::describe(runtime()?),
        };
        return Ok(
            json!({"dryRun":true,"distribution":null,"administrator":native::admin(),
            "runtimeUpdateRequired":action=="update-required",
            "runtime": version, "runtimeAction":action}),
        );
    }
    if !native::admin() {
        return Err(PREPARE);
    }
    if h.report(&Target {
        distro: "Debian".into(),
        location: location("Debian")?,
    })?["prerequisitesMet"]
        != true
    {
        return Err(error(
            "host",
            "windows.prerequisite",
            "请检查系统版本、x64 硬件虚拟化及系统盘可用空间（至少 4 GiB）。",
        ));
    }
    if h.features()? {
        return restart(true, reopen, RuntimeUpdate::Required);
    }
    if features_only {
        return Ok(json!({"featuresEnabled":true}));
    }
    let offline = crate::offline::available()
        && (matches!(crate::runtime::selected(), crate::runtime::Source::Local(_))
            || (pending == Some(RuntimeUpdate::Verify)
                && wizard::restore_platform(None).is_some_and(|t| t.offline)));
    let result = if let Some(step) = force {
        h.post_boot(step)
    } else {
        h.runtime().map_err(|e| {
            if e.reason == crate::runtime::NATIVE_FAILED.reason {
                Failure {
                    message: "微软原生安装未完成。请检查网络和 Microsoft Store 服务，重试或选择已核验的微软 MSI。管理员终端可执行 prepare-wsl --yes --wsl-msi github。",
                    ..e
                }
            } else {
                e
            }
        })
    };
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(e) => {
            if crate::runtime::save_update_retry(force, e) {
                wizard::platform::save(false, false, RuntimeUpdate::Retry)?;
            }
            return Err(e);
        }
    };
    match outcome {
        crate::runtime::Outcome::Ready(v) => {
            if offline && v < download::bundled_msi().version {
                return Err(crate::runtime::DIGEST);
            }
            crate::diagnostics::runtime_version(v);
            if force.is_some() {
                wizard::platform::complete()?;
            }
            let mut data = json!({"runtime":v,"restartRequired":false,"runtimeUpdateVerified":force.is_some()});
            if offline {
                data["offlineRuntime"] = json!(true);
            }
            if reopen.is_some() && !offline {
                // Reuse the immediately preceding version check under this same lock.
                let started = Instant::now();
                let catalog = query_after_check();
                crate::diagnostics::online_result(
                    started.elapsed(),
                    catalog.as_ref().ok().map(|names| {
                        names
                            .iter()
                            .filter(|s| wslctl_storage::valid_distribution(s))
                            .count()
                    }),
                );
                data["catalog"] = group_catalog(catalog?);
            }
            Ok(data)
        }
        crate::runtime::Outcome::Restart(_) => restart(false, reopen, RuntimeUpdate::Required),
        crate::runtime::Outcome::UpdateRestart => restart(false, reopen, RuntimeUpdate::Verify),
    }
}

// Check both namespaces before interpreting an instance as external, managed
// or restored. A malformed or unreadable reservation is never treated as absent.
pub(super) fn linked(state: &Path, location: &str) -> Result<bool> {
    let key = receipts::marker_name(location);
    let current = checked_read(&state.join(&key))?;
    let legacy = checked_read(&native::legacy_state()?.join(&key))?;
    receipts::linked(location, current.as_deref(), legacy.as_deref())
}

// Reserve the original directory before invoking WSL. Even if the installer
// crashes immediately after registration this disk stays protected in wslctl.
fn reserve(state: &Path, target: &Target, dry: bool) -> Result<()> {
    let key = receipts::marker_name(&target.location);
    let path = state.join(&key);
    let current = checked_read(&path)?;
    let legacy = checked_read(&native::legacy_state()?.join(&key))?;
    let proposed = serde_json::to_vec(target).map_err(|_| STATE)?;
    // On an explicit new link, validate our proposed reservation against the
    // old one. Keep protection even if the previous product is later removed.
    receipts::linked(
        &target.location,
        Some(current.as_deref().unwrap_or(&proposed)),
        legacy.as_deref(),
    )?;
    if current.is_some() || dry {
        return Ok(());
    }
    let mut file = File::create_new(path).map_err(|_| STATE)?;
    file.write_all(&proposed)
        .and_then(|_| file.sync_all())
        .map_err(|_| STATE)
}
fn inspect(path: &Path) -> Result<String> {
    if !path
        .file_name()
        .is_some_and(|f| f.eq_ignore_ascii_case("ext4.vhdx"))
        || !safe_dir(path.to_str().ok_or(DISK)?)
    {
        return Err(DISK);
    }
    path_check(path).map_err(|_| DISK)?;
    let mut file = File::options()
        .read(true)
        .share_mode(1)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| DISK)?;
    let id = native::disk_id(&file).map_err(|_| DISK)?;
    let meta = file.metadata().map_err(|_| DISK)?;
    let mut magic = [0; 8];
    file.read_exact(&mut magic).map_err(|_| DISK)?;
    if !meta.is_file() {
        return Err(DISK);
    }
    disk_stamp(&magic, id, meta.len(), meta.last_write_time()).ok_or(DISK)
}
fn scan(root: String) -> Result<Value> {
    let root = root.trim_end_matches('\\');
    if !safe_dir(root) {
        return Err(DIRECTORY);
    }
    let dir = Path::new(root);
    path_check(dir)?;
    let mut paths = vec![dir.join("ext4.vhdx")];
    for item in fs::read_dir(dir).map_err(|_| DIRECTORY)? {
        let entry = item.map_err(|_| DIRECTORY)?;
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            paths.push(entry.path().join("ext4.vhdx"));
        }
    }
    paths.sort();
    let mut disks = Vec::new();
    for p in paths {
        if let Ok(stamp) = inspect(&p) {
            disks.push(json!({"path":p,"stamp":stamp}));
        }
    }
    Ok(json!({"disks":disks}))
}
fn register(
    h: &WindowsManager,
    t: &Target,
    distribution: Option<&str>,
    link: Option<(&Path, &str)>,
    dry: bool,
) -> Result<Value> {
    if wslctl_engine::validate_new_instance(&t.distro).is_err() || !safe_dir(&t.location) {
        return Err(DIRECTORY);
    }
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    if all.iter().any(|i| i.kind == Kind::Unknown) {
        return Err(denied());
    }
    h.directory(
        Path::new(&t.location),
        &all,
        if link.is_some() { 0 } else { 4 << 30 },
    )
    .map_err(|_| DIRECTORY)?;
    install::no_receipt(&h.state, &t.distro)?;
    if registration(&t.distro)?.is_some() {
        return Err(conflict());
    }
    let preview =
        json!({"target":t,"distribution":distribution,"inPlace":link.is_some(),"dryRun":dry});
    let out = if let Some((p, stamp)) = link {
        reserve(&h.state, t, dry)?;
        if dry {
            return Ok(preview);
        }
        progress::send(Event::Stage("原地关联 WSL 2 虚拟磁盘"));
        if registration(&t.distro)?.is_some() || inspect(p)? != stamp {
            return Err(DISK);
        }
        run(
            "wsl.exe",
            &link_args(&t.distro, p.to_str().ok_or(DISK)?)?,
            0,
        )?
    } else {
        let source = distribution.ok_or(SELECTION)?;
        let task = Task::new(t.clone(), h.sid.clone());
        install::vacant(&task)?;
        if dry {
            return Ok(preview);
        }
        let parent = Path::new(&t.location).parent().ok_or(DIRECTORY)?;
        fs::create_dir_all(parent).map_err(|_| DIRECTORY)?;
        install::vacant(&task)?;
        install::default_manifest()?;
        progress::send(Event::Stage("通过 WSL 安装所选发行版"));
        install::register(&task, source)?
    };
    if out.code != 0 {
        return Err(REGISTRATION);
    }
    let id = identity(t).map_err(|_| REGISTRATION)?;
    if all.iter().any(|i| i.id.eq_ignore_ascii_case(&id)) {
        return Err(REGISTRATION);
    }
    let mut result = preview;
    if distribution.is_some() {
        result["registration"] = json!(id);
        result["initializationRequired"] = json!(true);
        result["sshState"] = json!("awaiting-initialization");
        result["nextStep"] = json!(
            "在终端用 wsl -d 实例名 完成首次初始化，再到我的实例配置 SSH 密钥，或使用 ssh-keys --distro 实例名 --apply --yes。"
        );
    }
    Ok(result)
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
fn run_key(write: bool) -> Result<Option<RegKey>> {
    let access = if write {
        KEY_QUERY_VALUE | KEY_SET_VALUE
    } else {
        KEY_QUERY_VALUE
    };
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, access) {
        Ok(k) => Ok(Some(k)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(STARTUP),
    }
}
fn entry(i: &Instance) -> String {
    format!("wslctl-{}", i.id)
}
fn current(k: &RegKey, i: &Instance) -> Result<Option<String>> {
    match k.get_value::<String, _>(entry(i)) {
        Ok(cmd) => Ok(Some(cmd)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(STARTUP),
    }
}
fn executable() -> Result<String> {
    let mut path = std::env::current_exe().map_err(|_| STARTUP)?;
    if path
        .file_name()
        .is_some_and(|f| f.eq_ignore_ascii_case("wslctl-cli.exe"))
    {
        path.set_file_name("wslctl.exe");
        if !path.try_exists().map_err(|_| STARTUP)? {
            path.set_file_name("wslctl-offline.exe");
        }
    }
    path_check(&path).map_err(|_| STARTUP)?;
    if !path.is_file() {
        return Err(STARTUP);
    }
    path.into_os_string().into_string().map_err(|_| STARTUP)
}
pub(super) fn enabled(all: &[Instance]) -> Result<Vec<String>> {
    let Some(key) = run_key(false)? else {
        return Ok(vec![]);
    };
    let sid = native::sid()?;
    let mut ids = vec![];
    for i in all {
        if i.backup()
            && let Some(cmd) = current(&key, i)?
            && owned(&cmd, &token(&sid, i))
        {
            ids.push(i.id.clone());
        }
    }
    Ok(ids)
}
pub(super) fn disable(i: &Instance) -> Result<()> {
    let Some(key) = run_key(false)? else {
        return Ok(());
    };
    let Some(cmd) = current(&key, i)? else {
        return Ok(());
    };
    if owned(&cmd, &token(&native::sid()?, i)) {
        let write = run_key(true)?.ok_or(STARTUP)?;
        if current(&write, i)?.as_ref() != Some(&cmd) {
            return Err(STARTUP);
        }
        write.delete_value(entry(i)).map_err(|_| STARTUP)?;
    }
    Ok(())
}
fn startup(
    h: &WindowsManager,
    name: &str,
    expected: Option<&str>,
    enable: bool,
    dry: bool,
) -> Result<Value> {
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    let i = select(&all, name, expected)?;
    let t = token(&h.sid, i);
    let cmd = if enable {
        Some(command(&executable()?, &t)?)
    } else {
        None
    };
    if let Some(k) = run_key(false)?
        && let Some(old) = current(&k, i)?
        && !owned(&old, &t)
    {
        return Err(STARTUP);
    }
    if !dry {
        progress::send(Event::Stage("设置实例登录启动"));
        if let Some(cmd) = cmd {
            let k = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(RUN)
                .map_err(|_| STARTUP)?
                .0;
            if current(&k, i)?.is_some_and(|s| !owned(&s, &t)) {
                return Err(STARTUP);
            }
            k.set_value(entry(i), &cmd).map_err(|_| STARTUP)?;
        } else {
            disable(i)?;
        }
        if enabled(&all)?.contains(&i.id) != enable {
            return Err(STARTUP);
        }
    }
    Ok(json!({"name":i.name,"autostart":enable,"dryRun":dry,"scope":"current-user-logon"}))
}
pub(crate) fn login(t: &str) -> Result<()> {
    if t.len() != 64 || !t.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(STARTUP);
    }
    let h = manager()?;
    let path = h.state.join("task.lock");
    path_check(&path)?;
    let _guard = Store::read_lock(&path).map_err(|_| busy())?;
    if h.state
        .join("pending.json")
        .try_exists()
        .map_err(|_| STATE)?
    {
        return Err(busy());
    }
    ready(|_| {})?;
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    let i = all.iter().find(|i| token(&h.sid, i) == t).ok_or(STARTUP)?;
    select(&all, &i.name, Some(&i.id))?;
    let k = run_key(false)?.ok_or(STARTUP)?;
    if current(&k, i)? != Some(command(&executable()?, t)?) {
        return Err(STARTUP);
    }
    start_session(&h, i)
}
pub(crate) fn start(name: &str, id: &str) -> Result<()> {
    let h = manager()?;
    path_check(&h.state.join("task.lock"))?;
    let _guard = Store::lock(&h.state).map_err(|_| busy())?;
    if h.pending()? {
        return Err(busy());
    }
    ready(|_| {})?;
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    let i = select(&all, name, Some(id))?;
    start_session(&h, i)
}
pub(super) fn start_session(h: &WindowsManager, i: &Instance) -> Result<()> {
    if i.version != 2 {
        return Err(STARTUP);
    }
    if !i.running {
        // The foreground sleep keeps this one WSL session alive. No terminal,
        // shell, forced root, or global shutdown on opt-out.
        let mut child = Command::new(native::system()?.join("wsl.exe"))
            .args([
                "--distribution-id",
                &i.id,
                "--exec",
                "/bin/sleep",
                "infinity",
            ])
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| STARTUP)?;
        return confirm_session(
            h,
            i,
            &mut child,
            |child| {
                child
                    .try_wait()
                    .map(|status| status.is_none())
                    .map_err(|_| STARTUP)
            },
            |child| {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
            },
        );
    }
    Ok(())
}
pub(crate) fn execute(req: Request, dry: bool) -> Result<Value> {
    match req {
        Request::Online => return catalog(|_| {}),
        Request::Scan { root } => return scan(root),
        _ => (),
    }
    let h = manager()?;
    let lock = h.state.join("task.lock");
    path_check(&lock)?;
    let _store = if dry {
        None
    } else {
        Some(Store::lock(&h.state).map_err(|_| busy())?)
    };
    if h.state
        .join("pending.json")
        .try_exists()
        .map_err(|_| STATE)?
    {
        return Err(busy());
    }
    match req {
        Request::Features { reopen } => prepare(dry, Some(reopen), false, None, true),
        Request::Prepare {
            reopen,
            update,
            continuation,
        } => prepare(dry, reopen, update, continuation, false),
        Request::Native {
            distribution,
            target,
        } => {
            let started = Instant::now();
            let list = online(|_| {});
            crate::diagnostics::online_result(started.elapsed(), list.as_ref().ok().map(Vec::len));
            if !list?.contains(&distribution) {
                return Err(SELECTION);
            }
            register(&h, &target, Some(&distribution), None, dry)
        }
        Request::Link {
            name,
            path,
            expected,
        } => {
            ready(|_| {})?;
            link_args(&name, &path)?;
            let p = Path::new(&path);
            let stamp = inspect(p)?;
            if expected.is_some_and(|s| s != stamp) {
                return Err(DISK);
            }
            let location = p.parent().and_then(Path::to_str).ok_or(DISK)?.to_owned();
            register(
                &h,
                &Target {
                    distro: name,
                    location,
                },
                None,
                Some((p, &stamp)),
                dry,
            )
        }
        Request::Startup {
            name,
            enabled,
            expected,
        } => startup(&h, &name, expected.as_deref(), enabled, dry),
        _ => unreachable!(),
    }
}
