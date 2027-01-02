use super::{Runtime, classify_version, decode, deployment::*, native};
use crate::progress::{self, Event};
use crate::{
    diagnostics::mark,
    recovery::{failure, storage},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};
use wslctl_catalog::Catalog;
use wslctl_download::{self as download, https};
use wslctl_storage::{Phase, Software, Store, Target, Task};

mod bootstrap;
pub mod gitea;
mod guest;
mod install;
mod ssh_guest;
use install::check_account;
pub(crate) mod manager;
pub mod wizard;
const STATE: Failure = Failure {
    stage: "state",
    reason: "windows.state",
    message: "无法读取或保存任务，请核对原账号、安装器版本和目录权限",
    code: 1,
};
fn error(stage: &'static str, reason: &'static str, message: &'static str) -> Failure {
    Failure::new(stage, reason, message)
}
fn conflict() -> Failure {
    error(
        "host",
        "windows.conflict",
        "实例已存在、路径不安全或非空，未接管任何资源",
    )
}
fn invalid() -> Failure {
    error(
        "verify",
        "windows.identity",
        "无法核实注册 ID、路径、WSL 版本或 Debian 身份",
    )
}
fn download_err(source: &'static str, e: download::Error) -> Failure {
    match e {
        download::Error::Cancelled => Failure {
            code: 130,
            stage: "download",
            reason: "windows.cancelled",
            message: "已停止下载，恢复时会重新下载未完成的文件",
        },
        download::Error::Metadata => error(
            "download",
            "windows.metadata",
            "无法确认上游正式版或 x64 镜像信息",
        ),
        download::Error::Transfer(issue) => {
            crate::network::remember(source, issue);
            if issue.attempt == 0 {
                crate::diagnostics::attempt_failed(issue);
            }
            error("download", "windows.transfer", issue.message())
        }
    }
}
pub fn backup_location() -> Result<String> {
    Ok(crate::paths::Paths::load()?.backup)
}
pub fn location(distro: &str) -> Result<String> {
    Ok(format!(
        r"{}\{distro}",
        crate::paths::Paths::load()?.install
    ))
}
pub(crate) fn path_check(path: &Path) -> Result<()> {
    let s = path.to_str().ok_or_else(conflict)?;
    if !validate_location(s) {
        return Err(conflict());
    }
    native::free(&s[..3])?;
    for part in path.ancestors() {
        match part.symlink_metadata() {
            Ok(m) if m.file_attributes() & 0x400 != 0 => return Err(conflict()),
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(crate::recovery::io_error(e, "state.read")),
        }
    }
    Ok(())
}
fn empty(path: &Path) -> Result<()> {
    path_check(path)?;
    match path.read_dir() {
        Ok(mut entries) => {
            if entries.next().is_none() {
                Ok(())
            } else {
                Err(conflict())
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(conflict()),
    }
}

struct Output {
    code: i32,
    text: String,
    diagnostic: String,
}
fn attempt(n: u64, failure: Option<download::Transfer>) {
    if let Some(e) = failure {
        crate::diagnostics::attempt_failed(e);
    } else {
        progress::send(Event::Attempt(n))
    }
}
fn downloaded(received: u64, total: Option<u64>) {
    progress::send(Event::Download { received, total })
}
fn run(program: &str, args: &[&str], seconds: u64) -> Result<Output> {
    run_input(program, args, seconds, &[])
}
fn run_input(program: &str, args: &[&str], seconds: u64, input: &[u8]) -> Result<Output> {
    run_with_progress(program, args, seconds, input, false)
}

fn run_with_progress(
    program: &str,
    args: &[&str],
    seconds: u64,
    input: &[u8],
    account_agent: bool,
) -> Result<Output> {
    let failure = error("windows", "windows.command", "无法执行 Windows 系统程序");
    native::checkpoint()?;
    // Guest checks and recovery can also be requested from the CLI without
    // first visiting the catalog. Do not let them pre-empt a pending update.
    if program == "wsl.exe" && args.first() == Some(&"--distribution") {
        wizard::platform::gate()?;
    }
    // WSL installation is confirmed by exit code and registry checks. Avoid
    // inherited output handles delaying the registration checkpoint.
    let exit_only = status_only(program, args);
    let capture = || {
        if exit_only {
            Stdio::null()
        } else {
            Stdio::piped()
        }
    };
    let mut child = Command::new(native::system()?.join(program))
        // Let DISM/MSI/WSL install finish before honouring console cancellation.
        .creation_flags(
            windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP
                | windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
        )
        .args(args)
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(capture())
        .stderr(capture())
        .spawn()
        .map_err(|_| failure)?;
    fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<Vec<u8>>> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.by_ref().take(1024 * 1024).read_to_end(&mut bytes)?;
            io::copy(&mut pipe, &mut io::sink())?;
            Ok(bytes)
        })
    }
    let out = child.stdout.take().map(drain);
    let diag = child.stderr.take().map(|stderr| {
        if program != "wsl.exe" || !(account_agent || args.contains(&wslctl_protocol::AGENT)) {
            return drain(stderr);
        }
        thread::spawn(move || {
            use std::io::BufRead;
            let mut stream = io::BufReader::new(stderr);
            let mut buf = [0; 256];
            let mut len = 0;
            let mut transfer = None;
            loop {
                let input = stream.fill_buf()?;
                if input.is_empty() {
                    break;
                }
                for &b in input {
                    if b == b'\n' {
                        if len < buf.len()
                            && let Some(event) = progress::component(&buf[..len])
                        {
                            if account_agent && !matches!(&event, Event::AptPackages { names, .. }
                                if names.iter().all(|n| matches!(*n, "openssh-server" | "iproute2"))) {
                                len = 0;
                                continue;
                            }
                            match &event {
                                Event::Detail { id, status } => {
                                    transfer = (*status == "detail"
                                        && matches!(
                                            *id,
                                            "node-install" | "fnm-download" | "pnpm-install"
                                        ))
                                    .then_some(0)
                                }
                                Event::Download { received, .. } => {
                                    if !transfer
                                        .is_some_and(|prev| *received == 0 || *received >= prev)
                                    {
                                        len = 0;
                                        continue;
                                    }
                                    transfer = Some(*received);
                                }
                                Event::Component { .. } => transfer = None,
                                _ => (),
                            }
                            progress::send(event)
                        }
                        len = 0;
                    } else if len < buf.len() {
                        buf[len] = b;
                        len += 1
                    }
                }
                let n = input.len();
                stream.consume(n);
            }
            Ok(vec![])
        })
    });
    let mut control = None;
    if let Some(mut pipe) = child.stdin.take() {
        use std::io::Write;
        if pipe
            .write_all(input)
            .and_then(|_| pipe.write_all(b"\n"))
            .is_err()
        {
            drop(pipe);
            let _ = child.wait();
            return Err(failure);
        }
        if args.contains(&"finish") {
            crate::decision::take_switch();
            control = Some(pipe);
        }
    }
    let start = Instant::now();
    let interruptible =
        program == "wsl.exe" && matches!(args, ["--version"] | ["--list", "--online"]);
    let mut next_report = 30;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|_| failure)? {
            break s;
        }
        let elapsed = start.elapsed().as_secs();
        if control.is_some() && (native::stopped() || crate::decision::take_switch()) {
            use std::io::Write;
            if let Some(mut pipe) = control.take() {
                if native::stopped() {
                    let _ = pipe.write_all(b"P");
                } else if pipe.write_all(b"B").is_ok() {
                    guest::confirm_switch();
                }
            }
        }
        if elapsed >= next_report {
            progress::send(Event::Waiting { seconds: elapsed });
            next_report = elapsed + 30;
        }
        if (interruptible || crate::network::cancelled())
            && let Err(stop) = native::checkpoint()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(stop);
        }
        if seconds > 0 && start.elapsed() >= Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error(
                "windows",
                "windows.timeout",
                "系统探测超时，请核对目标状态",
            ));
        }
        thread::sleep(Duration::from_millis(100));
    };
    let code = status.code().ok_or(failure)?;
    if !progress::PICKER_PROBE.get() {
        crate::diagnostics::command_exit(program, code);
    }
    if exit_only {
        return Ok(Output {
            code,
            text: String::new(),
            diagnostic: String::new(),
        });
    }
    let (out, diag) = (out.ok_or(failure)?, diag.ok_or(failure)?);
    let grace = output_grace(seconds, start.elapsed());
    let exited = Instant::now();
    while !out.is_finished() || !diag.is_finished() {
        if interruptible || crate::network::cancelled() {
            native::checkpoint()?;
        }
        if exited.elapsed() >= grace {
            if program == "wsl.exe" && args == ["--list", "--online"] {
                // The command already exited. A pipe inherited by a descendant
                // cannot establish a network timeout or a complete list.
                return Err(if code == 0 {
                    debian::INVALID
                } else {
                    debian::FAILED
                });
            }
            return Err(error(
                "windows",
                "windows.timeout",
                "系统命令已退出，但输出管道未关闭。请先核对报告中最近一步的退出码和目标状态。",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    let read = |h: thread::JoinHandle<io::Result<Vec<u8>>>| -> Result<String> {
        let bytes = h.join().map_err(|_| failure)?.map_err(|_| failure)?;
        if program == "wsl.exe" && args == ["--list", "--online"] && bytes.len() >= 1024 * 1024 {
            return Err(debian::INVALID);
        }
        if program == "wsl.exe" && args.last() == Some(&"--networking-mode") {
            // The mode is ASCII. Preserve guest bytes after UTF-16 WSL diagnostics.
            return Ok(crate::nat::decode_mode(&bytes));
        }
        Ok(decode(&bytes))
    };
    Ok(Output {
        code,
        text: read(out)?,
        diagnostic: read(diag)?,
    })
}

fn registration(name: &str) -> Result<Option<(String, String, u32)>> {
    let root = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
    {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(invalid()),
    };
    let mut found = None;
    for id in root.enum_keys() {
        let id = id.map_err(|_| invalid())?;
        if !id.starts_with('{') {
            continue;
        }
        let key = root.open_subkey(&id).map_err(|_| invalid())?;
        let distro: String = key.get_value("DistributionName").map_err(|_| invalid())?;
        if name.eq_ignore_ascii_case(&distro) {
            if found.is_some() {
                return Err(invalid());
            }
            let path: String = key.get_value("BasePath").map_err(|_| invalid())?;
            let ver: u32 = key.get_value("Version").map_err(|_| invalid())?;
            found = Some((id, path, ver))
        }
    }
    Ok(found)
}
fn identity(t: &Target) -> Result<String> {
    let destination = Path::new(&t.location);
    path_check(destination)?;
    let (id, path, version) = registration(&t.distro)?.ok_or_else(invalid)?;
    let registered = path.trim_start_matches(r"\\?\").trim_end_matches('\\');
    if version != 2
        || !debian::registration_id(&id)
        || !registered.eq_ignore_ascii_case(&t.location)
        || !destination.is_dir()
    {
        return Err(invalid());
    }
    Ok(id)
}
pub(crate) fn online_distributions() -> Result<Vec<String>> {
    wizard::platform::gate()?;
    install::default_manifest()?;
    query_online()
}
fn query_online() -> Result<Vec<String>> {
    debian::debian_only(online_catalog()?)
}
fn online_catalog() -> Result<Vec<String>> {
    let settings = crate::preferences::load()?;
    if settings.controlled()? {
        return Ok(install::catalog(&settings)?.into_keys().collect());
    }
    let out = run("wsl.exe", &["--list", "--online"], 30).map_err(|e| match e.reason {
        "windows.timeout" => debian::TIMEOUT,
        "windows.wsl-online-invalid" => e,
        _ if e.code == 130 => e,
        _ => debian::FAILED,
    })?;
    crate::runtime::check_list_output(&out.text, &out.diagnostic)?;
    debian::online_catalog(out.code, &out.text)
}

pub(crate) fn runtime() -> Result<Runtime> {
    wizard::platform::gate()?;
    installed_runtime()
}
fn installed_runtime() -> Result<Runtime> {
    if !bootstrap::present()? {
        return Ok(Runtime::BootstrapPrompt);
    }
    if !native::system()?
        .join("wsl.exe")
        .try_exists()
        .map_err(|_| crate::runtime::UNKNOWN)?
    {
        return Ok(Runtime::Unknown);
    }
    probe_version()
}
fn probe_version() -> Result<Runtime> {
    let r = run("wsl.exe", &["--version"], 30)?;
    // A registered service/package plus the inbox bootstrap prompt is
    // inconsistent. Never replace that installation automatically.
    Ok(match classify_version(r.code, &r.text, &r.diagnostic) {
        Runtime::BootstrapPrompt => Runtime::Unknown,
        status => status,
    })
}
fn feature(name: &str) -> Result<String> {
    progress::send(Event::Stage(if name == "VirtualMachinePlatform" {
        "DISM 检查虚拟机平台"
    } else {
        "DISM 检查 Linux 子系统"
    }));
    let opt = format!("/FeatureName:{name}");
    let r = run(
        "dism.exe",
        &["/English", "/Online", "/Get-FeatureInfo", &opt],
        90,
    )?;
    if r.code == 0
        && let Some(v) = r
            .text
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find_map(|(k, v)| (k.trim() == "State").then(|| v.trim().to_owned()))
    {
        return Ok(v);
    }
    Err(error(
        "features",
        "windows.feature",
        "无法核实 Windows 可选功能状态",
    ))
}

struct Windows<'a> {
    catalog: &'a Catalog,
    store: Option<Store>,
    wizard: bool,
}
impl Windows<'_> {
    fn source(&self, key: &'static str) -> Result<Vec<u8>> {
        native::checkpoint()?;
        let url = self.catalog.windows.sources.get(key).ok_or(STATE)?;
        https::metadata(
            &crate::preferences::load()?,
            url,
            downloaded,
            attempt,
            native::stopped,
        )
        .map_err(|e| download_err(key, e))
    }
    fn report(&self, target: &Target) -> Result<Value> {
        let nt = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .map_err(|_| invalid())?;
        let build: u32 = nt
            .get_value::<String, _>("CurrentBuildNumber")
            .map_err(|_| invalid())?
            .parse()
            .map_err(|_| invalid())?;
        let (x64, virt) = native::platform();
        let admin = native::admin();
        let mut features = serde_json::Map::new();
        for name in &self.catalog.windows.items[0].features {
            features.insert(
                name.clone(),
                if admin {
                    json!(feature(name)?)
                } else {
                    Value::Null
                },
            );
        }
        let bytes = native::free(&target.location[..3])?;
        let registered = registration(&target.distro)?.is_some();
        let ready = x64
            && virt
            && build >= self.catalog.windows.defaults.minimum_build
            && bytes >= 4u64 << 30;
        Ok(
            json!({"build":build,"x64":x64,"virtualization":virt,"administrator":admin,"features":features,"freeBytes":bytes,"registered":registered,"prerequisitesMet":ready}),
        )
    }
}

impl Host for Windows<'_> {
    fn boot(&self) -> u64 {
        native::boot()
    }
    fn save(&mut self, t: &Task) -> Result<()> {
        if let Some(runtime) = t.runtime {
            crate::diagnostics::runtime_version(runtime);
        }
        mark("state.write", None);
        self.store.as_ref().ok_or(STATE)?.save(t).map_err(storage)?;
        mark("commit.ok", None);
        native::checkpoint()?;
        if t.runtime_update == Some(wslctl_storage::RuntimeUpdate::Required) {
            mark("update.required", None);
        }
        if t.runtime_update == Some(wslctl_storage::RuntimeUpdate::Retry)
            || t.runtime_update.is_some() && t.reboot_boot_time.is_none()
        {
            return Ok(());
        }
        progress::send(Event::Stage(match t.phase {
            Phase::Features => "启用 Windows 系统功能",
            Phase::Runtime => "检查 WSL 运行时",
            Phase::Import => "准备通过 WSL 安装 Debian",
            Phase::Inspect => "保存 Debian 注册信息",
            Phase::Verify => "核对实例与发行版",
            Phase::Complete => "完成验证",
        }));
        if std::io::IsTerminal::is_terminal(&io::stderr()) {
            eprintln!(
                "{}",
                crate::i18n::text(match t.phase {
                    Phase::Features => "正在核对 Windows 系统功能…",
                    Phase::Runtime => "正在核对本机 WSL 运行时…",
                    Phase::Import => "正在准备通过 WSL 安装 Debian…",
                    Phase::Inspect => "已保存注册信息，正在读取 Debian 系统信息…",
                    Phase::Verify => "正在核实发行版和实例归属…",
                    Phase::Complete => "验证完成。",
                })
            );
        }
        Ok(())
    }
    fn vacant(&mut self, t: &Task) -> Result<()> {
        install::vacant(t)
    }
    fn features(&mut self) -> Result<bool> {
        let mut restart = false;
        for name in &self.catalog.windows.items[0].features {
            match feature(name)?.as_str() {
                "Enabled" => continue,
                "Enable Pending" => {
                    restart = true;
                    continue;
                }
                "Disabled" => (),
                _ => {
                    return Err(error(
                        "features",
                        "windows.feature",
                        "功能状态异常，请先检查 Windows 组件存储",
                    ));
                }
            }
            let opt = format!("/FeatureName:{name}");
            progress::send(Event::Stage(if name == "VirtualMachinePlatform" {
                "DISM 启用虚拟机平台"
            } else {
                "DISM 启用 Linux 子系统"
            }));
            // Windows Update cannot apply a per-process route. Use only the local
            // component store when the requested route cannot be delegated.
            let mut args = vec!["/Online", "/Enable-Feature", &opt, "/All", "/NoRestart"];
            if crate::offline::available()
                || crate::preferences::load()?.controlled().unwrap_or(true)
            {
                args.push("/LimitAccess");
            }
            let r = run("dism.exe", &args, 0)?;
            match r.code {
                3010 => restart = true,
                0 => match feature(name)?.as_str() {
                    "Enabled" => (),
                    "Enable Pending" => restart = true,
                    _ => return Err(invalid()),
                },
                _ => {
                    return Err(error(
                        "features",
                        "windows.feature",
                        "启用 WSL 或虚拟机平台失败",
                    ));
                }
            }
        }
        Ok(restart)
    }
    fn runtime_matches(&mut self, v: [u32; 3]) -> Result<bool> {
        progress::send(Event::Stage("查询本机 WSL 版本"));
        let matched = v >= crate::runtime::MINIMUM && runtime()? == Runtime::Installed(v);
        if matched {
            progress::send(Event::Stage("复用本机 WSL 运行时"));
        }
        Ok(matched)
    }
    fn runtime(&mut self) -> Result<crate::runtime::Outcome> {
        self.prepare_runtime()
    }
    fn post_boot(
        &mut self,
        update: wslctl_storage::RuntimeUpdate,
    ) -> Result<crate::runtime::Outcome> {
        self.required_update(update)
    }
    fn online_distributions(&mut self) -> Result<Vec<String>> {
        progress::send(Event::Stage("检查 WSL 发行版来源"));
        install::default_manifest()?;
        progress::send(Event::Stage("从微软 WSL 查询可安装发行版"));
        let started = Instant::now();
        let result = query_online();
        let count = match &result {
            Ok(names) => Some(names.len()),
            Err(e) if e.reason == debian::EMPTY.reason => Some(0),
            _ => None,
        };
        crate::diagnostics::online_result(started.elapsed(), count);
        result
    }
    fn choose(&mut self, names: &[String], t: &Task) -> Result<DistributionChoice> {
        let choice = if self.wizard {
            progress::send(Event::Stage("等待选择 Debian 发行版"));
            wizard::choose_distribution(names, t)?
        } else {
            cli_choice(names, t.distribution.as_deref())?
        };
        if let DistributionChoice::Select(i) = choice {
            native::checkpoint()?;
            let name = names.get(i).ok_or(debian::CHOICE)?;
            crate::diagnostics::selected_distribution(name);
        }
        Ok(choice)
    }
    fn install_debian(&mut self, t: &Task) -> Result<String> {
        install::install(t)
    }
    fn verify(&mut self, t: &Task) -> Result<debian::DebianInfo> {
        install::verify(t)
    }
    fn account_available(&mut self, t: &Task, user: &str) -> Result<()> {
        check_account(t, user)
    }
}

fn valid(c: &Catalog, target: &Target) -> Result<()> {
    wslctl_engine::plan(c, Some(&target.distro), None).map_err(|_| conflict())?;
    path_check(Path::new(&target.location))
}
pub fn execute_with_distribution(
    c: &Catalog,
    mode: &str,
    target: Option<Target>,
    caller: Option<&str>,
    user: Option<&str>,
    software: Software,
    distribution: Option<&str>,
) -> Result<Value> {
    crate::diagnostics::trace(
        mode,
        || {
            execute_bound(
                c,
                mode,
                target,
                caller,
                user,
                software,
                Invocation::Cli(distribution),
            )
        },
        crate::diagnostics::outcome,
    )
    .map_err(|e| {
        if caller.is_some() {
            debian::encode_elevated(e)
        } else {
            e
        }
    })
}
enum Invocation<'a, 'b> {
    Cli(Option<&'a str>),
    Wizard(&'a mut wizard::WizardContext<'b>),
}
fn execute_bound(
    c: &Catalog,
    mode: &str,
    target: Option<Target>,
    caller: Option<&str>,
    user: Option<&str>,
    mut software: Software,
    invocation: Invocation<'_, '_>,
) -> Result<Value> {
    let (continuation, distribution) = match invocation {
        Invocation::Cli(name) => (None, name),
        Invocation::Wizard(context) => {
            let preferred = context.preferred;
            (Some(context), preferred)
        }
    };
    if distribution.is_some_and(|name| {
        !matches!(mode, "install" | "resume") || !wslctl_storage::valid_distribution(name)
    }) {
        return Err(debian::CHOICE);
    }
    if mode == "install" {
        gitea::defaults(&mut software, &Software::default())?;
    }
    if !software.selection.valid()
        || !software.sources.valid()
        || (mode != "configure" && !software.valid_choices())
        || software.pending
        || software.ohmyzsh.is_some()
        || (mode != "resume"
            && software.sources.docker.is_some()
            && !software.selection.has("docker"))
    {
        return Err(failure("software.selection"));
    }
    if mode == "install"
        && let Some(name) = user
    {
        wslctl_engine::validate_new_user(name)
            .map_err(|msg| error("guest", "account.reserved", msg))?;
    }
    if mode == "install" && software.selection.has("git") {
        guest::decode(&software)?;
    }
    if let Some(user) = user {
        wslctl_engine::plan(c, None, Some(user)).map_err(|_| conflict())?;
        guest::available()?;
    }
    let owner = native::sid()?;
    if caller.is_some_and(|s| s != owner || !native::admin()) {
        return Err(error(
            "host",
            "elevation.identity",
            "提权后必须使用原 Windows 账号",
        ));
    }
    let dir = native::local()?.join("state-v3");
    path_check(&dir)?;
    let mut host = Windows {
        catalog: c,
        store: None,
        wizard: continuation.is_some(),
    };
    if let Some(t) = &target {
        valid(c, t)?
    }
    if mode == "doctor" {
        let t = target.ok_or(STATE)?;
        progress::work(0, 3, None, "检查系统、虚拟化、磁盘及 Windows 功能");
        let mut report = host.report(&t)?;
        progress::work(1, 3, None, "检测 WSL 运行时版本");
        let (version, action) = match runtime() {
            Err(e) if e.reason == "library.restart" => ("unknown".to_owned(), "restart"),
            Err(e) if e.reason == "library.update-required" => {
                ("unknown".to_owned(), "update-required")
            }
            other => crate::runtime::describe(other?),
        };
        report["networkMode"] = json!(crate::nat::detect().ok());
        report["runtimeUpdateRequired"] = json!(action == "update-required");
        report["runtime"] = json!(version);
        report["runtimeAction"] = json!(action);
        progress::work(2, 3, None, "检查实例安装目录");
        report["targetEmpty"] = json!(empty(Path::new(&t.location)).is_ok());
        return Ok(report);
    }
    if matches!(mode, "check" | "configure" | "update" | "update-fnm") {
        wizard::platform::gate()?;
        let target = target.ok_or(STATE)?;
        // check can start the guest. Never race a backup or unregister.
        let _reader = if mode == "check" {
            let file = dir.join("task.lock");
            path_check(&file)?;
            Some(Store::read_lock(&file).map_err(storage)?)
        } else {
            None
        };
        let lock = if mode != "check" {
            path_check(&dir.join("task.lock"))?;
            let lock = Store::lock(&dir).map_err(storage)?;
            if wizard::checked_task(&dir, &owner)?.is_some() {
                return Err(failure("state.pending"));
            }
            Some(lock)
        } else {
            None
        };
        let record = dir.join(format!("instance-{}.json", target.distro));
        path_check(&record)?;
        let mut task = match Store::read(&record, &owner) {
            Ok(Some(t)) => t,
            Err(wslctl_storage::Error::Conflict)
                if Store::upgrade_candidate(&record, &owner).is_ok() =>
            {
                return Err(error(
                    "state",
                    "agent.upgrade-required",
                    "请在「软件管理」确认升级管理组件，或使用 upgrade-agent 命令。",
                ));
            }
            Err(e) => return Err(storage(e)),
            Ok(None) => return Err(invalid()),
        };
        if let Some(context) = continuation.as_ref()
            && (task.registration.as_deref() != context.registration || target != task.target)
        {
            return Err(invalid());
        }
        valid(c, &task.target)?;
        if task.phase != Phase::Complete || !target.distro.eq_ignore_ascii_case(&task.target.distro)
        {
            return Err(invalid());
        }
        if mode == "configure" {
            gitea::defaults(&mut software, &task.software)?;
            if !software.valid_choices() {
                return Err(failure("software.selection"));
            }
        }
        if mode == "configure"
            && software.selection.has("git")
            && (task.software.pending
                || !task.software.selection.has("git")
                || !software.protected.is_empty())
        {
            guest::decode(&software)?;
        }
        if lock.is_some() {
            manager::ensure_managed(&task)?;
        }
        crate::diagnostics::bind_task(task.started_ns());
        let os = host.verify(&task)?;
        task.version_id = Some(os.version_id);
        let previous = (mode == "configure").then(|| task.software.clone());
        if mode == "configure" {
            if let Some(u) = user {
                if task.base_user.as_deref().is_some_and(|name| name != u) {
                    return Err(error("guest", "guest.user", "请输入登记的 Linux 用户名"));
                }
                if task.base_user.is_none() {
                    wslctl_engine::validate_new_user(u)
                        .map_err(|msg| error("guest", "account.reserved", msg))?;
                    check_account(&task, u)?;
                }
                task.base_user = Some(u.to_owned());
            }
            task.software.apt_source = software.apt_source;
            guest::select_sources(&mut software, Some(&task.software))?;
            task.software.merge_choices(&software);
            task.software.protected = software.protected;
            task.software.fallback = software.fallback;
            task.software.noninteractive = software.noninteractive;
        }
        if mode == "update-fnm" && !task.software.effective().has("fnm") {
            return Err(failure("software.selection"));
        }
        if mode == "update" && (!task.software.effective().has("ohmyzsh") || task.software.pending)
        {
            return Err(error("guest", "base.git", "请先补装 Git 和 Oh My Zsh"));
        }
        if mode != "check" || user.is_some() {
            let name = task.base_user.clone().ok_or(STATE)?;
            if user.is_some_and(|u| u != name) {
                return Err(STATE);
            }
            wslctl_engine::plan(c, None, Some(&name)).map_err(|_| STATE)?;
            let result = guest::base(c, &mut task, &name, mode, lock.as_ref(), previous.as_ref())?;
            if let Some(store) = lock {
                store.replace_completed(&task).map_err(storage)?;
            }
            return Ok(result);
        }
        return Ok(
            json!({"distro":task.target.distro,"distribution":task.distribution,"debian":task.codename,"versionId":task.version_id,"wslVersion":2,"verified":true}),
        );
    }
    if !matches!(mode, "install" | "resume") {
        return Err(STATE);
    }
    if mode == "install" {
        wizard::platform::gate()?;
    }
    if !native::admin() {
        mark("state.read", None);
        let pending = wizard::checked_task(&dir, &owner)?;
        if mode == "install" && pending.is_some() {
            return Err(failure("state.pending"));
        }
        if mode == "resume" && pending.is_none() {
            return Err(error("state", "resume.missing", "没有可续装的任务"));
        }
        let mut args = match mode {
            "install" => {
                let t = target.as_ref().ok_or(STATE)?;
                let scope = user
                    .map(|u| {
                        let ids = software.selection.csv();
                        let data = software
                            .protected
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>();
                        format!(
                            "--components {} --user {u} --apt-source {} {} {}",
                            if ids.is_empty() { "none" } else { &ids },
                            software.apt_source.id(),
                            if data.is_empty() {
                                String::new()
                            } else {
                                format!("--sealed {data}")
                            },
                            if software.fallback {
                                "--allow-git-fallback"
                            } else {
                                ""
                            }
                        )
                    })
                    .unwrap_or_else(|| "--windows-only".into());
                format!(
                    "install {scope} --distro {} --install-location \"{}\"",
                    t.distro, t.location
                )
            }
            _ if software.fallback => "resume --allow-git-fallback".into(),
            _ => "resume".into(),
        };
        if let Some(name) = distribution {
            args.push_str(" --distribution ");
            args.push_str(name);
        }
        if !software.sources.valid() {
            return Err(crate::preferences::INVALID);
        }
        if let Some(store) = software.git_credential_store {
            args.push_str(if store {
                " --git-credential-store on"
            } else {
                " --git-credential-store off"
            });
        }
        if let Some(config) = &software.gitea {
            args.push_str(&format!(
                " --gitea-web-port {} --gitea-ssh-port {}",
                config.web_port, config.ssh_port
            ));
            if let Some(host) = &config.lan_host {
                args.push_str(&format!(" --gitea-access lan --gitea-host {host}"));
            }
        }
        for (flag, source) in [
            ("fnm", &software.sources.fnm),
            ("node", &software.sources.node),
            ("pnpm", &software.sources.pnpm),
            ("docker", &software.sources.docker),
        ] {
            if let Some(value) = source {
                args.push_str(&format!(" --{flag}-source {value}"))
            }
        }
        match crate::runtime::selected() {
            crate::runtime::Source::Native => (),
            crate::runtime::Source::Web => args.push_str(" --web-download"),
            crate::runtime::Source::Github => args.push_str(" --wsl-msi github"),
            crate::runtime::Source::Local(file) => {
                crate::runtime::Source::parse(&file)?;
                args.push_str(&format!(" --wsl-msi \"{file}\""));
            }
        }
        if software.noninteractive {
            args.push_str(" --json")
        }
        args.push_str(&format!(
            " --lang {} --yes --caller-sid {owner}",
            crate::i18n::cli().tag()
        ));
        let code = native::elevate(&args, software.noninteractive)?;
        if let Some(e) = debian::decode_elevated(code) {
            return Err(e);
        }
        return match code {
            0 => {
                let expected = target
                    .as_ref()
                    .or_else(|| pending.as_ref().map(|p| &p.target))
                    .ok_or(STATE)?;
                let (task, old) = wizard::settings(&expected.distro)?;
                if old.is_some()
                    || &task.target != expected
                    || pending
                        .as_ref()
                        .is_some_and(|p| p.started_ns() != task.started_ns())
                {
                    return Err(invalid());
                }
                Ok(gitea::report(
                    json!({"verified":true,"elevated":true,"distro":expected.distro}),
                    &task.software,
                ))
            }
            4 => Err(Failure {
                stage: "guest",
                code,
                reason: "base.partial",
                message: "部分软件待补装，请到软件管理查看详情",
            }),
            3 => Err(Failure {
                stage: "windows",
                code,
                reason: "windows.reboot",
                message: "请重启 Windows，再以原账号运行 resume --yes",
            }),
            130 => Err(Failure {
                stage: "host",
                code,
                reason: "windows.cancelled",
                message: "已取消管理员授权或安装",
            }),
            _ => Err(error(
                "windows",
                "windows.elevated",
                "管理员进程未完成部署，请使用同账号管理员终端核对任务及诊断信息",
            )),
        };
    }
    let _interrupt = if progress::active() {
        None
    } else {
        Some(native::InterruptGuard::install()?)
    };
    path_check(&dir.join("task.lock"))?;
    path_check(&dir.join("pending.json"))?;
    progress::send(Event::Stage("读取安装任务并核对账号"));
    mark("state.lock", None);
    let store = Store::lock(&dir).map_err(storage)?;
    mark("state.read", None);
    let pending = wizard::checked_task(&dir, &owner)?;
    if mode == "install" {
        wizard::platform::gate()?;
    }
    let mut task = match (mode, pending, target) {
        ("resume", Some(mut task), None) => {
            task.software.fallback |= software.fallback;
            if software.sources.fnm.as_deref() == Some("github")
                && task.software.sources.fnm != software.sources.fnm
            {
                task.software.offline.remove("fnm");
            }
            if software.sources.docker.is_some()
                && software.sources.docker != task.software.sources.docker
            {
                if !task.software.selection.has("docker")
                    || task.guest_step == Some(wslctl_storage::GuestStep::Check)
                {
                    return Err(failure("software.selection"));
                }
                task.software.rechecked.remove("docker");
            }
            task.software.sources.override_with(&software.sources);
            task.software.noninteractive = software.noninteractive;
            if task.software.selection.has("git") {
                guest::decode(&task.software)?;
            }
            task
        }
        ("install", None, Some(target)) => {
            let mut t = Task::new(target, owner);
            t.base_user = user.map(str::to_owned);
            if user.is_some() {
                guest::select_sources(&mut software, None)?;
            }
            t.software = software;
            t
        }
        ("install", Some(_), _) => {
            return Err(error(
                "state",
                "state.pending",
                "已有未完成任务，请核对后使用 resume --yes",
            ));
        }
        _ => return Err(error("state", "resume.missing", "没有可续装的任务")),
    };
    crate::diagnostics::bind_task(task.started_ns());
    if let Some(token) = continuation.as_ref().and_then(|c| c.token)
        && (mode != "resume" || wizard::fingerprint(&task)? != token)
    {
        return Err(failure("state.changed"));
    }
    if let Some(name) = distribution {
        if task.registration.is_some() {
            return Err(error(
                "state",
                "state.changed",
                "实例已经注册，续装不能更改发行版。请移除 --distribution 参数。",
            ));
        }
        task.distribution = Some(name.to_owned());
    }
    valid(c, &task.target)?;
    if let Some(user) = task.base_user.as_deref() {
        crate::diagnostics::apt_source(task.software.apt_source);
        wslctl_engine::plan(c, None, Some(user)).map_err(|_| STATE)?;
        guest::available()?;
    }
    let record = dir.join(format!("instance-{}.json", task.target.distro));
    path_check(&record)?;
    if record
        .try_exists()
        .map_err(|e| crate::recovery::io_error(e, "state.read"))?
    {
        return Err(conflict());
    }
    if mode == "install" {
        host.vacant(&task)?;
    }
    progress::send(Event::Stage("检查 Windows 版本、虚拟化与磁盘"));
    let report = host.report(&task.target)?;
    if report["prerequisitesMet"] != true && task.registration.is_none() {
        return Err(error(
            "host",
            "windows.prerequisite",
            "请检查 Windows 版本、x64、虚拟化及目标磁盘空间（至少 4 GiB）",
        ));
    }
    mark("state.probe", None);
    store.probe().map_err(storage)?;
    mark("probe.ok", None);
    native::checkpoint()?;
    // deploy rechecks vacancy and saves Features immediately before changing Windows.
    host.store = Some(store);
    // Keep the task lock across both registry operations and the state transition.
    let previous = (mode == "resume" && crate::ticket::after_reboot(&task, native::boot()))
        .then(|| wizard::fingerprint(&task))
        .transpose()?;
    let deployed = deploy(&mut host, &mut task);
    if let Some(token) = previous
        && (deployed.is_ok()
            || deployed.as_ref().is_err_and(|e| e.code == 3)
            || wizard::checked_task(&dir, &native::sid()?)?
                .is_some_and(|v| v.runtime_update.is_none()))
    {
        wizard::clear_if_ours(&token);
    }
    if let Err(e) = deployed {
        if e.code == 3
            && let Some(c) = continuation
            && c.auto
        {
            c.registered = wizard::schedule(&task).is_ok();
        }
        return Err(e);
    }
    let base = task
        .base_user
        .clone()
        .map(|u| guest::base(c, &mut task, &u, mode, host.store.as_ref(), None))
        .transpose()?;
    progress::send(Event::Stage("保存安装结果"));
    native::checkpoint()?;
    host.store
        .as_ref()
        .ok_or(STATE)?
        .complete(&task)
        .map_err(storage)?;
    if let Some(result) = base {
        return Ok(result);
    }
    Ok(
        json!({"distro":task.target.distro,"distribution":task.distribution,"debian":task.codename,"versionId":task.version_id,"runtime":task.runtime,"wslVersion":2,"verified":true}),
    )
}

pub(crate) fn windows_build() -> Option<u32> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
        .and_then(|b| b.parse::<u32>().ok())
}

pub(crate) fn diagnostic_host() -> Value {
    let build = windows_build();
    let (x64, virt) = native::platform();
    let wsl = if let Ok(Runtime::Installed([a, b, c])) = runtime() {
        Some(format!("{a}.{b}.{c}"))
    } else {
        None
    };
    json!({"build":build,"x64":x64,"virtualization":virt,"administrator":native::admin(),"runtime":wsl})
}

/// The caller has just checked this running registration. Use the default
/// guest user, a clean environment and no persistent proxy configuration.
pub(crate) fn guest_sample(
    guid: &str,
    proxy: Option<&str>,
    url: &str,
    archive: bool,
    token: Option<&str>,
    stopped: impl Fn() -> bool,
) -> Option<Vec<u8>> {
    use std::io::Write;
    if !debian::registration_id(guid)
        || stopped()
        || token.is_some()
            && ![
                "registry-1.docker.io",
                "docker.m.daocloud.io",
                "docker.1ms.run",
            ]
            .iter()
            .any(|host| url.starts_with(&format!("https://{host}/v2/gitea/gitea/")))
    {
        return None;
    }
    let mut cmd = Command::new(native::system().ok()?.join("wsl.exe"));
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .args(["--distribution-id", guid]);
    cmd.args([
        "--cd",
        "/",
        "--exec",
        "/usr/bin/env",
        "-i",
        "PATH=/usr/bin:/bin",
        "/usr/bin/curl",
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "6",
        "--max-time",
        "10",
        "--connect-timeout",
        "5",
    ]);
    if let Some(p) = proxy {
        cmd.args(["--proxy", p]);
    }
    let limit = if archive {
        https::sample_limit(url) as u64
    } else {
        8 << 20
    };
    if archive {
        cmd.args(["--range", &format!("0-{}", limit - 1)]);
    }
    if url.contains("/v2/gitea/gitea/manifests/") {
        cmd.args(["--header", "Accept: application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json"]);
    }
    if token.is_some() {
        cmd.args(["--header", "@-"]).stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut p = cmd
        .args(["--", url])
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(bearer) = token {
        let mut input = p.stdin.take()?;
        let header = format!("Authorization: Bearer {bearer}\n");
        thread::spawn(move || {
            let _ = input.write_all(header.as_bytes());
        });
    }
    let out = p.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        out.take(if archive { limit } else { limit + 1 })
            .read_to_end(&mut data)
            .ok()?;
        Some(data)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = p.try_wait().ok()? {
            break s;
        }
        if stopped() || start.elapsed() > Duration::from_secs(13) {
            let _ = p.kill();
            let _ = p.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(25))
    };
    while !reader.is_finished() {
        if stopped() || start.elapsed() > Duration::from_secs(14) {
            return None;
        }
        thread::sleep(Duration::from_millis(10))
    }
    let data = reader.join().ok()??;
    ((status.success() && data.len() as u64 <= limit) || (archive && data.len() as u64 == limit))
        .then_some(data)
}

/// A route read from a guest is not authoritative. Require the gateway to be
/// local to Windows as well before converting a loopback-only endpoint.
pub(crate) fn guest_gateway(guid: &str) -> Result<std::net::Ipv4Addr> {
    use crate::preferences::{NEED_GUEST, gateway};
    if !debian::registration_id(guid) {
        return Err(NEED_GUEST);
    }
    let out = run(
        "wsl.exe",
        &[
            "--distribution-id",
            guid,
            "--user",
            "root",
            "--exec",
            "/bin/cat",
            "/proc/net/route",
        ],
        6,
    )?;
    if out.code != 0 {
        return Err(NEED_GUEST);
    }
    let ip = gateway(&out.text)?;
    std::net::UdpSocket::bind((ip, 0)).map_err(|_| NEED_GUEST)?;
    Ok(ip)
}

pub(crate) fn network_mode(id: &str) -> Result<String> {
    if !debian::registration_id(id) {
        return Err(invalid());
    }
    let out = run(
        "wsl.exe",
        &[
            "--distribution-id",
            id,
            "--user",
            "root",
            "--cd",
            "/",
            "--exec",
            "/usr/bin/wslinfo",
            "--networking-mode",
        ],
        8,
    )?;
    crate::nat::runtime_mode(out.code, &out.text).ok_or(crate::nat::BLOCKED)
}

pub(crate) fn guest_kernel_stat(id: &str) -> Result<String> {
    if !debian::registration_id(id) {
        return Err(invalid());
    }
    let out = run(
        "wsl.exe",
        &[
            "--distribution-id",
            id,
            "--user",
            "root",
            "--cd",
            "/",
            "--exec",
            "/bin/cat",
            "/proc/stat",
        ],
        8,
    )?;
    if out.code == 0 {
        Ok(out.text)
    } else {
        Err(crate::nat::BLOCKED)
    }
}
