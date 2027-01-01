//! The standalone checkpoint is separate from Debian pending.json. Never
//! consume either its update requirement or its RunOnce entry on a probe.
use super::*;
use ticket::PlatformTicket;
use wslctl_storage::RuntimeUpdate;
const CHECKPOINT: &str = "PlatformRestartV2";
const LEGACY: &str = "PlatformRestartV1";
const LOGIN: &str = "wslctl-Platform-v2";

fn executable() -> Result<(String, [u8; 32])> {
    let path = std::env::current_exe().map_err(|_| STATE)?;
    path_check(&path)?;
    let data = executable_hash(&path).map_err(|_| STATE)?;
    Ok((
        path.into_os_string().into_string().map_err(|_| STATE)?,
        data,
    ))
}

fn read(name: &str) -> Result<Option<String>> {
    match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(REMINDERS)
        .and_then(|k| k.get_value::<String, _>(name))
    {
        Ok(data) if data.len() <= 1024 => Ok(Some(data)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(STATE),
    }
}

fn current() -> Result<Option<PlatformTicket>> {
    read(CHECKPOINT)?
        .map(|data| serde_json::from_str(&data).map_err(|_| STATE))
        .transpose()
}

// The previous version only consented to a read-only probe. Retain its
// restart barrier, but never issue a privileged continuation for that token.
fn legacy_boot() -> Result<Option<u64>> {
    read(LEGACY)?
        .map(|data| {
            serde_json::from_str::<Value>(&data)
                .ok()
                .and_then(|v| v["boot"].as_u64())
                .ok_or(STATE)
        })
        .transpose()
}

pub(crate) fn pending() -> Result<Option<RuntimeUpdate>> {
    let (boot, update) = if let Some(t) = current()? {
        (t.boot, t.update)
    } else if let Some(boot) = legacy_boot()? {
        (boot, RuntimeUpdate::Required)
    } else {
        return Ok(None);
    };
    if update != RuntimeUpdate::Retry && ticket::same_boot(boot, native::boot()) {
        return Err(crate::runtime::RESTART);
    }
    Ok(Some(update))
}

pub(crate) fn gate() -> Result<()> {
    if pending()?.is_some() {
        return Err(crate::runtime::UPDATE_REQUIRED);
    }
    // Protect the pre-install WSL probes in doctor, diagnostics and the
    // instance list as well as the normal installation page.
    if let Ok(Some(t)) = pending_task()
        && t.registration.is_none()
        && (t.runtime_update.is_some() || t.reboot_boot_time.is_some())
    {
        return Err(if ticket::awaiting_restart(&t, native::boot()) {
            crate::runtime::RESTART
        } else {
            crate::runtime::UPDATE_REQUIRED
        });
    }
    Ok(())
}

fn clear_login(t: &PlatformTicket, path: &str) {
    if let Some(cmd) = t.command(path) {
        clear_once(LOGIN, &cmd);
    }
}

/// Called only with the account's Store lock. Write the replacement first.
/// If RunOnce fails, the persisted checkpoint can still be resumed manually.
pub(crate) fn save(features: bool, auto: bool, update: RuntimeUpdate) -> Result<bool> {
    let old = current()?;
    let (path, data) = executable()?;
    let t = PlatformTicket::new(
        native::boot(),
        features,
        auto,
        update,
        &native::sid()?,
        &path,
        (
            &data,
            crate::offline::available()
                && (features
                    || matches!(crate::runtime::selected(), crate::runtime::Source::Local(_))),
        ),
    );
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(REMINDERS)
        .map_err(|_| STATE)?;
    if current()? != old {
        return Err(STATE);
    }
    key.set_value(CHECKPOINT, &serde_json::to_string(&t).map_err(|_| STATE)?)
        .map_err(|_| STATE)?;
    if let Some(t) = old {
        clear_login(&t, &path);
    }
    Ok(t.command(&path)
        .is_some_and(|cmd| register_once(LOGIN, &cmd).is_ok()))
}

/// A successful version check is the only path that retires a checkpoint.
pub(crate) fn complete() -> Result<()> {
    let current_ticket = current()?;
    let legacy = legacy_boot()?;
    if current_ticket.is_none() && legacy.is_none() {
        return Ok(());
    }
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(REMINDERS, winreg::enums::KEY_SET_VALUE)
        .map_err(|_| STATE)?;
    if legacy.is_some() {
        key.delete_value(LEGACY).map_err(|_| STATE)?;
    }
    if let Some(t) = current_ticket {
        let (path, _) = executable()?;
        if current()?.as_ref() != Some(&t) {
            return Err(STATE);
        }
        key.delete_value(CHECKPOINT).map_err(|_| STATE)?;
        clear_login(&t, &path);
    }
    Ok(())
}

pub struct PlatformResume {
    pub waiting: bool,
    pub offline: bool,
    pub features: bool,
    pub auto: bool,
    pub registered: bool,
    pub update: RuntimeUpdate,
}

pub fn restore_platform(login: Option<&str>) -> Option<PlatformResume> {
    let t = current().ok()??;
    let (path, data) = executable().ok()?;
    if !t.matches(&native::sid().ok()?, &path, &data, login) {
        return None;
    }
    let waiting = t.update != RuntimeUpdate::Retry && ticket::same_boot(t.boot, native::boot());
    let registered = t.command(&path).is_some_and(|cmd| {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(RUN_ONCE)
            .and_then(|key| key.get_value::<String, _>(LOGIN))
            .is_ok_and(|v| v == cmd)
    });
    Some(PlatformResume {
        waiting,
        offline: t.offline,
        features: t.features,
        auto: t.auto,
        registered,
        update: t.update,
    })
}

pub fn request_platform_update(token: &str) -> Result<()> {
    if native::admin()
        || restore_platform(Some(token)).is_none_or(|t| t.waiting)
        || pending_task()?.is_some()
    {
        return Err(STATE);
    }
    // Only the validated 64-hex digest is transported through ShellExecute.
    match native::launch_wizard(&format!("--wizard-update {token}"))? {
        0 => Ok(()),
        _ => Err(Failure {
            stage: "host",
            reason: "windows.cancelled",
            message: "已取消管理员授权，更新进度已保留。可稍后继续更新 WSL。",
            code: 130,
        }),
    }
}
