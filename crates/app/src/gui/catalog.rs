//! Transitions shared with the headless GUI regression tests.
use super::{PlatformState, Wizard};
use slint::{ModelRc, SharedString};
use wslctl_windows::{Result, runtime::Action};

pub(super) fn clear(ui: &Wizard) {
    ui.set_debians(ModelRc::default());
    ui.set_others(ModelRc::default());
    ui.set_online_error("".into());
    ui.set_platform_version("".into());
    ui.set_platform_settings(false);
    if ui.get_library_mode() != 2 {
        ui.set_library_index(-1);
    }
}

pub(super) fn begin(ui: &Wizard) {
    clear(ui);
    ui.set_platform_force(false);
    ui.set_platform_verifying(false);
    ui.set_platform_source(0);
    ui.set_platform_state(PlatformState::Checking);
    ui.set_querying(true);
}

pub(super) fn detected(ui: &Wizard, action: Action) {
    let (state, version) = match action {
        Action::Install => (PlatformState::Missing, None),
        Action::Update(v) => (PlatformState::Outdated, Some(v)),
        Action::Reuse(v) => (PlatformState::Ready, Some(v)),
    };
    if let Some([major, minor, patch]) = version {
        ui.set_platform_version(format!("{major}.{minor}.{patch}").into());
    }
    ui.set_platform_state(state);
}

pub(super) fn finish(ui: &Wizard, result: Result<serde_json::Value>) {
    ui.set_querying(false);
    match result {
        Ok(v) => {
            let names = |key: &str| {
                let rows: Vec<SharedString> = v[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(SharedString::from))
                    .collect();
                ModelRc::from(rows.as_slice())
            };
            ui.set_debians(names("debian"));
            ui.set_others(names("others"));
            if ui.get_library_mode() != 2 {
                ui.set_library_index(0);
            }
        }
        Err(e) => {
            if e.reason == "library.restart" {
                ui.set_platform_state(PlatformState::Restart);
            } else if matches!(
                e.reason,
                "library.update-required" | "windows.wsl-bootstrap" | "windows.wsl-version"
            ) {
                clear(ui);
                ui.set_platform_state(PlatformState::Unavailable);
                ui.set_platform_force(true);
            } else if ui.get_platform_state() == PlatformState::Checking {
                ui.set_platform_state(PlatformState::Unavailable);
            }
            ui.set_online_error(format!("{}  [{}]", e.message, e.reason).into());
        }
    }
}

pub(super) fn restart_hint(features: bool, saved: bool, registered: bool, auto: bool) -> String {
    let stage = if features {
        "Windows 功能等待重启，之后会先更新 WSL 再查询发行版。"
    } else {
        "WSL 平台等待重启，之后将继续更新或核验版本。"
    };
    let resume = if registered {
        "请保留原程序。登录原账号后会自动返回，请确认管理员授权。"
    } else if !saved || auto {
        "未能登记自动返回。重启后用原账号打开「安装实例」继续。"
    } else {
        "重启后请用原账号打开同一程序继续。"
    };
    format!("{stage}{resume}")
}
