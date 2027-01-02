//! Never copy raw output, user input, file names, or opaque state into the export.
use crate::{Failure, Result, management::Instance, progress::Event};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

mod install;
mod journal;
use journal::{Journal, Row, SEGMENT_MAX};
pub(crate) static WINDOW_ICONS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static INCOMPLETE: AtomicBool = AtomicBool::new(false);
const FAILED: Failure = Failure {
    stage: "diagnostics",
    reason: "diagnostics.export",
    message: "诊断包写入失败，请检查本地应用数据目录权限和可用空间",
    code: 1,
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const OPS: &[&str] = &[
    "stop",
    "restart-instances",
    "set-default",
    "repair-guest",
    "inspect-guest",
    "prepare-wsl",
    "install-native",
    "link",
    "autostart",
    "upgrade-agent",
    "elevation",
    "identity",
    "recovery",
    "install",
    "configure",
    "update",
    "resume",
    "check",
    "backup",
    "restore",
    "verify-backup",
    "uninstall",
];
const STEPS: &[&str] = &[
    "component.defer",
    "component.offline",
    "component.retry",
    "component.issue",
    "component.version",
    "network.route",
    "初始化 Debian 日常账号",
    "检查目标实例包管理器",
    "修复目标实例包管理器",
    "确认目标实例已停止",
    "重启运行中的实例",
    "原地关联 WSL 2 虚拟磁盘",
    "通过 WSL 安装所选发行版",
    "设置实例登录启动",
    "task.bound",
    "distro.version",
    "apt.source",
    "attempt.failed",
    "detail",
    "done",
    "verified",
    "WSL 已是稳定版，跳过更新",
    "检查 WSL 原生安装能力",
    "准备通过 WSL 安装 Debian",
    "从微软 WSL 查询可安装发行版",
    "等待选择 Debian 发行版",
    "核对 Debian 安装目标",
    "核验 Debian 注册信息",
    "wsl.online",
    "distribution.selected",
    "检查 WSL 发行版来源",
    "使用 WSL 下载并安装 Debian",
    "保存 Debian 注册信息",
    "读取 Debian 系统信息",
    "检查 Debian 日常账号",
    "elevation.request",
    "state.read",
    "state.write",
    "state.probe",
    "state.lock",
    "probe.ok",
    "commit.ok",
    "git.decode",
    "git.ok",
    "elevation.check",
    "identity.ok",
    "os.error",
    "start",
    "waiting",
    "attempt",
    "passed",
    "检查 Windows 版本、虚拟化与磁盘",
    "读取安装任务并核对账号",
    "从 GitHub 查询 WSL 稳定版本",
    "查询本机 WSL 版本",
    "检查 WSL 运行时",
    "复用本机 WSL 运行时",
    "读取本地 WSL x64 MSI",
    "核对 WSL x64 MSI 大小与 SHA-256",
    "从 GitHub 下载 Microsoft WSL x64 MSI",
    "通过微软安装 WSL 运行时（不安装发行版）",
    "本机 WSL 低于 2.5.9，正在通过微软更新",
    "执行 wsl.exe --update 更新平台",
    "通过 Web 下载更新 WSL",
    "核对更新后的 WSL 版本",
    "update.required",
    "update.verified",
    "update.duration",
    "update.exit",
    "等待选择 WSL 安装方式",
    "runtime.failed",
    "wsl.runtime.exit",
    "runtime.github",
    "下载 Microsoft WSL 安装包",
    "等待 Windows Installer 安装 WSL",
    "查询 Debian 稳定版代号",
    "读取 Microsoft 发行版清单",
    "下载 Debian 发行版镜像",
    "等待 WSL 导入 Debian 镜像",
    "启动 Debian 并核对系统信息",
    "保存安装结果",
    "DISM 检查虚拟机平台",
    "DISM 检查 Linux 子系统",
    "DISM 启用虚拟机平台",
    "DISM 启用 Linux 子系统",
    "等待 APT 修复确认",
    "等待 Git 安装选择",
    "验证 Microsoft 安装包签名",
    "校验 Debian 镜像摘要",
    "核对安装计划与 Windows 权限",
    "核对续装任务、程序版本与重启记录",
    "等待管理员授权，请查看 UAC 提示",
    "等待 Debian 部署程序响应",
    "finish",
    "handoff",
    "elevated",
    "batch",
    "component",
    "verify",
    "Git 待补装",
    "重新核对 APT 镜像源",
    "download",
    "wsl.exit",
    "msi.exit",
    "dism.exit",
    "启用 Windows 系统功能",
    "核对 WSL 稳定版",
    "获取 Debian 镜像",
    "核对实例与发行版",
    "完成验证",
    "验证 Microsoft 签名并安装 WSL",
    "校验镜像并导入 Debian",
    "部署 Linux 原生程序",
    "重启目标 Debian 实例",
    "检查并停止选中实例",
    "导出 Linux 文件系统",
    "切换默认发行版",
    "核实默认发行版",
    "注销已备份的实例",
    "无备份注销实例",
    "核实注销结果",
    "WSL 运行时",
    "Microsoft-Windows-Subsystem-Linux",
    "VirtualMachinePlatform",
    "导入独立发行版",
    "核对 SHA256 和 TAR 结构",
    "生成备份摘要",
    "item",
];
const CODES: &[&str] = &[
    "base.partial",
    "base.component-pending",
    "base.fnm.integrity",
    "base.node.integrity",
    "base.pnpm.integrity",
    "base.upgrade",
    "base.fnm.stalled",
    "base.fnm.network",
    "base.fnm.builtin",
    "base.node.install",
    "base.pnpm.install",
    "network.preferences",
    "network.sample",
    "base.choice",
    "base.apt.disk",
    "base.apt.lock",
    "base.apt.interrupted",
    "base.apt.dependency",
    "base.apt.configure",
    "base.apt.removal-required",
    "base.apt.timeout",
    "base.apt.unknown",
    "base.apt.repair",
    "base.apt.inspect",
    "windows.release-confirm",
    "instance.stop",
    "instance.restart",
    "instance.restarted",
    "library.directory",
    "library.name",
    "library.startup",
    "library.disk",
    "library.prepare",
    "library.runtime-missing",
    "library.runtime-update",
    "library.update-required",
    "windows.wsl-update",
    "library.restart",
    "windows.wsl-bootstrap",
    "library.registration",
    "instance.linked",
    "library.selection",
    "windows.wsl-capability",
    "windows.wsl-online-timeout",
    "windows.wsl-online-failed",
    "windows.wsl-online-invalid",
    "windows.wsl-online-empty",
    "windows.wsl-online-choice",
    "windows.wsl-online-unavailable",
    "windows.wsl-source",
    "windows.install-debian",
    "windows.install-residual",
    "windows.os-release",
    "windows.architecture",
    "account.taken",
    "account.group",
    "account.home",
    "account.probe",
    "account.bound",
    "account.reserved",
    "account.uid",
    "base.apt.missing",
    "base.apt.conflict",
    "base.apt.rollback",
    "state.migration",
    "agent.ineligible",
    "agent.upgrade-required",
    "state.pending",
    "state.corrupted",
    "state.version",
    "state.owner",
    "state.locked",
    "state.changed",
    "state.permission",
    "state.read",
    "state.write",
    "state.commit",
    "git.identity",
    "guest.user",
    "software.selection",
    "elevation.request",
    "elevation.identity",
    "",
    "unknown",
    "backup.directory",
    "backup.interrupted",
    "backup.invalid",
    "backup.io",
    "backup.partial",
    "backup.skipped",
    "base.apt",
    "base.apt.network",
    "base.apt.mirror",
    "base.apt.suite",
    "base.apt.integrity",
    "base.apt.local",
    "base.docker",
    "base.docker.mirror-conflict",
    "base.fnm",
    "base.git",
    "base.restart",
    "base.ssh",
    "base.user",
    "base.wsl",
    "base.zsh",
    "catalog.invalid",
    "cli.cancelled",
    "cli.invalid",
    "guest.identity",
    "guest.missing",
    "instance.changed",
    "instance.default",
    "instance.set-default",
    "instance.protected",
    "management.busy",
    "restore.receipt",
    "resume.conflict",
    "resume.missing",
    "uninstall.receipt",
    "uninstall.stale",
    "uninstall.verify",
    "uninstall.external",
    "uninstall.confirm",
    "uninstall.partial",
    "uninstall.admin",
    "uninstall.runtime",
    "uninstall.interrupted",
    "uninstall.skipped",
    "windows.api",
    "windows.cancelled",
    "windows.paused",
    "windows.command",
    "windows.conflict",
    "windows.digest",
    "windows.disk",
    "windows.elevated",
    "windows.feature",
    "windows.identity",
    "windows.import",
    "windows.metadata",
    "windows.msi",
    "windows.msi-busy",
    "windows.msi-path",
    "windows.wsl-native",
    "instance.name",
    "windows.prerequisite",
    "windows.reboot",
    "windows.restart",
    "windows.signature",
    "windows.state",
    "windows.timeout",
    "windows.transfer",
    "windows.unsupported",
    "windows.wsl-version",
    "wsl.command",
];
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
static ACTIVE: Mutex<Option<Journal>> = Mutex::new(None);
pub(crate) fn progress(event: &Event) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.record(event)
    }
}
#[cfg(windows)]
pub(crate) fn bind_task(started_ns: u64) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.bind(started_ns);
    }
}
#[cfg(windows)]
pub(crate) fn runtime_failure(reason: &str) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.push("runtime.failed", None, reason);
    }
}
#[cfg(windows)]
pub(crate) fn runtime_version(version: [u32; 3]) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.runtime = Some(version);
    }
}
#[cfg(windows)]
pub(crate) fn repair_exit(code: i32) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
        && let Some(health) = &mut j.guest_health
    {
        health.repair_exit = Some(code);
    }
}
#[cfg(windows)]
pub(crate) fn guest_health(health: crate::health::Health) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.guest_health = Some(health);
    }
}
#[cfg(windows)]
pub(crate) fn online_result(elapsed: std::time::Duration, count: Option<usize>) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.online = Some(journal::Online {
            elapsed_ms: elapsed.as_millis() as u64,
            candidate_count: count.and_then(|n| n.try_into().ok()),
        });
        j.push("wsl.online", None, "");
    }
}
#[cfg(windows)]
pub(crate) fn selected_distribution(name: &str) {
    if wslctl_storage::valid_distribution(name)
        && let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.distribution = Some(name.to_owned());
        j.push("distribution.selected", None, "");
    }
}
#[cfg(windows)]
pub(crate) fn distro_version(code: &str, version_id: &str) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.distro(code, version_id);
    }
}
#[cfg(windows)]
pub(crate) fn apt_source(source: wslctl_engine::AptSource) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.apt_source(source);
    }
}
#[cfg(windows)]
pub(crate) fn attempt_failed(issue: wslctl_download::Transfer) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.failed(issue);
    }
}
#[cfg(windows)]
fn home() -> Result<std::path::PathBuf> {
    let p = crate::native::local()?.join("reports").join(VERSION);
    crate::host::path_check(&p)?;
    Ok(p)
}
#[cfg(windows)]
pub(crate) fn trace<T>(
    op: &str,
    run: impl FnOnce() -> Result<T>,
    describe: impl FnOnce(&mut Journal, &T) -> (&'static str, u8, &'static str),
) -> Result<T> {
    if !OPS.contains(&op) {
        return run();
    }
    crate::network::reset_failure();
    let attached = home()
        .ok()
        .and_then(|p| {
            let dir = p.join("events");
            crate::host::path_check(&dir).ok()?;
            let mut slot = ACTIVE.lock().ok()?;
            if slot.is_some() {
                return None;
            }
            let mut j = Journal::new(&dir, op).ok()?;
            j.push("start", None, "");
            *slot = Some(j);
            Some(())
        })
        .is_some();
    if !attached {
        INCOMPLETE.store(true, Ordering::Relaxed);
    }
    let result = run();
    let journal = if attached {
        ACTIVE.lock().ok().and_then(|mut slot| slot.take())
    } else {
        None
    };
    if let Some(mut j) = journal {
        let (step, code, error) = match &result {
            Ok(v) => describe(&mut j, v),
            Err(e) => ("finish", e.code, e.reason),
        };
        j.push(step, Some(code.into()), error);
        j.sync();
    }
    result
}
#[cfg(windows)]
pub(crate) fn mark(step: &str, value: Option<u64>) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.push(step, value, "")
    }
}
#[cfg(windows)]
pub(crate) fn command_exit(program: &str, code: i32) {
    let label = match program.to_ascii_lowercase().as_str() {
        "wsl.exe" => "wsl.exit",
        "dism.exe" => "dism.exit",
        "msiexec.exe" => "msi.exit",
        _ => return,
    };
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        j.push(label, Some(u64::from(code as u32)), "")
    }
}
pub(crate) fn outcome(j: &mut Journal, v: &Value) -> (&'static str, u8, &'static str) {
    if let Some(passed) = v["passed"].as_array() {
        for (i, id) in install::COMPONENTS.iter().enumerate() {
            if passed.iter().any(|v| v.as_str() == Some(*id)) {
                j.push("passed", Some((i + 1) as u64), "");
            }
        }
    }
    j.ohmyzsh = v["ohmyzsh"]
        .as_str()
        .filter(|s| wslctl_protocol::revision(s))
        .map(str::to_string);
    if v["restartRequired"] == true && v["platformStage"].is_string() {
        return ("finish", 3, "windows.reboot");
    }
    j.software_results =
        serde_json::from_value::<Vec<journal::ComponentResult>>(v["componentResults"].clone())
            .ok()
            .filter(|rows| {
                rows.len() <= wslctl_engine::SOFTWARE.len() && rows.iter().all(|row| row.valid())
            })
            .unwrap_or_default();
    if v["deferredComponents"]
        .as_array()
        .is_some_and(|v| !(v.is_empty() || v.len() == 1 && v[0] == "git"))
    {
        return ("finish", 4, "base.partial");
    }
    if v["gitPending"] == true {
        return ("finish", 4, "base.git");
    }
    if let Some(results) = v["results"].as_array() {
        for (n, r) in results.iter().enumerate() {
            j.push(
                "item",
                Some((n + 1) as u64),
                r["errorCode"].as_str().unwrap_or(""),
            );
        }
    }
    if v["operation"] == "restart-instances" && v["failed"] == true {
        let code = if v["interrupted"] == true { 130 } else { 1 };
        return ("finish", code, "instance.restart");
    }
    if v["operation"] == "uninstall" && v["failed"] == true {
        if v["interrupted"] == true {
            ("finish", 130, "uninstall.interrupted")
        } else {
            ("finish", 1, "uninstall.partial")
        }
    } else if v["interrupted"] == true {
        ("finish", 130, "backup.interrupted")
    } else if v["failed"] == true {
        ("finish", 1, "backup.partial")
    } else if v["elevated"] == true {
        ("elevated", 0, "")
    } else {
        ("finish", 0, "")
    }
}
fn regular(p: &Path) -> bool {
    let Ok(m) = p.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    m.is_file() && m.len() <= SEGMENT_MAX
}
fn history(dir: &Path) -> (Vec<Row>, usize) {
    let mut skipped = 0;
    let mut rows = vec![];
    let entries = match dir.read_dir() {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (rows, 0),
        Err(_) => return (rows, 1),
    };
    let mut files = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|s| s == "jsonl"))
        .filter(|p| {
            if regular(p) {
                true
            } else {
                skipped += 1;
                false
            }
        })
        .collect::<Vec<_>>();
    files.sort();
    skipped += files.len().saturating_sub(50);
    for p in files.iter().rev().take(50).rev() {
        let mut text = String::new();
        if File::open(p)
            .and_then(|f| f.take(SEGMENT_MAX + 1).read_to_string(&mut text))
            .is_err()
            || text.len() as u64 > SEGMENT_MAX
        {
            skipped += 1;
            continue;
        }
        for line in text.lines() {
            if let Ok(r) = serde_json::from_str::<Row>(line)
                && r.valid()
                && r.ohmyzsh.as_deref().is_none_or(wslctl_protocol::revision)
                && OPS.contains(&r.operation.as_str())
                && STEPS.contains(&r.step.as_str())
                && CODES.contains(&r.error.as_str())
            {
                rows.push(r)
            } else {
                skipped += 1
            }
        }
    }
    (rows, skipped)
}
pub(crate) const DOCKER_MIRROR_CONFLICT: &str = "现有 Docker 镜像配置与所选来源冲突，已保留原配置。请核对 /etc/docker/daemon.json 中的 registry-mirrors 和 Docker 实际生效的地址。";

fn hint(code: &str) -> &'static str {
    match code {
        "windows.reboot" => "保存工作后重启，以原账号使用同版程序续装。",
        "windows.paused" => "用户请求暂停。请用原账号打开同版程序，核对已保存步骤。",
        "windows.cancelled" | "backup.interrupted" => "已取消或中断，先确认实际执行进度。",
        "windows.transfer" | "windows.metadata" => {
            "按最后的资源和失败原因排查，可用 doctor --network 检查 Windows 端可达性。"
        }
        "windows.wsl-capability" => {
            "旧版的 wsl --help 可能正常显示帮助但返回 -1。请保留任务并用新版重新检测。"
        }
        "library.startup" => "核对实例注册信息、当前账号的登录启动项和程序位置",
        "library.directory" | "library.disk" | "library.registration" | "instance.linked" => {
            "保留原盘，请勿注销。核对实例列表、目录、磁盘格式与权限"
        }
        "library.runtime-missing" => "在安装实例中安装 WSL 平台，完成后刷新列表",
        "library.runtime-update" => "先更新 WSL 平台，再刷新列表",
        "library.update-required" => {
            "请继续原任务。仅准备平台时使用管理员终端运行 prepare-wsl --update --yes"
        }
        "windows.wsl-update" => {
            "检查网络和 Microsoft Store 后重试。失败后可改用 Web 下载更新或微软官方 MSI 修复。"
        }
        "library.restart" => "重启 Windows 后用原账号重新打开安装实例",
        "windows.wsl-bootstrap" => "检查已登记的 WSL 服务与运行时是否安装完整，更新后重试",
        "library.prepare" => "先准备 WSL，按提示重启后重新检查",
        "windows.wsl-online-timeout" | "windows.wsl-online-failed" => {
            "连接微软官方 WSL 服务异常。请检查网络、DNS、代理和防火墙，在终端重试 wsl --list --online。"
        }
        "windows.wsl-online-empty" | "windows.wsl-online-invalid" => {
            "请核对 wsl --list --online 的 NAME 列。此任务尚未安装 Debian。"
        }
        "windows.wsl-online-choice" | "windows.wsl-online-unavailable" => {
            "请重新查询并选择可用的 Debian 发行版。"
        }
        "windows.wsl-source" | "windows.install-debian" => {
            "检查 WSL 在线发行版列表和下载通道，保留任务并核对是否已注册实例。"
        }
        "windows.install-residual" => "发现安装残留，先核对实例归属和目录，禁止覆盖或直接删除。",
        "windows.os-release" | "windows.architecture" => {
            "核对 Debian 发行代号、系统版本和 x64 架构。"
        }
        "account.taken" | "account.group" | "account.home" | "account.reserved" => {
            "日常用户名与保留账号、用户组或主目录冲突，请换用其他名称。"
        }
        "account.bound" | "account.uid" | "account.probe" => {
            "检查受管账号、UID 和原实例身份，禁止接管已有账号。"
        }
        "state.migration" => "保留原版程序和待办，核对版本和已保存的步骤。",
        "base.apt.missing" => "核对所选软件包在当前发行版本和架构下是否有候选版本。",
        "base.apt.conflict" => "先核对现有 APT 源，自定义配置不可直接覆盖。",
        "base.docker.mirror-conflict" => DOCKER_MIRROR_CONFLICT,
        "base.apt.rollback" => "APT 源恢复失败，请保留原备份并核对后再继续。",
        "windows.wsl-native" => "检查微软服务、代理和网络，或选择经校验的官方 x64 MSI。",
        "windows.msi-busy" => "等待其他安装结束后再续装。",
        "windows.msi-path" => "检查本地 MSI 文件路径及访问权限。",
        "windows.digest" | "windows.signature" | "backup.invalid" => {
            "完整性检查失败，保留原实例并核对来源。"
        }
        "backup.directory" | "backup.io" | "windows.disk" => "核对本地路径、权限和剩余空间。",
        "instance.default" => "指定其他可用默认实例。",
        "instance.set-default" => {
            "无法确认默认实例是否已切换，请刷新实例列表或运行 wsl -l -v 核对默认项。"
        }
        "uninstall.stale" => "请先逐个清理失效注册，再重新确认彻底卸载 WSL",
        "uninstall.external" | "uninstall.confirm" => {
            "核实发行版归属、完整名称及备份目标，外部实例须单独确认。"
        }
        "instance.protected" | "instance.changed" | "windows.identity" => {
            "刷新清单并比对实例归属，禁止强制接管。"
        }
        "base.partial" | "base.component-pending" => {
            "在软件管理中选择相同实例，查看并补装待办组件。"
        }
        "base.fnm.stalled" | "base.fnm.network" | "base.node.install" | "base.pnpm.install" => {
            "检查代理及下载源，使用目标 Debian 实测，确认可用后重试或选择已验证的离线包。"
        }
        "base.fnm.integrity" | "base.node.integrity" | "base.pnpm.integrity" => {
            "校验未通过。请核实来源和文件完整性，保留原实例并停止执行可疑文件。"
        }
        "agent.upgrade-required" => "在软件管理中核对实例并明确确认管理组件升级。",
        "agent.ineligible" => "核对实例版本、管理回执及已配置的日常账号。",
        "state.pending" | "state.corrupted" | "state.version" | "state.changed" => {
            "在修复与续装中重新检测，导出报告后再决定是否重置。"
        }
        "state.owner" | "elevation.identity" | "git.identity" => "使用原账号并核对身份信息。",
        "state.locked" => "等待正在运行的任务结束。",
        "state.read" | "state.write" | "state.commit" | "state.permission" => {
            "检查任务目录权限、磁盘和文件占用。"
        }
        "instance.stop" | "instance.restarted" => {
            "关闭自动启动该实例的终端或编辑器，刷新列表后重新核对。"
        }
        "windows.release-confirm" => "请从修复与续装核对目标 Debian 的版本和代号。",
        "base.apt.inspect" | "base.apt.repair" => {
            "请查看 guestHealth 中的锁、空间、包状态和模拟结果，保留进度。"
        }
        "management.busy" | "windows.state" => "核对账号、版本及未完成任务。",
        "base.apt.network" => "检查 WSL 网络、DNS 和代理。",
        "base.apt.mirror" | "base.apt.suite" => "核对镜像地址、发行代号和同步状态。",
        "base.apt.integrity" => "核对证书、签名、摘要和系统时间，禁止跳过校验。",
        "base.apt.lock" => "等待锁持有进程正常退出，勿删除锁文件。",
        "base.apt.disk" => "检查 Windows 目标盘、Debian 空间和 inode。",
        "base.apt.interrupted"
        | "base.apt.dependency"
        | "base.apt.configure"
        | "base.apt.unknown" => "在修复与续装中检查目标实例，核对 APT 命令、失败包和原生退出码。",
        "base.apt.removal-required" => {
            "操作需要移除已安装软件。可在安装界面暂缓完整升级，再检查实例依赖。"
        }
        "base.apt.timeout" => "检查 WSL 内网络、代理和镜像同步。",
        "base.apt.local" => "检查磁盘、锁、dpkg 状态及依赖。",
        x if x.starts_with("base.") => "核对该组件状态及同版 check 结果。",
        _ => "保留原实例、任务记录和备份，核实状态后再决定是否重试。",
    }
}
fn package(root: &Path, host: &Value, instances: Option<&[Instance]>, exe: &[u8]) -> Result<Value> {
    build_package(root, &root.join("events"), VERSION, host, instances, exe)
}
fn build_package(
    root: &Path,
    events: &Path,
    source: &str,
    host: &Value,
    instances: Option<&[Instance]>,
    exe: &[u8],
) -> Result<Value> {
    let (rows, skipped) = history(events);
    let created = now();
    let incomplete = INCOMPLETE.load(Ordering::Relaxed) || skipped > 0;
    let (mut analysis, overview) = install::report(&rows, source, created, skipped);
    analysis["incomplete"] = incomplete.into();
    analysis["windowIcons"] = match WINDOW_ICONS.load(Ordering::Relaxed) {
        1 => json!("verified"),
        2 => json!("unconfirmed"),
        _ => Value::Null,
    };
    fs::create_dir_all(root).map_err(|_| FAILED)?;
    let dir = tempfile::Builder::new()
        .prefix("M6-")
        .tempdir_in(root)
        .map_err(|_| FAILED)?;
    let id = dir
        .path()
        .file_name()
        .ok_or(FAILED)?
        .to_str()
        .ok_or(FAILED)?;
    let digest = format!("{:x}", Sha256::digest(exe));
    let runtime = host["runtime"].as_str().and_then(crate::version);
    let env = json!({"reportId":id,"version":VERSION,"exeSha256":digest,"createdUnixMs":created,"eventSourceVersion":source,"windowsBuild":host["build"].as_u64(),"x64":host["x64"].as_bool(),"virtualization":host["virtualization"].as_bool(),"administrator":host["administrator"].as_bool(),"wslVersion":runtime,"skipped":skipped});
    let inventory=instances.map(|all|all.iter().enumerate().map(|(n,i)|json!({"index":n+1,"kind":i.kind,"version":i.version,"running":i.running,"default":i.default})).collect::<Vec<_>>());
    let mut install = String::new();
    let mut management = String::new();
    let mut summary = format!(
        "# wslctl 诊断记录 {id}\n\n事件版本 {source}，导出工具版本 {VERSION}，导出工具 SHA256 为 `{digest}`。\n\n仅记录操作，不代表真机验收通过。最近 50 个日志分段中缺少结束事件的操作需人工核实。跳过或超限计数 {skipped}。\n\n"
    );
    if incomplete {
        summary.push_str("部分日志未能写入、读取或超出保留范围。请结合现场核对，避免根据缺失记录推断安装结果。\n\n")
    }
    summary.push_str(&overview);
    for r in &rows {
        let dest = if matches!(
            r.operation.as_str(),
            "upgrade-agent" | "install" | "configure" | "update" | "resume" | "check"
        ) {
            &mut install
        } else {
            &mut management
        };
        dest.push_str(&serde_json::to_string(r).map_err(|_| FAILED)?);
        dest.push('\n');
        if matches!(r.step.as_str(), "finish" | "handoff" | "elevated" | "start")
            || !r.error.is_empty()
        {
            summary.push_str(&format!(
                "- {}  {}  {}  {} ms  {}  {} {}\n",
                r.started_ms,
                r.operation,
                r.step,
                r.elapsed_ms,
                r.value.map(|n| n.to_string()).unwrap_or_default(),
                r.error,
                if r.error.is_empty() {
                    ""
                } else {
                    hint(&r.error)
                }
            ))
        }
    }
    let verification = json!({"scope":"operation-events","checks":rows.iter().filter(|r|matches!(r.step.as_str(),"verify"|"verified"|"passed")||r.operation=="verify-backup"||r.operation=="check").collect::<Vec<_>>()});
    let status = crate::recovery_status(false, false)
        .unwrap_or_else(|e| json!({"status":e.reason,"version":VERSION}));
    let recovery = json!({"current":status,"eventSourceVersion":source,"events":rows.iter().filter(|r|matches!(r.operation.as_str(),"recovery"|"identity"|"elevation"|"install"|"resume"|"configure"|"upgrade-agent")).collect::<Vec<_>>()});
    let path = dir.path().join("diagnostics.zip");
    let mut zip = ZipWriter::new(File::create_new(&path).map_err(|_| FAILED)?);
    for (name, body) in [
        ("environment.json", env.to_string()),
        ("recovery.json", recovery.to_string()),
        ("instances.json", json!({"instances":inventory}).to_string()),
        ("verification.json", verification.to_string()),
        ("installation.json", analysis.to_string()),
        ("installation.log", install),
        ("operations.log", management),
        ("summary.md", summary),
    ] {
        let bytes = body.as_bytes();
        fs::write(dir.path().join(name), bytes).map_err(|_| FAILED)?;
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|_| FAILED)?;
        zip.write_all(bytes).map_err(|_| FAILED)?;
    }
    zip.finish()
        .map_err(|_| FAILED)?
        .sync_all()
        .map_err(|_| FAILED)?;
    let result = json!({"reportId":id,"archive":path,"incomplete":incomplete,"eventSourceVersion":source,"events":rows.len(),"skipped":skipped,"hostAvailable":host["build"].is_u64(),"instancesAvailable":instances.is_some()});
    let _ = dir.keep();
    Ok(result)
}
#[cfg(windows)]
pub(crate) fn export() -> Result<Value> {
    use crate::management::{self, Request};
    let root = home()?;
    crate::host::path_check(&root.join("events"))?;
    crate::progress::work(0, 3, None, "采集 Windows 环境");
    let host = crate::host::diagnostic_host();
    crate::progress::work(1, 3, None, "读取实例清单");
    let all = management::execute(Request::Instances, false, None)
        .ok()
        .and_then(|v| serde_json::from_value::<Vec<Instance>>(v["instances"].clone()).ok());
    crate::progress::work(2, 3, None, "整理日志并生成诊断包");
    let exe = std::env::current_exe()
        .and_then(fs::read)
        .map_err(|_| FAILED)?;
    package(&root, &host, all.as_deref(), &exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::management::Kind;
    #[test]
    fn reports_are_redacted_and_never_include_raw_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("events");
        let mut log = Journal::new(&dir, "install").unwrap();
        log.push("start", None, "");
        log.push("private-sample", None, "");
        log.push("component", Some(2), "");
        log.push("finish", Some(1), "base.user");
        log.push("finish", Some(1), "private-sample");
        drop(log);
        fs::write(dir.join("private-sample.jsonl"),r#"{"started_ms":0,"elapsed_ms":1,"operation":"backup","step":"start","value":null,"error":"private-sample"}
{"started_ms":0,"elapsed_ms":1,"operation":"backup","step":"start","value":null,"error":"","token":"private-sample"}
incomplete"#).unwrap();
        fs::write(dir.join("filesystem.tar"), "private-sample").unwrap();
        let i = Instance {
            name: "private-sample".into(),
            id: "private-sample".into(),
            location: r"C:\Users\private-sample".into(),
            kind: Kind::Managed,
            default: true,
            running: true,
            version: 2,
        };
        let host = json!({"runtime":"3.0.5","build":26100,"adminName":"private-sample","token":"private-sample","path":"private-sample"});
        let r = package(root.path(), &host, Some(&[i]), b"executable").unwrap();
        assert_eq!(r["skipped"], 3);
        assert_eq!(r["events"], 4);
        let file = File::open(r["archive"].as_str().unwrap()).unwrap();
        let mut z = zip::ZipArchive::new(file).unwrap();
        assert_eq!(z.len(), 8);
        for n in [
            "environment.json",
            "recovery.json",
            "instances.json",
            "verification.json",
            "summary.md",
            "installation.json",
            "installation.log",
            "operations.log",
        ] {
            let mut data = String::new();
            z.by_name(n).unwrap().read_to_string(&mut data).unwrap();
            assert!(!data.contains("private-sample"));
            if n == "recovery.json" {
                let data: Value = serde_json::from_str(&data).unwrap();
                assert!(data["current"]["status"].is_string());
                assert!(data["events"].is_array());
            }
            if n == "summary.md" {
                assert!(data.contains("base.user"))
            }
            if n == "environment.json" {
                let env: Value = serde_json::from_str(&data).unwrap();
                assert_eq!(env["wslVersion"], json!([3, 0, 5]));
                assert_eq!(env["windowsBuild"], 26100)
            }
        }
    }
    #[test]
    fn upgrade_diagnostics_distinguish_agent_issues_from_pending_tasks() {
        let root = tempfile::tempdir().unwrap();
        let mut log = Journal::new(&root.path().join("events"), "upgrade-agent").unwrap();
        log.push("start", None, "");
        log.push("finish", Some(1), "agent.ineligible");
        drop(log);
        let r = package(root.path(), &json!({}), None, b"exe").unwrap();
        let file = File::open(r["archive"].as_str().unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        for name in ["installation.log", "installation.json", "recovery.json"] {
            let mut data = String::new();
            zip.by_name(name)
                .unwrap()
                .read_to_string(&mut data)
                .unwrap();
            assert!(
                data.contains("upgrade-agent") && data.contains("agent.ineligible"),
                "{name}"
            );
        }
        assert!(hint("agent.upgrade-required").contains("软件管理"));
    }

    #[test]
    fn missing_probes_still_export_distinct_partial_reports() {
        let d = tempfile::tempdir().unwrap();
        let a = package(d.path(), &Value::Null, None, b"exe").unwrap();
        let b = package(d.path(), &Value::Null, None, b"exe").unwrap();
        assert_ne!(a["archive"], b["archive"]);
        assert_eq!(a["hostAvailable"], false);
        assert_eq!(a["instancesAvailable"], false);
        assert_eq!(a["events"], 0);
    }
    #[test]
    fn platform_restart_is_not_reported_as_finished() {
        let root = tempfile::tempdir().unwrap();
        let mut j = Journal::new(root.path(), "prepare-wsl").unwrap();
        j.push("start", None, "");
        j.push("启用 Windows 系统功能", None, "");
        let v = json!({"restartRequired":true,"platformStage":"features"});
        let (event, code, reason) = outcome(&mut j, &v);
        j.push(event, Some(code.into()), reason);
        drop(j);
        let (events, skipped) = history(root.path());
        assert_eq!(skipped, 0);
        let (report, _) = install::report(&events, VERSION, 0, 0);
        let op = &report["operationsNewestFirst"][0];
        assert_eq!(op["status"], "等待重启 Windows");
        assert_eq!(op["lastStage"], "启用 Windows 系统功能");
        assert_eq!(op["errorCode"], "windows.reboot");
        for code in [
            "library.runtime-missing",
            "library.runtime-update",
            "windows.wsl-bootstrap",
            "library.restart",
        ] {
            assert!(CODES.contains(&code));
        }
    }
    #[test]
    fn batch_results_are_written_to_the_current_journal_only() {
        let d = tempfile::tempdir().unwrap();
        let mut j = Journal::new(d.path(), "backup").unwrap();
        let v = json!({"results":[{"backup":"private-sample"},{"errorCode":"backup.io","name":"private-sample"}],"failed":true});
        assert_eq!(outcome(&mut j, &v), ("finish", 1, "backup.partial"));
        drop(j);
        let (events, skipped) = history(d.path());
        assert_eq!(skipped, 0);
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].error, "backup.io");
    }
    #[test]
    fn bounded_history_drops_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..52 {
            fs::write(dir.path().join(format!("{n:03}.jsonl")),format!(r#"{{"started_ms":{n},"elapsed_ms":0,"operation":"restore","step":"start","value":null,"error":""}}"#)).unwrap()
        }
        fs::write(dir.path().join("overflow.jsonl"), vec![b'a'; 131073]).unwrap();
        let (rows, skipped) = history(dir.path());
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[0].started_ms, 2);
        assert_eq!(skipped, 3);
    }
}

#[test]
fn diagnostic_source_is_allowlisted() {
    let dir = tempfile::tempdir().unwrap();
    let mut j = Journal::new(dir.path(), "configure").unwrap();
    let revision = format!("builtin:{}", "a".repeat(40));
    for source in ["user@example.org", revision.as_str()] {
        let (step, code, err) = outcome(&mut j, &json!({"gitPending":true,"ohmyzsh":source}));
        assert_eq!(code, 4);
        j.push(step, Some(code.into()), err);
    }
    let (rows, _) = history(dir.path());
    assert_eq!(rows.len(), 2);
    assert!(rows[0].ohmyzsh.is_none());
    assert_eq!(rows[1].ohmyzsh.as_ref(), Some(&revision));
}

#[cfg(windows)]
pub(crate) fn snapshot(source: Option<&str>) -> Result<Value> {
    let source = source.unwrap_or(VERSION);
    if !crate::snapshot_versions().any(|known| known == source) {
        return Err(FAILED);
    }
    let root = home()?;
    let events = crate::native::local()?
        .join("reports")
        .join(source)
        .join("events");
    crate::host::path_check(&events)?;
    let exe = std::env::current_exe()
        .and_then(fs::read)
        .map_err(|_| FAILED)?;
    build_package(&root, &events, source, &Value::Null, None, &exe)
}

#[cfg(windows)]
pub(crate) fn software_route(sources: &wslctl_engine::Sources) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
        && sources.valid()
    {
        j.artifact = Some(journal::Artifact::Route {
            sources: sources.clone(),
            mode: crate::preferences::load()
                .map(|s| s.mode_name())
                .unwrap_or("unknown")
                .into(),
        });
        j.push("network.route", None, "");
    }
}
#[cfg(windows)]
pub(crate) fn software_issue(issue: &wslctl_protocol::ComponentIssue) {
    if let Ok(mut guard) = ACTIVE.lock()
        && let Some(j) = guard.as_mut()
    {
        let event = journal::Artifact::Issue {
            id: issue.id.clone(),
            cause: issue.reason.clone(),
            offline: issue.offline,
        };
        if event.valid() {
            j.artifact = Some(event);
            j.push("component.issue", None, "");
        }
    }
}
