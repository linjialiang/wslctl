//! Interactive installation uses the same checked deployment as the CLI.
use super::*;
pub(crate) mod platform;
mod support;
pub use crate::deployment::DistributionChoice;
pub use crate::native::checkpoint;
pub use crate::recovery::Status;
pub use platform::{PlatformResume, request_platform_update, restore_platform};
pub(super) use support::check_resume;
pub(crate) use support::pending_registered;
pub(super) fn inspect_apt_failure(task: &Task) {
    if !native::stopped() {
        // Preserve the failing WSL command and the original APT stage.
        let _ = progress::probe(|| support::health(task));
    }
}
pub use support::{
    abandon_for_removal, confirm_release, inspect_guest, registered_progress, repair_guest,
    resolve_account,
};

type Picker = dyn Fn(&[String], Option<&str>, [u32; 3]) -> Result<DistributionChoice>;
thread_local! {
    static PICKER: std::cell::RefCell<Option<Box<Picker>>> = const { std::cell::RefCell::new(None) };
}

/// Install only on the worker doing this deployment. UAC and RunOnce never
/// receive callbacks, indices or an authorization to skip online validation.
pub fn with_distribution_picker<T>(
    picker: impl Fn(&[String], Option<&str>, [u32; 3]) -> Result<DistributionChoice> + 'static,
    work: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Box<Picker>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PICKER.set(self.0.take());
        }
    }
    let _restore = Restore(PICKER.replace(Some(Box::new(picker))));
    work()
}
pub(super) fn choose_distribution(names: &[String], task: &Task) -> Result<DistributionChoice> {
    PICKER.with_borrow(|picker| {
        picker.as_ref().ok_or(debian::CHOICE)?(
            names,
            task.distribution.as_deref(),
            task.runtime.ok_or(STATE)?,
        )
    })
}

use crate::{
    recovery::{self, failure},
    ticket,
};
use serde::{Deserialize, Serialize};
use wslctl_engine::AptSource;

const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const NAME: &str = "wslctl-Resume-v3";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    #[serde(default)]
    pub preferred: Option<String>,
    pub software: Software,
    pub configure: bool,
    pub registration: Option<String>,
    pub update: bool,
    #[serde(default)]
    pub update_fnm: bool,
    pub target: Target,
    pub user: Option<String>,
    pub resume: Option<String>,
    pub auto: bool,
}
pub enum Outcome {
    HandedOff,
    Done(Value),
    Reboot(bool),
}
pub use crate::native::{attach_parent, select_directory, select_msi};
pub fn prepare_window() {
    native::taskbar_identity()
}
pub fn is_administrator() -> bool {
    native::admin()
}
pub use crate::ticket::ManagerPage;
pub fn request_manager(destination: ManagerPage) -> Result<()> {
    if native::admin() {
        return Err(STATE);
    }
    let page = destination.route();
    let sid = native::sid()?;
    match native::launch_wizard(&format!("--wizard-manager {page}:{sid}"))? {
        0 => Ok(()),
        _ => Err(Failure {
            stage: "host",
            reason: "windows.cancelled",
            message: "已取消授权，当前仍为普通用户模式。未执行卸载。",
            code: 130,
        }),
    }
}
pub fn manager_page(arg: &str) -> Result<ManagerPage> {
    ticket::manager_page(arg, &native::sid()?, native::admin()).ok_or_else(|| {
        error(
            "host",
            "windows.identity",
            "未取得原账号的管理员权限。请关闭窗口，使用原账号重新授权。",
        )
    })
}
fn executable_hash(path: &Path) -> io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hash.finalize().into())
}
pub fn fingerprint(t: &Task) -> Result<String> {
    let read = |e| recovery::io_error(e, "state.read");
    let exe = std::env::current_exe().map_err(read)?;
    Ok(ticket::fingerprint_hash(
        t,
        &executable_hash(&exe).map_err(read)?,
    ))
}
pub(super) fn checked_task(dir: &Path, owner: &str) -> Result<Option<Task>> {
    path_check(&dir.join("pending.json"))?;
    let state = recovery::inspect(dir, owner, false)?;
    match state.code {
        "state.idle" => Ok(None),
        "state.pending" => Ok(state.task),
        code => Err(failure(code)),
    }
}
/// Read only the local account's registrations and receipts. Never launch
/// wsl.exe from an edit callback (the inbox stub can start installation).
pub fn check_instance_name(name: &str) -> Result<()> {
    wslctl_engine::validate_new_instance(name)
        .map_err(|msg| error("plan", "instance.name", msg))?;
    if registration(name)?.is_some()
        || pending_task()?.is_some_and(|t| t.target.distro.eq_ignore_ascii_case(name))
    {
        return Err(conflict());
    }
    install::no_receipt(&native::local()?.join("state-v3"), name)
}
pub fn generated_target_available(name: &str) -> Result<bool> {
    let target = Target {
        distro: name.to_owned(),
        location: location(name)?,
    };
    let test = Task::new(target, native::sid()?);
    match check_instance_name(name).and_then(|_| install::vacant(&test)) {
        Ok(()) => Ok(true),
        Err(e) if e.reason == "windows.conflict" => Ok(false),
        Err(e) => Err(e),
    }
}
fn pending_task() -> Result<Option<Task>> {
    checked_task(&native::local()?.join("state-v3"), &native::sid()?)
}
pub fn pending(login: Option<&str>) -> Result<Option<Job>> {
    let Some(t) = pending_task()? else {
        return if login.is_some() {
            Err(STATE)
        } else {
            Ok(None)
        };
    };
    resume_job(t, login).map(Some)
}
fn resume_job(t: Task, login: Option<&str>) -> Result<Job> {
    let key = fingerprint(&t)?;
    if login.is_some_and(|v| v != key || !ticket::after_reboot(&t, native::boot())) {
        return Err(STATE);
    }
    Ok(Job {
        preferred: None,
        target: t.target,
        software: t.software,
        configure: false,
        registration: None,
        update: false,
        update_fnm: false,
        user: t.base_user,
        resume: Some(key),
        auto: login.is_some(),
    })
}

fn migration_error() -> Failure {
    error(
        "state",
        "state.migration",
        "仅可迁移已验证的兼容任务。请核对 wslctl 版本、目录、账号及实例状态。",
    )
}

pub(super) fn verify_bound(task: &Task) -> Result<()> {
    if support::check_markers(task)? != support::Binding::Bound {
        return Err(install::account_probe());
    }
    Ok(())
}
fn migration_target(dir: &Path, task: &Task, confirm: bool) -> Result<()> {
    if task.registration.is_none() {
        return install::vacant(task);
    }
    if task.phase != Phase::Verify
        || !(task.guest_step == Some(wslctl_storage::GuestStep::Prepare)
            || task.migrating_configuration())
        || task.registration.as_deref() != Some(identity(&task.target)?.as_str())
    {
        return Err(migration_error());
    }
    install::no_receipt(dir, &task.target.distro)?;
    manager::ensure_unclaimed(task, dir)?;
    if confirm {
        install::verify(task)?;
        if task.guest_step == Some(wslctl_storage::GuestStep::Configure) {
            verify_bound(task)?;
        } else {
            support::check_markers(task)?;
        }
        if task.registration.as_deref() != Some(identity(&task.target)?.as_str()) {
            return Err(migration_error());
        }
    }
    Ok(())
}
/// The preview performs no guest calls and creates neither a directory nor a lock.
fn preview_import(dir: &Path, owner: &str, expected: &str, check_lock: bool) -> Result<Task> {
    let path = dir.join("pending.json");
    path_check(&path)?;
    path_check(&dir.join("task.lock"))?;
    let current = recovery::inspect(dir, owner, check_lock)?;
    if !current.resettable() || current.token != expected {
        return Err(failure("state.changed"));
    }
    if current.code != "state.version"
        || !matches!(
            current.saved_version.as_deref(),
            Some(
                "3.0.0-alpha.17"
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
        )
    {
        return Err(migration_error());
    }
    let candidate = Store::migration_candidate(&path, owner).map_err(|_| migration_error())?;
    let c = Catalog::embedded().map_err(|_| STATE)?;
    valid(&c, &candidate.target)?;
    wslctl_engine::plan(
        &c,
        Some(&candidate.target.distro),
        candidate.base_user.as_deref(),
    )
    .map_err(|_| migration_error())?;
    migration_target(dir, &candidate, false)?;
    if current.token != recovery::inspect(dir, owner, check_lock)?.token {
        return Err(failure("state.changed"));
    }
    Ok(candidate)
}
pub fn migration_available(token: &str) -> bool {
    let (Ok(root), Ok(sid)) = (native::local(), native::sid()) else {
        return false;
    };
    preview_import(&root.join("state-v3"), &sid, token, true).is_ok()
}

/// Display only. Confirming a migration rereads the locked original, never a
/// source supplied by the caller for an alpha.18 or later record.
pub fn migration_source(status: &Status) -> Option<AptSource> {
    if status.resettable()
        && matches!(
            status.saved_version.as_deref(),
            Some(
                "3.0.0-alpha.18"
                    | "3.0.0-alpha.19"
                    | "3.0.0-alpha.20"
                    | "3.0.0-alpha.21"
                    | "3.0.0-alpha.22"
                    | "3.0.0-alpha.23"
                    | "3.0.0-alpha.24"
                    | "3.0.0-alpha.25"
                    | "0.1.0-rc.1"
            )
        )
    {
        Some(status.task.as_ref()?.software.apt_source)
    } else {
        None
    }
}

pub fn migrate_pending(expected: &str, source: AptSource) -> Result<Job> {
    crate::diagnostics::trace(
        "recovery",
        || {
            let root = native::local()?;
            let dir = root.join("state-v3");
            path_check(&dir.join("task.lock"))?;
            let store = Store::lock(&dir).map_err(storage)?;
            let sid = native::sid()?;
            let original = preview_import(&dir, &sid, expected, false)?;
            crate::diagnostics::bind_task(original.started_ns());
            let next = original.migrated(source).map_err(storage)?;
            if next.base_user.is_some() {
                guest::available()?;
            }
            if next.software.selection.has("git") {
                guest::decode(&next.software)?;
            }
            // Prepare the new fingerprint before the commit. Nothing that could
            // fail may be needed to construct the resume job after the switch.
            let job = resume_job(next, None)?;
            let archive = root.join("recovery");
            path_check(&archive)?;
            migration_target(&dir, &original, true)?;
            if recovery::inspect(&dir, &sid, false)?.token != expected {
                return Err(failure("state.changed"));
            }
            store
                .migrate_import(&original, source, &archive)
                .map_err(storage)?;
            Ok(job)
        },
        |_, _| ("finish", 0, ""),
    )
}

/// A UI hint only. The locked write path below checks identity and conflicts.
pub fn pending_changes(token: &str) -> Result<(bool, bool)> {
    let original = pending_task()?.ok_or_else(|| failure("state.changed"))?;
    if fingerprint(&original)? != token {
        return Err(failure("state.changed"));
    }
    Ok(original.allowed_changes())
}

pub fn revise_pending(token: &str, source: Option<AptSource>, user: Option<&str>) -> Result<Job> {
    crate::diagnostics::trace(
        "recovery",
        || {
            let dir = native::local()?.join("state-v3");
            path_check(&dir.join("task.lock"))?;
            let store = Store::lock(&dir).map_err(storage)?;
            let sid = native::sid()?;
            let changed = || failure("state.changed");
            let original = checked_task(&dir, &sid)?.ok_or_else(changed)?;
            if fingerprint(&original)? != token {
                return Err(changed());
            }
            crate::diagnostics::bind_task(original.started_ns());
            if let Some(user) = user {
                wslctl_engine::validate_new_user(user)
                    .map_err(|msg| error("guest", "account.reserved", msg))?;
            }
            let next = original.revised(source, user).map_err(|_| changed())?;
            let c = Catalog::embedded().map_err(|_| STATE)?;
            valid(&c, &original.target)?;
            install::no_receipt(&dir, &original.target.distro)?;
            let old_user = original.base_user.as_deref().ok_or_else(changed)?;
            wslctl_engine::validate_user_syntax(old_user).map_err(|_| changed())?;
            install::verify(&original)?;
            if user.is_some() {
                let job = resume_job(next, None)?;
                support::resolve_locked(&store, &original, user)?;
                return Ok(job);
            }
            let job = resume_job(next, None)?;
            install::no_receipt(&dir, &original.target.distro)?;
            if Some(identity(&original.target)?) != original.registration {
                return Err(invalid());
            }
            store
                .commit_revision(&original, source, user)
                .map_err(storage)?;
            Ok(job)
        },
        |_, _| ("finish", 0, ""),
    )
}
pub(super) struct WizardContext<'a> {
    pub preferred: Option<&'a str>,
    pub registration: Option<&'a str>,
    pub token: Option<&'a str>,
    pub auto: bool,
    pub registered: bool,
}
pub(super) fn schedule(task: &Task) -> Result<()> {
    if task.reboot_boot_time.is_none() || task.registration.is_some() {
        return Err(STATE);
    }
    let exe = std::env::current_exe().map_err(|_| STATE)?;
    path_check(&exe)?;
    let cmd = ticket::command(exe.to_str().ok_or(STATE)?, &fingerprint(task)?).ok_or(STATE)?;
    register_once(NAME, &cmd)
}
fn register_once(name: &str, cmd: &str) -> Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN_ONCE)
        .map_err(|_| STATE)?;
    match key.get_value::<String, _>(name) {
        Ok(existing) if existing == cmd => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            key.set_value(name, &cmd).map_err(|_| STATE)
        }
        _ => Err(STATE),
    }
}
pub(super) fn clear_if_ours(token: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(cmd) = exe.to_str().and_then(|s| ticket::command(s, token)) else {
        return;
    };
    clear_once(NAME, &cmd)
}
fn clear_once(name: &str, cmd: &str) {
    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        RUN_ONCE,
        winreg::enums::KEY_READ | winreg::enums::KEY_SET_VALUE,
    ) && key.get_value::<String, _>(name).is_ok_and(|v| v == cmd)
    {
        let _ = key.delete_value(name);
    }
}

// Hex encodes a non-secret JSON request as a single argument without quoting paths.
pub fn decode_request(s: &str) -> Result<(String, Job)> {
    crate::diagnostics::trace("elevation", || decode_job(s), |_, _| ("finish", 0, ""))
}
fn decode_job(s: &str) -> Result<(String, Job)> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) || s.len() > 30000 {
        return Err(failure("elevation.request"));
    }
    let bytes = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| failure("elevation.request"))?;
    serde_json::from_slice(&bytes).map_err(|_| failure("elevation.request"))
}
pub fn run(job: Job, caller: Option<String>) -> Result<Outcome> {
    let op = if job.update {
        "update"
    } else if job.configure {
        "configure"
    } else if job.resume.is_some() {
        "resume"
    } else {
        "install"
    };
    crate::diagnostics::trace(
        op,
        || {
            run_job(job, caller).map_err(|mut e| {
                if e.code == 130 && native::stopped() && matches!(op, "install" | "resume") {
                    e.reason = "windows.paused";
                }
                e
            })
        },
        |j, out| match out {
            Outcome::Reboot(_) => ("finish", 3, "windows.reboot"),
            Outcome::HandedOff => ("handoff", 0, ""),
            Outcome::Done(data) => crate::diagnostics::outcome(j, data),
        },
    )
}
fn run_job(job: Job, caller: Option<String>) -> Result<Outcome> {
    if job.update_fnm && !(job.update && job.configure) {
        return Err(STATE);
    }
    // A platform checkpoint must still prevent new work before requesting UAC.
    if job.resume.is_none() {
        platform::gate()?;
    }
    progress::send(Event::Stage("核对安装计划与 Windows 权限"));
    let c = Catalog::embedded().map_err(|_| STATE)?;
    crate::diagnostics::mark("elevation.check", Some(native::admin() as u64));
    let owner = native::sid()?;
    if caller
        .as_ref()
        .is_some_and(|sid| sid != &owner || !native::admin())
    {
        return Err(failure("elevation.identity"));
    }
    crate::diagnostics::mark("identity.ok", None);
    valid(&c, &job.target)?;
    wslctl_engine::plan(&c, Some(&job.target.distro), job.user.as_deref())
        .map_err(|_| conflict())?;
    if job.resume.is_none()
        && !job.configure
        && let Some(user) = job.user.as_deref()
    {
        wslctl_engine::validate_new_user(user)
            .map_err(|msg| error("guest", "account.reserved", msg))?;
    }
    if job.user.is_some() {
        guest::available()?
    }
    if job.resume.is_none()
        && (!job.software.valid_choices()
            || !job.software.deferred.is_empty()
            || !job.software.rechecked.is_empty()
            || !job.software.offline.is_empty()
            || !job.software.cached_packages.is_empty()
            || !job.software.baseline.is_empty()
            || job.software.pending
            || job.software.ohmyzsh.is_some())
    {
        return Err(failure("software.selection"));
    }
    crate::diagnostics::mark("state.read", None);
    if let Some(token) = job.resume.as_deref() {
        progress::send(Event::Stage("核对续装任务、程序版本与重启记录"));
        let saved = pending(None)?.ok_or_else(|| failure("state.changed"))?;
        if saved.resume.as_deref() != Some(token)
            || saved.target != job.target
            || saved.user != job.user
        {
            return Err(failure("state.changed"));
        }
    } else if pending_task()?.is_some() {
        return Err(failure("state.pending"));
    }
    if job.software.selection.has("git") && job.resume.is_none() && !job.configure {
        guest::decode(&job.software)?;
    }
    let mut context = WizardContext {
        preferred: job.preferred.as_deref(),
        registration: job.registration.as_deref(),
        token: job.resume.as_deref(),
        auto: job.auto,
        registered: false,
    };
    if job.configure {
        if job.resume.is_some() || job.registration.is_none() {
            return Err(STATE);
        }
        return execute_bound(
            &c,
            if job.update_fnm {
                "update-fnm"
            } else if job.update {
                "update"
            } else {
                "configure"
            },
            Some(job.target),
            caller.as_deref(),
            job.user.as_deref(),
            job.software,
            Invocation::Wizard(&mut context),
        )
        .map(Outcome::Done);
    }
    if !native::admin() {
        crate::diagnostics::mark("elevation.request", None);
        let bytes = serde_json::to_vec(&(owner, job)).map_err(|_| failure("elevation.request"))?;
        let arg = bytes.iter().fold(String::new(), |mut s, b| {
            use std::fmt::Write;
            let _ = write!(s, "{b:02x}");
            s
        });
        if arg.len() > 30000 {
            return Err(failure("elevation.request"));
        }
        progress::send(Event::Stage("等待管理员授权，请查看 UAC 提示"));
        return match native::launch_wizard(&format!("--wizard-admin {arg}")).map_err(|e| {
            if e.code == 130 {
                e
            } else {
                failure("elevation.request")
            }
        })? {
            0 => Ok(Outcome::HandedOff),
            _ => Err(Failure {
                stage: "host",
                reason: "windows.cancelled",
                message: "已取消管理员授权，未开始部署",
                code: 130,
            }),
        };
    }
    let (mode, target) = if job.resume.is_some() {
        ("resume", None)
    } else {
        ("install", Some(job.target))
    };
    match execute_bound(
        &c,
        mode,
        target,
        caller.as_deref(),
        job.user.as_deref(),
        if mode == "resume" {
            Software::default()
        } else {
            job.software
        },
        Invocation::Wizard(&mut context),
    ) {
        Err(e) if e.code == 3 => Ok(Outcome::Reboot(context.registered)),
        Err(e) => Err(e),
        Ok(v) => Ok(Outcome::Done(v)),
    }
}

/// Explicit user action only. Do not pass an elevated Windows token to an interactive session.
pub fn open_terminal(task: &Task) -> Result<()> {
    platform::gate()?;
    if native::admin() || task.phase != Phase::Complete {
        return Err(invalid());
    }
    let guid = identity(&task.target)?;
    if Some(&guid) != task.registration.as_ref() {
        return Err(invalid());
    }
    Command::new(native::system()?.join("wsl.exe"))
        .args(["--distribution-id", &guid, "--cd", "~"])
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|_| invalid())
}

pub fn settings(name: &str) -> Result<(Task, Option<String>)> {
    let c = Catalog::embedded().map_err(|_| STATE)?;
    wslctl_engine::plan(&c, Some(name), None).map_err(|_| invalid())?;
    let dir = native::local()?.join("state-v3");
    let record = dir.join(format!("instance-{name}.json"));
    let restored = dir.join(format!("restored-{name}.json"));
    path_check(&record)?;
    path_check(&restored)?;
    if restored
        .try_exists()
        .map_err(|e| recovery::io_error(e, "state.read"))?
    {
        return Err(invalid());
    }
    let owner = native::sid()?;
    let (task, upgrade) = match Store::read(&record, &owner) {
        Ok(Some(t)) => (t, None),
        Err(wslctl_storage::Error::Conflict) => Store::upgrade_preview(&record, &owner)
            .map(|(task, old)| (task, Some(old)))
            .map_err(|e| match e {
                wslctl_storage::Error::Conflict => error(
                    "state",
                    "agent.ineligible",
                    "仅可升级本账号已配置的兼容 wslctl 实例。请核对账号和版本。",
                ),
                other => storage(other),
            })?,
        Ok(None) => return Err(invalid()),
        Err(e) => return Err(storage(e)),
    };
    valid(&c, &task.target)?;
    if task.phase != Phase::Complete
        || task.target.distro != name
        || task.registration.as_deref() != Some(identity(&task.target)?.as_str())
    {
        return Err(invalid());
    }
    Ok((task, upgrade))
}

/// Upgrade only the agent. Never run Prepare, Finish or a system upgrade.
pub fn upgrade_agent(name: &str, expected: Option<&str>) -> Result<Value> {
    crate::diagnostics::trace(
        "upgrade-agent",
        || {
            let dir = native::local()?.join("state-v3");
            path_check(&dir.join("task.lock"))?;
            let store = Store::lock(&dir).map_err(storage)?;
            if checked_task(&dir, &native::sid()?)?.is_some() {
                return Err(failure("state.pending"));
            }
            let (mut task, upgrade) = settings(name)?;
            if expected.is_some_and(|id| task.registration.as_deref() != Some(id)) {
                return Err(invalid());
            }
            if upgrade.is_none() {
                return Err(error(
                    "state",
                    "agent.ineligible",
                    "该实例无需升级，或尚未配置日常账号。",
                ));
            }
            let c = Catalog::embedded().map_err(|_| STATE)?;
            let user = task.base_user.clone().ok_or_else(invalid)?;
            wslctl_engine::plan(&c, Some(name), Some(&user)).map_err(|_| invalid())?;
            let mut host = Windows {
                catalog: &c,
                store: None,
                wizard: true,
            };
            manager::ensure_managed(&task)?;
            task.version_id = Some(host.verify(&task)?.version_id);
            store.probe().map_err(storage)?;
            guest::install_for_check(&task, &user)?;
            let result = guest::base(&c, &mut task, &user, "check", None, None)?;
            let (latest, still_old) = settings(name)?;
            if still_old != upgrade || latest.registration != task.registration {
                return Err(invalid());
            }
            store.commit_upgrade(&task).map_err(storage)?;
            Ok(result)
        },
        crate::diagnostics::outcome,
    )
}

// The reminder is independent of the installation task and never schedules login work.
const REMINDERS: &str = r"Software\wslctl";
const PURGE_BOOT: &str = "PurgeRestartBoot";
pub(super) fn save_purge_restart() -> Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(REMINDERS)
        .map_err(|_| STATE)?;
    key.set_value(PURGE_BOOT, &native::boot())
        .map_err(|_| STATE)
}
pub fn purge_waiting() -> bool {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REMINDERS) else {
        return false;
    };
    let Ok(saved) = key.get_value::<u64, _>(PURGE_BOOT) else {
        return false;
    };
    if ticket::same_boot(saved, native::boot()) {
        return true;
    }
    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        REMINDERS,
        winreg::enums::KEY_READ | winreg::enums::KEY_SET_VALUE,
    ) && key.get_value::<u64, _>(PURGE_BOOT).ok() == Some(saved)
    {
        let _ = key.delete_value(PURGE_BOOT);
    }
    false
}

// Return the actual RunOnce registration status only for a same-boot installation.
pub fn waiting_install(token: &str) -> Result<Option<bool>> {
    let t = pending_task()?.ok_or(STATE)?;
    if !ticket::awaiting_restart(&t, native::boot()) {
        return Ok(None);
    }
    if fingerprint(&t)? != token {
        return Err(STATE);
    }
    let expected = std::env::current_exe()
        .ok()
        .and_then(|p| ticket::command(p.to_str()?, token));
    let registered = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_ONCE)
        .and_then(|key| key.get_value::<String, _>(NAME))
        .ok();
    Ok(Some(expected.is_some() && registered == expected))
}

pub fn restart_windows() -> Result<()> {
    let dir = native::local()?.join("state-v3");
    path_check(&dir.join("task.lock"))?;
    let _guard = Store::lock(&dir).map_err(|_| {
        error(
            "state",
            "management.busy",
            "其他任务正在运行，请等待任务结束后重试。",
        )
    })?;
    ticket::request_restart(|program, args| Ok(super::run(program, args, 15)?.code))
}

pub fn set_window_icons(hwnd: Option<isize>) -> bool {
    let success = hwnd.is_some_and(native::window_icons);
    crate::diagnostics::WINDOW_ICONS.store(
        if success { 1 } else { 2 },
        std::sync::atomic::Ordering::Relaxed,
    );
    success
}
pub fn open_report(archive: &str) -> Result<()> {
    let path = Path::new(archive);
    let dir = path.parent().ok_or(STATE)?;
    let root = native::local()?
        .join("reports")
        .join(env!("CARGO_PKG_VERSION"));
    if dir.parent() != Some(root.as_path())
        || path.file_name().and_then(|n| n.to_str()) != Some("diagnostics.zip")
    {
        return Err(STATE);
    }
    path_check(path)?;
    if !path.is_file() {
        return Err(STATE);
    }
    native::open_folder(dir)
}

pub fn pause() {
    native::set_stop(true)
}
pub fn reset_pause() {
    native::set_stop(false)
}

pub fn saved_step(token: &str) -> Result<&'static str> {
    let task = pending_task()?.ok_or_else(|| failure("state.changed"))?;
    if fingerprint(&task)? != token {
        return Err(STATE);
    }
    Ok(step(&task))
}
fn step(task: &Task) -> &'static str {
    use wslctl_storage::{GuestStep, RuntimeUpdate};
    if let Some(stage) = task.runtime_update {
        return match stage {
            RuntimeUpdate::Required => "先运行 wsl.exe --update，再查询发行版",
            RuntimeUpdate::Retry => "重试 WSL 平台更新并核验版本",
            RuntimeUpdate::Verify => "重启后核对 WSL 更新结果",
        };
    }
    match task.guest_step {
        Some(GuestStep::Prepare) => "创建并核验 Debian 日常账号",
        Some(GuestStep::Base) => "已保存日常账号，继续基础软件和 systemd",
        Some(GuestStep::Configure) => "配置所选软件",
        Some(GuestStep::Check) => "核验已安装的软件",
        None => match task.phase {
            Phase::Features => "检查或启用 Windows 功能",
            Phase::Runtime => "核对并安装 WSL 运行时",
            Phase::Import => "通过 WSL 下载并安装 Debian",
            Phase::Inspect => "已保存注册信息，待识别 Debian 版本",
            Phase::Verify => "核对已安装的 Debian 实例",
            Phase::Complete => "保存安装结果",
        },
    }
}
pub fn recovery_job(s: &Status) -> Result<Option<(Job, &'static str)>> {
    if !s.resumable() {
        return Ok(None);
    }
    let t = s.task.as_ref().ok_or_else(|| failure("state.changed"))?;
    Ok(Some((resume_job(t.clone(), None)?, step(t))))
}

fn run_once(task: Option<&Task>, clear: bool) -> &'static str {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        RUN_ONCE,
        winreg::enums::KEY_READ
            | if clear {
                winreg::enums::KEY_SET_VALUE
            } else {
                0
            },
    ) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return "absent",
        _ => return "unknown",
    };
    let cmd = match key.get_value::<String, _>(NAME) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return "absent",
        _ => return "unknown",
    };
    let expected = task.and_then(|t| {
        ticket::command(
            std::env::current_exe().ok()?.to_str()?,
            &fingerprint(t).ok()?,
        )
    });
    if expected.as_ref() != Some(&cmd) {
        return "preserved";
    }
    if !clear {
        return "matched";
    }
    if key.delete_value(NAME).is_ok() {
        "cleared"
    } else {
        "preserved"
    }
}
pub fn inspect_progress() -> Result<Status> {
    let dir = native::local()?.join("state-v3");
    path_check(&dir.join("pending.json"))?;
    path_check(&dir.join("task.lock"))?;
    let mut state = recovery::inspect(&dir, &native::sid()?, true)?;
    state.run_once = run_once(state.task.as_ref(), false);
    if let Some(t) = &state.task {
        if valid(&Catalog::embedded().map_err(|_| STATE)?, &t.target).is_ok() {
            state.instance = registration(&t.target.distro).ok().map(|r| r.is_some());
            state.directory = Path::new(&t.target.location).try_exists().ok();
        } else if state.resumable() {
            state.code = "state.corrupted"
        }
    }
    Ok(state)
}
pub fn reset_progress(token: &str) -> Result<&'static str> {
    crate::diagnostics::trace(
        "recovery",
        || {
            let (state, _guard) =
                recovery::quarantine(&native::local()?, &native::sid()?, token, path_check)?;
            Ok(run_once(state.task.as_ref(), true))
        },
        |_, _| ("finish", 0, ""),
    )
}
pub fn discard(token: &str) -> Result<&'static str> {
    let state = inspect_progress()?;
    if !state.resumable() || fingerprint(state.task.as_ref().ok_or(STATE)?)? != token {
        return Err(failure("state.changed"));
    }
    reset_progress(&state.token)
}
