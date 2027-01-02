//! Transfer via stdin, never execute an unverified file from a Windows mount.
use super::*;
use wslctl_protocol::{AGENT, Action, AptIssue, ComponentIssue, Receipt, Request, VERSION};
use wslctl_storage::GuestStep;
mod bundle;
mod choices;
thread_local! {
    static SWITCH_CONFIRMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(super) fn confirm_switch() {
    SWITCH_CONFIRMED.set(true)
}
use sha2::{Digest, Sha256};
use std::io::Write;
#[cfg(bundled_agent)]
pub(super) static ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent"));
#[cfg(not(bundled_agent))]
pub(super) static ELF: &[u8] = &[];

pub(super) fn available() -> Result<()> {
    if !cfg!(bundled_agent) {
        return Err(error(
            "guest",
            "guest.missing",
            "此构建未内嵌 Linux 程序，无法执行 base",
        ));
    }
    Ok(())
}
fn failure() -> Failure {
    error(
        "guest",
        "guest.identity",
        "Linux 程序、版本或回执不匹配，已停止",
    )
}
struct Guest<'a>(&'a Task);
impl Guest<'_> {
    fn identity(&self) -> Result<()> {
        if self.0.registration.as_deref() != Some(identity(&self.0.target)?.as_str()) {
            return Err(invalid());
        }
        Ok(())
    }
    fn args<'a>(&'a self, cmd: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec![
            "--distribution",
            self.0.target.distro.as_str(),
            "--user",
            "root",
            "--cd",
            "/",
            "--exec",
        ];
        args.extend_from_slice(cmd);
        args
    }
    fn cmd(&self, cmd: &[&str]) -> Result<String> {
        let out = run("wsl.exe", &self.args(cmd), 60)?;
        if out.code != 0 {
            return Err(failure());
        }
        Ok(out.text.trim().into())
    }
    fn matches(&self, path: &str) -> Result<()> {
        self.cmd(&["/usr/bin/test", "!", "-L", path])?;
        if self.cmd(&["/usr/bin/stat", "-c", "%u:%a", path])? != "0:700" {
            return Err(failure());
        }
        let hash = format!("{:x}", Sha256::digest(ELF));
        if self
            .cmd(&["/usr/bin/sha256sum", path])?
            .split_whitespace()
            .next()
            != Some(&hash)
        {
            return Err(failure());
        }
        Ok(())
    }
    fn temporary(&self) -> Result<String> {
        // stat (without -L) also rejects /opt being a symlink. No other
        // user may replace the staging directory or its parent.
        self.identity()?;
        let stat = self.cmd(&["/usr/bin/stat", "-c", "%u:%f", "/opt"])?;
        if stat
            .strip_prefix("0:")
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .is_none_or(|mode| mode & 0o170022 != 0o040000)
        {
            return Err(failure());
        }
        let dir = self.cmd(&["/usr/bin/mktemp", "-d", "/opt/.wslctl.XXXXXXXXXX"])?;
        let token = dir.strip_prefix("/opt/.wslctl.").ok_or_else(failure)?;
        if wslctl_protocol::bundle::directory(token).as_deref() != Some(dir.as_str()) {
            return Err(failure());
        }
        Ok(dir)
    }
    fn transfer(&self) -> Result<()> {
        self.identity()?;
        let exists = run("wsl.exe", &self.args(&["/usr/bin/test", "-e", AGENT]), 30)?;
        if exists.code == 0 {
            return self.matches(AGENT);
        }
        if exists.code != 1 {
            return Err(failure());
        }
        let dir = self.temporary()?;
        let path = format!("{dir}/agent");
        let result = (|| {
            let mut p = Command::new(native::system()?.join("wsl.exe"))
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                .args(self.args(&[
                    "/usr/bin/dd",
                    &format!("of={path}"),
                    "conv=excl",
                    "status=none",
                ]))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| failure())?;
            let sent = p.stdin.take().ok_or_else(failure)?.write_all(ELF);
            if !p.wait().map_err(|_| failure())?.success() || sent.is_err() {
                return Err(failure());
            }
            self.cmd(&["/usr/bin/chmod", "700", &path])?;
            self.matches(&path)?;
            self.cmd(&["/usr/bin/ln", "-T", &path, AGENT])?;
            self.matches(AGENT)
        })();
        let _ = self.cmd(&["/usr/bin/unlink", &path]);
        let _ = self.cmd(&["/usr/bin/rmdir", &dir]);
        result
    }
    fn invoke(
        &self,
        c: &Catalog,
        action: Action,
        user: &str,
        req: &mut Request,
    ) -> Result<Receipt> {
        loop {
            if action != Action::Check {
                self.identity()?;
                req.proxy = crate::preferences::guest_endpoint(
                    self.0.registration.as_deref().ok_or_else(invalid)?,
                )?;
            }
            let result = if action == Action::Finish {
                self.with_payload(req, user, |req| self.invoke_once(c, action, user, req))
            } else {
                self.invoke_once(c, action, user, req)
            };
            req.refresh = false;
            match result {
                Err(e)
                    if action != Action::Check
                        && !req.update
                        && matches!(
                            e.reason,
                            "base.apt.network" | "base.apt.mirror" | "base.apt.timeout"
                        )
                        && !native::stopped()
                        && retry_apt(e.message, &self.0.software) =>
                {
                    req.refresh = true;
                    progress::send(Event::Stage("重新核对 APT 镜像源"));
                }
                other => return other,
            }
        }
    }
    fn invoke_once(
        &self,
        c: &Catalog,
        action: Action,
        user: &str,
        req: &Request,
    ) -> Result<Receipt> {
        self.identity()?;
        self.matches(AGENT)?;
        let items = req.install_items(c);
        progress::send(Event::Plan(
            c.base
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| items.iter().any(|v| v.id == i.id))
                .map(|(n, _)| n as i32)
                .collect(),
        ));
        if matches!(action, Action::Prepare | Action::Finish) && !req.update {
            let mut packages = Vec::new();
            for item in &items {
                for package in &item.packages {
                    if !(packages.contains(package)
                        || item.id == "fnm"
                            && package == "curl"
                            && req.package_owner(&item.id, package).is_none())
                    {
                        packages.push(package.clone());
                    }
                }
            }
            progress::send(Event::AptPlan(packages));
        }
        progress::send(Event::Stage("等待 Debian 部署程序响应"));
        SWITCH_CONFIRMED.set(false);
        let out = run_input(
            "wsl.exe",
            &self.args(&[AGENT, action.name(), user, &self.0.target.distro, VERSION]),
            if action == Action::Check { 180 } else { 0 },
            &zeroize::Zeroizing::new(serde_json::to_vec(req).map_err(|_| failure())?),
        )?;
        let r: Receipt = serde_json::from_str(out.text.trim()).map_err(|_| failure())?;
        if !r.bound(req, action, user) {
            return Err(failure());
        }
        if r.failed.is_some() && (out.code != 1 || !r.matches_failure(&items, action, user)) {
            return Err(failure());
        }
        if r.failed.is_some() && action == Action::Check {
            for id in &r.passed {
                if let Some(index) = progress::COMPONENTS.iter().position(|v| v == id) {
                    mark("passed", Some((index + 1) as u64));
                }
            }
        }
        if action != Action::Check
            && !matches!(
                r.apt,
                None | Some(
                    AptIssue::AccountUid
                        | AptIssue::AccountTaken
                        | AptIssue::AccountGroup
                        | AptIssue::AccountHome
                        | AptIssue::AccountProbe
                )
            )
        {
            wizard::inspect_apt_failure(self.0);
        }
        if let Some(issue) = &r.component {
            if let Some(info) = &r.apt_result {
                progress::send(Event::AptFailure(info.clone()));
            }
            crate::diagnostics::software_issue(issue);
            if issue.reason == "mirror-conflict" {
                return Err(error(
                    "guest",
                    "base.docker.mirror-conflict",
                    crate::diagnostics::DOCKER_MIRROR_CONFLICT,
                ));
            }
            if issue.reason == "docker-socks4" {
                return Err(error(
                    "network",
                    "network.docker-socks4",
                    "Docker 拉取镜像不支持 SOCKS V4。请切换 WSL 代理或预先导入已核验的镜像。",
                ));
            }
            if issue.reason == "daemon-route" {
                return Err(error(
                    "network",
                    "network.docker-proxy",
                    "Docker 守护进程的代理与当前 WSL 连接设置不一致，已停止拉取镜像。请核对 Docker 代理和绕过列表。",
                ));
            }
            if issue.reason == "integrity" {
                let code = match issue.id.as_str() {
                    "fnm" => "base.fnm.integrity",
                    "node" => "base.node.integrity",
                    "pnpm" => "base.pnpm.integrity",
                    _ => return Err(failure()),
                };
                return Err(error(
                    "guest",
                    code,
                    "下载资源来源或完整性校验失败，已停止。请检查报告并核实官方发布资源。",
                ));
            }
            if issue.reason == "paused" {
                return Err(Failure {
                    stage: "guest",
                    reason: "windows.cancelled",
                    message: "已暂停当前软件下载，安装进度已保留。",
                    code: 130,
                });
            }
            return Ok(r);
        }
        if let Some(issue) = r.apt {
            if out.code != 1 {
                return Err(failure());
            }
            if let Some(info) = &r.apt_result {
                progress::send(Event::AptFailure(info.clone()));
            }
            let (code, message) = match issue {
                AptIssue::Lock => (
                    "base.apt.lock",
                    "其他进程占用包管理器锁。等待其完成，在修复与续装中复检，勿删除锁文件。",
                ),
                AptIssue::Disk => (
                    "base.apt.disk",
                    "可用空间或 inode 不足。请检查实例内和 Windows 安装盘，释放空间后复检。",
                ),
                AptIssue::Interrupted => (
                    "base.apt.interrupted",
                    "dpkg 存在未配置的软件包。请到修复与续装检查并确认修复。",
                ),
                AptIssue::Dependency => (
                    "base.apt.dependency",
                    "软件包依赖损坏。请到修复与续装检查可用的修复方案。",
                ),
                AptIssue::RemovalRequired => (
                    "base.apt.removal-required",
                    "操作需要移除已安装的软件，已停止。请在修复与续装检查依赖，工具不会自动移除软件包。",
                ),
                AptIssue::Configure => (
                    "base.apt.configure",
                    "dpkg 配置失败。请到「修复与续装」检查目标实例，确认修复并复检后再继续。",
                ),
                AptIssue::Timeout => (
                    "base.apt.timeout",
                    "APT 下载或探测超时，请核对 WSL 内的网络及镜像状态。",
                ),
                AptIssue::Unknown => (
                    "base.apt.unknown",
                    "无法可靠判断 APT 失败原因。请在修复与续装检查目标实例，保留报告。",
                ),
                AptIssue::AccountUid => (
                    "account.uid",
                    "默认 UID 已被占用。改名可能无效，请检查账号或保留发行版。",
                ),
                AptIssue::Network => (
                    "base.apt.network",
                    "WSL 无法连接 APT 镜像。请检查网络、DNS 和代理，其他软件也可能无法下载。",
                ),
                AptIssue::Mirror => (
                    "base.apt.mirror",
                    "APT 索引或软件包不可用。请检查镜像地址、Debian 代号和镜像同步状态。",
                ),
                AptIssue::Suite => (
                    "base.apt.suite",
                    "APT 软件源与当前 Debian 代号不匹配，请核对发行版和源配置。",
                ),
                AptIssue::Integrity => (
                    "base.apt.integrity",
                    "APT 签名、证书或文件校验失败。请核对系统时间和可信软件源，保留校验设置。",
                ),
                AptIssue::Local => (
                    "base.apt.local",
                    "APT 操作失败，请检查包管理器锁、磁盘空间、dpkg 状态和依赖。",
                ),
                AptIssue::AccountTaken => {
                    ("account.taken", "Debian 中已有同名用户，请更换日常用户名。")
                }
                AptIssue::AccountGroup => (
                    "account.group",
                    "Debian 中已有同名用户组，请更换日常用户名。",
                ),
                AptIssue::AccountHome => (
                    "account.home",
                    "同名主目录已经存在，为保护数据请更换用户名。",
                ),
                AptIssue::AccountProbe => (
                    "account.probe",
                    "无法确认账号归属，请核对用户、组和主目录后重试。",
                ),
                AptIssue::PackageMissing => (
                    "base.apt.missing",
                    "当前软件源没有所需软件包的候选版本，请检查仓库同步状态或切换软件源。",
                ),
                AptIssue::Proxy => return Err(crate::preferences::APT_PROXY),
                AptIssue::SourceConflict => (
                    "base.apt.conflict",
                    "现有软件源含冲突或无法安全修改，请检查 sources.list 和 sources.list.d，保留原配置。",
                ),
                AptIssue::SourceRollback => (
                    "base.apt.rollback",
                    "恢复软件源失败。请先核对 /var/lib/wslctl/apt-backups 内的备份和现有源，勿直接重试。",
                ),
                AptIssue::GitMissing => return Err(failure()),
            };
            return Err(error("guest", code, message));
        }
        if let Some(id) = r.failed.as_deref() {
            let code = match id {
                "apt" => "base.apt",
                "user" => "base.user",
                "wsl" => "base.wsl",
                "git" => "base.git",
                "zsh" => "base.zsh",
                "ssh" => "base.ssh",
                "docker" => "base.docker",
                "fnm" => "base.fnm",
                "upgrade" => "base.upgrade",
                _ => return Err(failure()),
            };
            let message = match id {
                "docker" if req.gitea.is_some() => {
                    "Docker 或 Gitea 核验失败。请检查端口和容器，确认 Docker 服务的 HTTPS 代理与 WSL 代理一致且未绕行，或预先导入已核验的镜像。"
                }
                "docker" => "Docker 核验失败，请检查服务、镜像源和现有 daemon.json 配置。",
                _ => "基础组件未通过，请核对失败组件、网络和实例状态",
            };
            return Err(error("guest", code, message));
        }
        if out.code != 0 || !r.matches_items(&items, action, user) {
            return Err(failure());
        }
        Ok(r)
    }
    fn ensure_default(&self, user: &str, restart: bool) -> Result<()> {
        self.identity()?;
        if restart || !self.default_user(user)? {
            progress::send(Event::Stage("重启目标 Debian 实例"));
            self.identity()?;
            if run("wsl.exe", &["--terminate", &self.0.target.distro], 90)?.code != 0 {
                return Err(error("guest", "base.restart", "目标实例重启失败"));
            }
            self.identity()?;
        }
        if !self.default_user(user)? {
            return Err(error("guest", "base.user", "WSL 默认账号未生效"));
        }
        Ok(())
    }
    fn default_user(&self, user: &str) -> Result<bool> {
        let out = run(
            "wsl.exe",
            &[
                "--distribution",
                &self.0.target.distro,
                "--cd",
                "/",
                "--exec",
                "/usr/bin/id",
                "-un",
            ],
            60,
        )?;
        Ok(out.code == 0 && out.text.trim() == user)
    }
}
pub(super) fn install_for_check(task: &Task, user: &str) -> Result<()> {
    available()?;
    let guest = Guest(task);
    guest.identity()?;
    if !guest.default_user(user)? {
        return Err(invalid());
    }
    let account = "/var/lib/wslctl/account";
    guest.cmd(&["/usr/bin/test", "!", "-L", account])?;
    guest.cmd(&["/usr/bin/test", "-f", account])?;
    let uid = guest.cmd(&["/usr/bin/id", "-u", user])?;
    if !uid.parse::<u32>().is_ok_and(|n| (1000..65534).contains(&n))
        || guest.cmd(&["/usr/bin/stat", "-c", "%u:%a", account])? != "0:644"
        || guest.cmd(&["/usr/bin/cat", account])? != format!("{user}:{uid}")
    {
        return Err(invalid());
    }
    progress::send(Event::Stage("部署 Linux 原生程序"));
    guest.transfer()
}
pub(super) fn decode(s: &Software) -> Result<wslctl_engine::GitIdentity> {
    mark("git.decode", None);
    let bad = |_| crate::recovery::failure("git.identity");
    let id: wslctl_engine::GitIdentity =
        serde_json::from_slice(&native::dpapi(&s.protected, false).map_err(bad)?)
            .map_err(|_| crate::recovery::failure("git.identity"))?;
    if !id.valid() {
        return Err(crate::recovery::failure("git.identity"));
    }
    mark("git.ok", None);
    Ok(id)
}
fn retry_apt(message: &str, sw: &Software) -> bool {
    use std::io::IsTerminal;
    // The GUI offers retry and source revision together on its result page.
    // Keep the failing repository/package visible as the final stage.
    if sw.noninteractive || progress::active() {
        return false;
    }
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return false;
    }
    eprint!(
        "{}",
        crate::i18n::cli().render(&format!(
            "{message}  修复后输入 r 刷新索引并重试，其他键暂停  "
        ))
    );
    let mut line = String::new();
    io::stdin().read_line(&mut line).is_ok() && line.trim().eq_ignore_ascii_case("r")
}
fn save_step(
    store: Option<&Store>,
    task: &Task,
    sw: &Software,
    step: GuestStep,
    previous: Option<&Software>,
) -> Result<()> {
    if let Some(store) = store {
        let mut saved = task.clone();
        if let Some(prior) = previous {
            // A managed instance keeps its original receipt. During a repair,
            // additions only become installed after the final verification.
            if matches!(step, GuestStep::Configure | GuestStep::Check) {
                saved.software = sw.pending_additions(prior);
                store.replace_completed(&saved).map_err(storage)?;
            }
        } else {
            saved.phase = Phase::Verify;
            saved.guest_step = Some(step);
            saved.software = sw.clone();
            store.save(&saved).map_err(storage)?;
        }
        native::checkpoint()?;
    }
    Ok(())
}

/// Capture choices before a reboot or elevation can hand the task to another
/// edition. Only newly requested tools take their defaults from this program.
pub(super) fn select_sources(sw: &mut Software, installed: Option<&Software>) -> Result<()> {
    let current = crate::preferences::resolve(&sw.sources)?;
    let previous = installed.map(Software::effective);
    for (id, value, default, target) in [
        ("fnm", current.fnm, "github", &mut sw.sources.fnm),
        (
            "ohmyzsh",
            current.ohmyzsh,
            "github",
            &mut sw.sources.ohmyzsh,
        ),
        ("node", current.node, "official", &mut sw.sources.node),
        ("pnpm", current.pnpm, "official", &mut sw.sources.pnpm),
    ] {
        *target = if sw.selection.has(id) && !previous.as_ref().is_some_and(|p| p.has(id)) {
            Some(value.unwrap_or_else(|| default.into()))
        } else {
            None
        };
        if !crate::offline::available() && target.as_deref() == Some("builtin") {
            return Err(bundle::unavailable());
        }
    }
    Ok(())
}

fn request(task: &Task, sw: &Software, mode: &str, refresh: bool) -> Result<Request> {
    let selection = sw.effective();
    let mut req = Request {
        git_credential_store: sw.git_credential_store.filter(|_| selection.has("git")),
        gitea: sw.gitea.clone().filter(|_| selection.has("gitea")),
        gitea_password: None,
        apt_source: sw.apt_source,
        codename: task.codename.clone(),
        refresh,
        selection,
        pending: sw.pending,
        identity: if sw.protected.is_empty() || sw.pending {
            None
        } else {
            Some(decode(sw)?)
        },
        update: matches!(mode, "update" | "update-fnm"),
        update_fnm: mode == "update-fnm",
        bundle: None,
        sources: sw.sources.clone(),
        proxy: None,
        offline: sw.offline.clone(),
        cached_packages: sw.cached_packages.clone(),
        baseline: sw.baseline.clone(),
        rechecked: sw.rechecked.clone(),
    };
    if mode != "check" {
        // The previous receipt records how OMZ was installed. Only the current
        // preference controls an explicit update.
        if mode == "update" {
            req.sources.ohmyzsh = crate::preferences::load()?.sources.ohmyzsh;
            req.offline.remove("ohmyzsh");
        }
        crate::diagnostics::software_route(&req.sources);
    }
    req.sources.docker = sw
        .sources
        .docker
        .clone()
        .filter(|_| req.selection.has("docker"));
    for set in [
        &mut req.offline,
        &mut req.baseline,
        &mut req.cached_packages,
    ] {
        set.retain(|id| req.selection.has(id));
    }
    if req.sources.fnm.as_deref() == Some("builtin") && req.selection.has("fnm") {
        req.offline.insert("fnm".into());
    }
    Ok(req)
}

pub(super) fn base(
    c: &Catalog,
    task: &mut Task,
    user: &str,
    mode: &str,
    store: Option<&Store>,
    previous: Option<&Software>,
) -> Result<Value> {
    available()?;
    if mode != "check" {
        Guest(task).identity()?;
    }
    crate::diagnostics::apt_source(task.software.apt_source);
    if mode == "resume"
        && matches!(
            task.guest_step,
            Some(GuestStep::Prepare | GuestStep::Base | GuestStep::Configure)
        )
    {
        // Finish otherwise treats a half-configured prerequisite as missing
        // and immediately retries apt install on the interrupted transaction.
        wizard::check_resume(task).inspect_err(|_| wizard::inspect_apt_failure(task))?;
    }
    let mut sw = task.software.clone();
    if let Some(prior) = previous {
        sw.rechecked.extend(sw.unchanged_groups(prior));
    }
    let mut req = request(
        task,
        &sw,
        mode,
        mode == "resume"
            && task.guest_step == Some(GuestStep::Configure)
            && sw.offline.is_empty()
            && sw.cached_packages.is_empty()
            && sw.sources.fnm.as_deref() != Some("builtin"),
    )?;
    let guest = Guest(task);
    let save = |sw: &Software, step| save_step(store, task, sw, step, previous);
    if !matches!(mode, "check" | "update" | "update-fnm") {
        progress::send(Event::Stage("部署 Linux 原生程序"));
        guest.transfer()?;
        if matches!(task.guest_step, None | Some(GuestStep::Prepare)) {
            save(&sw, GuestStep::Prepare)?;
            progress::send(Event::Stage("初始化 Debian 日常账号"));
            guest.invoke(c, Action::Initialize, user, &mut req)?;
        }
        if matches!(
            task.guest_step,
            None | Some(GuestStep::Prepare | GuestStep::Base)
        ) {
            save(&sw, GuestStep::Base)?;
            if task.guest_step == Some(GuestStep::Base) {
                wizard::verify_bound(task)?;
            }
            guest.ensure_default(user, false)?;
            let r = guest.invoke(c, Action::Prepare, user, &mut req)?;
            guest.ensure_default(user, r.restart)?;
            save(&sw, GuestStep::Configure)?;
        }
        if task.guest_step != Some(GuestStep::Check) {
            let mut auto_defer = std::collections::BTreeSet::new();
            loop {
                if req.gitea.is_some()
                    && !req.rechecked.contains("docker")
                    && !previous.is_some_and(|s| s.effective().has("gitea"))
                {
                    req.gitea_password = Some(gitea::prepare(task)?);
                }
                let outcome = guest.invoke(c, Action::Finish, user, &mut req);
                zeroize::Zeroize::zeroize(&mut req.gitea_password);
                let receipt = outcome?;
                if receipt.failed.is_none() {
                    break;
                }
                let issue = receipt.component.as_ref().ok_or_else(failure)?;
                // No user decision can be applied to an unbound or stale task.
                guest.identity()?;
                sw.rechecked.extend(receipt.passed);
                if issue.apt_issue().is_some() {
                    sw.apt_attempts.insert(
                        issue.id.clone(),
                        wslctl_engine::AptAttempt {
                            targets: issue.packages.clone(),
                            failed_package: receipt.apt_result.and_then(|info| info.failed_package),
                            reason: issue.reason.clone(),
                        },
                    );
                }
                save(&sw, GuestStep::Configure)?;
                let refresh = choices::apply(&mut sw, previous, issue, c, &mut auto_defer)?;
                if sw.effective() != req.selection {
                    // fnm may be skipped after the Zsh template was installed.
                    sw.rechecked.remove("zsh");
                }
                save(&sw, GuestStep::Configure)?;
                req = request(task, &sw, mode, refresh)?;
            }
            sw.rechecked.clear();
            sw.sources.override_with(&req.sources);
            sw.offline.clone_from(&req.offline);
            save(&sw, GuestStep::Check)?;
        }
    } else if req.update {
        guest.invoke(c, Action::Finish, user, &mut req)?;
        if !req.update_fnm {
            sw.sources.ohmyzsh.clone_from(&req.sources.ohmyzsh);
        }
        req.update = false;
        req.update_fnm = false;
    }
    if !guest.default_user(user)? {
        return Err(invalid());
    }
    let result = guest.invoke(c, Action::Check, user, &mut req)?;
    if mode == "check" && result.ohmyzsh != task.software.ohmyzsh {
        return Err(failure());
    }
    if (sw.gitea_fingerprint.is_some() || mode == "check")
        && sw.gitea_fingerprint != result.gitea_fingerprint
    {
        return Err(failure());
    }
    sw.gitea_fingerprint.clone_from(&result.gitea_fingerprint);
    task.guest_step = None;
    sw.protected.clear();
    sw.fallback = false;
    sw.ohmyzsh = result.ohmyzsh.clone();
    if mode != "check"
        && let Some(omz) = &sw.ohmyzsh
    {
        if omz.starts_with("builtin:") {
            sw.offline.insert("ohmyzsh".into());
        } else {
            sw.offline.remove("ohmyzsh");
        }
    }
    // Recovered downloads belong to the current report only. Keep unresolved
    // evidence with the saved selection so a future repair can show it.
    let component_results = choices::results(&sw);
    let package_results = progress::package_results(&component_results);
    let unresolved = sw.missing();
    sw.apt_attempts.retain(|id, _| unresolved.contains(id));
    task.software = sw;
    let sw = &task.software;
    let missing = sw.missing();
    let blocked: Vec<_> = missing
        .difference(&sw.deferred)
        .filter(|id| id.as_str() != "git")
        .collect();
    Ok(gitea::report(
        json!({
            "verified":missing.is_empty(),"gitPending":sw.pending,"components":sw.selection,
            "deferredComponents":missing,"blockedComponents":blocked,"componentResults":component_results,
            "packageResults":package_results,
            "ohmyzsh":result.ohmyzsh,"distro":task.target.distro,"distribution":task.distribution,
            "debian":task.codename,"versionId":task.version_id,"aptSource":task.software.apt_source,
            "wslVersion":2,"profile":"base","user":user,"passed":result.passed
        }),
        sw,
    ))
}
