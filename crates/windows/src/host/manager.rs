use super::*;
pub(crate) mod accounts;
pub(crate) mod keys;
pub(crate) mod library;
use crate::management::*;
use inspection::overlap;
use receipts::{Recovery, normalized};
use std::path::PathBuf;

struct WindowsManager {
    state: PathBuf,
    sid: String,
}
fn busy() -> Failure {
    error(
        "state",
        "management.busy",
        "存在安装、续装或管理任务，请完成后再试",
    )
}
fn disk() -> Failure {
    error(
        "backup",
        "backup.directory",
        "请使用空间充足、位于实例目录之外的本地独立目录",
    )
}
fn checked_read(p: &Path) -> Result<Option<Vec<u8>>> {
    path_check(p)?;
    match File::open(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(mut f) if f.metadata().map_err(|_| STATE)?.len() <= 65536 => {
            let mut bytes = vec![];
            f.read_to_end(&mut bytes).map_err(|_| STATE)?;
            Ok(Some(bytes))
        }
        _ => Err(STATE),
    }
}
fn list(args: &[&str]) -> Result<Vec<String>> {
    let out = run("wsl.exe", args, 30)?;
    if out.code != 0 {
        return Err(invalid());
    }
    Ok(out
        .text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}
fn canonical(path: &Path) -> Result<String> {
    let mut base = path;
    while !base.try_exists().map_err(|_| disk())? {
        base = base.parent().ok_or_else(disk)?
    }
    let full = fs::canonicalize(base)
        .map_err(|_| disk())?
        .join(path.strip_prefix(base).map_err(|_| disk())?);
    Ok(normalized(full.to_str().ok_or_else(disk)?))
}
impl WindowsManager {
    fn pending(&self) -> Result<bool> {
        match self.state.join("pending.json").symlink_metadata() {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(STATE),
        }
    }
    fn receipt(&self, name: &str, restored: bool) -> PathBuf {
        let prefix = if restored { "restored" } else { "instance" };
        self.state.join(format!("{prefix}-{name}.json"))
    }
    fn classify(&self, i: &Instance) -> std::result::Result<Kind, InstanceIssue> {
        inspection::classify(
            i,
            || {
                // classify has already checked the absolute Windows path syntax.
                native::free(&i.location[..3]).map_err(|_| IssueReason::DiskUnavailable)?;
                inspection::directory_exists(Path::new(&i.location))
            },
            || self.record_kind(i),
        )
    }
    fn record_kind(&self, i: &Instance) -> Result<Kind> {
        let managed = checked_read(&self.receipt(&i.name, false))?;
        let restored = checked_read(&self.receipt(&i.name, true))?;
        receipts::classify(
            i,
            &self.sid,
            managed.as_deref(),
            restored.as_deref(),
            library::linked(&self.state, &i.location)?,
        )
    }
}
pub(super) fn ensure_unlinked(state: &Path, location: &str) -> Result<()> {
    if library::linked(state, location)? {
        return Err(denied());
    }
    Ok(())
}
impl Backend for WindowsManager {
    fn start_session(&self, item: &Instance) -> Result<()> {
        library::start_session(self, item)
    }
    fn platform_plan(&self) -> Result<Vec<PlatformStep>> {
        if !native::admin() {
            return Err(error(
                "uninstall",
                "uninstall.admin",
                "请使用当前 Windows 账号以管理员身份运行，彻底卸载会影响所有用户",
            ));
        }
        let mut steps = vec![];
        match runtime()? {
            Runtime::Installed(_) => steps.push(PlatformStep::Runtime),
            Runtime::BootstrapPrompt => (),
            Runtime::Unknown => {
                return Err(error(
                    "uninstall",
                    "uninstall.runtime",
                    "无法识别 WSL 运行时，请先核对系统状态",
                ));
            }
        }
        for step in [
            PlatformStep::LinuxSubsystem,
            PlatformStep::VirtualMachinePlatform,
        ] {
            match feature(step.label())?.as_str() {
                "Enabled" => steps.push(step),
                "Disabled" | "Disabled with Payload Removed" => (),
                _ => {
                    return Err(error(
                        "uninstall",
                        "windows.feature",
                        "Windows 功能状态异常或等待重启，请重启后重新核对",
                    ));
                }
            }
        }
        Ok(steps)
    }
    fn remove_component(&self, step: PlatformStep) -> Result<bool> {
        native::checkpoint()?;
        if step == PlatformStep::Runtime {
            let out = run("wsl.exe", &["--uninstall"], 0)?;
            return match out.code {
                3010 => Ok(true),
                0 if runtime()? == Runtime::BootstrapPrompt => Ok(false),
                _ => Err(error(
                    "uninstall",
                    "uninstall.runtime",
                    "实例已注销，未能核实运行时卸载结果。请检查 Windows 已安装的应用及 WSL 版本",
                )),
            };
        }
        let opt = format!("/FeatureName:{}", step.label());
        let out = run(
            "dism.exe",
            &["/Online", "/Disable-Feature", &opt, "/NoRestart"],
            0,
        )?;
        if matches!(out.code, 0 | 3010) {
            match feature(step.label())?.as_str() {
                "Disabled" | "Disabled with Payload Removed" => return Ok(out.code == 3010),
                "Disable Pending" => return Ok(true),
                _ => (),
            }
        }
        Err(error(
            "uninstall",
            "windows.feature",
            "未能确认功能已禁用，请核对 Windows 功能及重启状态",
        ))
    }

    fn inventory(&self) -> Result<Inventory> {
        let mut inventory = Inventory::default();
        let root = match RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
        {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(inventory),
            Err(_) => return Err(invalid()),
        };
        let mut ids = vec![];
        for key in root.enum_keys() {
            let id = key.map_err(|_| invalid())?;
            if id.starts_with('{') {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return Ok(inventory);
        }
        if !matches!(runtime()?, Runtime::Installed(_)) {
            return Err(crate::runtime::UNKNOWN);
        }
        let names = list(&["--list", "--quiet"])?;
        let running = list(&["--list", "--running", "--quiet"])?;
        let default = root
            .get_value::<String, _>("DefaultDistribution")
            .unwrap_or_default();
        for id in ids {
            let key = root.open_subkey(&id).map_err(|_| invalid())?;
            let name: String = key.get_value("DistributionName").map_err(|_| invalid())?;
            let p: String = key.get_value("BasePath").unwrap_or_default();
            let mut item = Instance {
                name,
                default: id.eq_ignore_ascii_case(&default),
                id,
                version: key.get_value("Version").unwrap_or_default(),
                location: p.trim_start_matches(r"\\?\").trim_end_matches('\\').into(),
                running: false,
                kind: Kind::Unknown,
            };
            match self.classify(&item) {
                Ok(kind) => item.kind = kind,
                Err(mut issue) => {
                    if issue.can_cleanup {
                        let local = match key.get_value::<String, _>("VhdFileName") {
                            Ok(name) => inspection::local_vhd(&name),
                            Err(e) => e.kind() == io::ErrorKind::NotFound,
                        };
                        if !local {
                            issue = InstanceIssue::blocked(IssueReason::UnsafePath);
                        }
                    }
                    inventory.issues.insert(item.id.clone(), issue);
                }
            }
            inventory.items.push(item);
        }
        inspection::reconcile(&mut inventory, &names, &running);
        if inventory.issues.values().any(|issue| issue.can_cleanup)
            && self.pending().unwrap_or(true)
        {
            for issue in inventory
                .issues
                .values_mut()
                .filter(|issue| issue.can_cleanup)
            {
                *issue = InstanceIssue::blocked(IssueReason::Pending);
            }
        }
        Ok(inventory)
    }
    fn directory(&self, dir: &Path, all: &[Instance], space: u64) -> Result<()> {
        path_check(dir).map_err(|_| disk())?;
        let target = canonical(dir)?;
        if (dir.try_exists().map_err(|_| disk())? && !dir.is_dir())
            || overlap(&target, &canonical(&self.state)?)
            || overlap(&target, &canonical(&native::legacy_state()?)?)
        {
            return Err(disk());
        }
        for i in all {
            if i.location.is_empty()
                || overlap(&target, &i.location)
                || overlap(&target, &canonical(Path::new(&i.location))?)
            {
                return Err(disk());
            }
        }
        if space > 0
            && native::free(dir.to_str().ok_or_else(disk)?.get(..3).ok_or_else(disk)?)?
                < space.saturating_add(256 << 20)
        {
            return Err(disk());
        }
        Ok(())
    }
    fn autostart(&self, item: &Instance) -> Option<bool> {
        library::enabled(std::slice::from_ref(item))
            .ok()
            .map(|items| items.contains(&item.id))
    }
    fn estimate(&self, i: &Instance) -> Result<u64> {
        let files = fs::read_dir(&i.location).map_err(|_| disk())?;
        let mut bytes = 0u64;
        for file in files {
            let entry = file.map_err(|_| disk())?;
            let m = entry.metadata().map_err(|_| disk())?;
            if m.is_file() {
                bytes = bytes.saturating_add(m.len())
            }
        }
        Ok(bytes.max(1 << 30))
    }
    fn command(&self, args: &[&str]) -> Result<()> {
        native::checkpoint()?;
        if run("wsl.exe", args, management_timeout(args))?.code != 0 {
            return Err(error(
                "management",
                "wsl.command",
                "WSL 操作未完成，请核对目标状态、备份目录及磁盘空间",
            ));
        }
        Ok(())
    }
    fn restored(&self, i: &Instance, digest: &str) -> Result<()> {
        ensure_unlinked(&self.state, &i.location)?;
        let receipt = Recovery::new(&self.sid, i, digest);
        let mut tmp = tempfile::NamedTempFile::new_in(&self.state).map_err(|_| STATE)?;
        serde_json::to_writer(&mut tmp, &receipt).map_err(|_| STATE)?;
        tmp.as_file().sync_all().map_err(|_| STATE)?;
        tmp.persist_noclobber(self.receipt(&i.name, true))
            .map_err(|_| {
                error(
                    "restore",
                    "restore.receipt",
                    "已导入，登记失败。请保留实例并核对记录",
                )
            })?;
        Ok(())
    }
    fn clear_startup(&self, i: &Instance) -> Result<()> {
        library::disable(i)
    }
    fn retired(&self, i: &Instance, backup: Option<&Path>) -> Result<()> {
        let fail = error(
            "uninstall",
            "uninstall.receipt",
            "已注销，记录归档失败。请保留原登记文件并核对状态",
        );
        let archive = self.state.join("retired");
        path_check(&archive)?;
        fs::create_dir_all(&archive).map_err(|_| fail)?;
        let src = self.receipt(&i.name, i.kind == Kind::Restored);
        let dest = if let Some(backup) = backup {
            archive
                .join(backup.file_name().ok_or(fail)?)
                .with_extension("json")
        } else {
            tempfile::Builder::new()
                .prefix("no-backup-")
                .tempdir_in(&archive)
                .map_err(|_| fail)?
                .keep()
                .join("receipt.json")
        };
        if dest.try_exists().map_err(|_| fail)? || self.record_kind(i).map_err(|_| fail)? != i.kind
        {
            return Err(fail);
        }
        fs::rename(src, dest).map_err(|_| fail)
    }
}
/// Recheck the same ownership rules as the list, including protected names,
/// conflicting registrations and overlapping paths, while holding the write lock.
pub(super) fn ensure_unclaimed(t: &Task, dir: &Path) -> Result<()> {
    let host = WindowsManager {
        state: dir.to_owned(),
        sid: native::sid()?,
    };
    let i = Instance {
        name: t.target.distro.clone(),
        id: t.registration.clone().ok_or_else(denied)?,
        location: t.target.location.clone(),
        version: 2,
        running: false,
        default: false,
        kind: Kind::Unknown,
    };
    if host.classify(&i).map_err(|_| denied())? != Kind::External {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn ensure_managed(task: &Task) -> Result<()> {
    let host = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    if host.snapshot()?.iter().any(|item| {
        item.kind == Kind::Managed
            && item.name == task.target.distro
            && Some(&item.id) == task.registration.as_ref()
            && normalized(&item.location) == normalized(&task.target.location)
    }) {
        Ok(())
    } else {
        Err(denied())
    }
}

pub(crate) fn execute(req: Request, dry: bool, mut bound: Option<Vec<Instance>>) -> Result<Value> {
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    path_check(&h.state)?;
    let write = matches!(
        req,
        Request::Stop { .. }
            | Request::RestartInstances
            | Request::SetDefault { .. }
            | Request::Backup { .. }
            | Request::Restore { .. }
            | Request::Purge { .. }
            | Request::CleanupStale { .. }
            | Request::Uninstall { .. }
    );
    let _lock = if write && !dry {
        wizard::platform::gate()?;
        path_check(&h.state.join("task.lock"))?;
        Some(Store::lock(&h.state).map_err(|_| busy())?)
    } else {
        None
    };
    if write && h.pending()? {
        let Request::Stop { name } = &req else {
            return Err(busy());
        };
        let task = wizard::pending_registered(&h.state, &h.sid, None)?;
        if task.target.distro != *name {
            return Err(busy());
        }
        let now = h.snapshot()?;
        if !now.iter().any(|i| {
            i.name == *name && Some(&i.id) == task.registration.as_ref() && i.kind == Kind::External
        }) {
            return Err(denied());
        }
        if bound.is_none() {
            bound = Some(now);
        }
    }
    if matches!(req, Request::RestartInstances) {
        // Check the same prerequisites as a manual start before terminating anything.
        crate::runtime::require_ready(runtime()?, |_| {})?;
    }
    if let Request::Restore { name, location, .. } = &req {
        ensure_unlinked(&h.state, location)?;
        wslctl_engine::plan(&Catalog::embedded().map_err(|_| STATE)?, Some(name), None)
            .map_err(|_| denied())?;
        for restored in [true, false] {
            if checked_read(&h.receipt(name, restored))?.is_some() {
                return Err(denied());
            }
        }
    }
    let _interrupt = if !progress::active() && write && !dry {
        Some(native::InterruptGuard::install()?)
    } else {
        None
    };
    let purge = matches!(req, Request::Purge { .. }) && !dry;
    let mut result = perform(&h, req, dry, bound)?;
    if let Some(instances) = result.get("instances") {
        let all: Vec<Instance> = serde_json::from_value(instances.clone()).map_err(|_| STATE)?;
        // A restricted Run key cannot make backup and recovery inaccessible.
        match library::enabled(&all) {
            Ok(ids) => result["autostartIds"] = json!(ids),
            Err(e) => result["autostartError"] = json!(e.reason),
        }
    }
    if purge && result["restartRequired"] == true && wizard::save_purge_restart().is_err() {
        // Never discard the actual uninstall result when the reminder cannot be saved.
        result["restartReminderFailed"] = json!(true);
    }
    Ok(result)
}

pub(crate) fn network_targets() -> Result<Vec<Instance>> {
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    h.snapshot()
}
