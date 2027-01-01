use super::*;
use wslctl_engine::AptSource;

pub(super) fn choice(source: AptSource) -> i32 {
    source.choice()
}
pub(super) fn source(index: i32, existing: bool) -> Result<AptSource> {
    if index == AptSource::Keep.choice() && existing {
        return Ok(AptSource::Keep);
    }
    AptSource::ONLINE
        .get(index as usize)
        .copied()
        .ok_or_else(|| crate::bad("请重新选择 APT 软件源"))
}
pub(super) fn clear(ui: &Wizard) {
    ui.set_can_migrate(false);
    ui.set_keep_migration_source(false);
    ui.set_can_switch_source(false);
    ui.set_can_rename(false);
}
pub(super) fn set_migration_source(ui: &Wizard, status: &wizard::Status) {
    let saved = wizard::migration_source(status).filter(|_| ui.get_can_migrate());
    ui.set_keep_migration_source(saved.is_some());
    if let Some(source) = saved {
        ui.set_new_source(choice(source));
    }
}
thread_local! {
    static CHECK:std::cell::RefCell<Option<wslctl_windows::network::ProbeGuard>>=const {std::cell::RefCell::new(None)};
}
pub(super) fn begin(ui: &Wizard) -> wslctl_windows::network::ProbeGuard {
    ui.set_scanning(true);
    register(ui)
}
pub(super) fn register(ui: &Wizard) -> wslctl_windows::network::ProbeGuard {
    let guard = wslctl_windows::network::ProbeGuard::default();
    if let Some(old) = CHECK.replace(Some(guard.clone())) {
        old.cancel();
    }
    ui.set_can_cancel_probe(true);
    guard
}
pub(super) fn finish(ui: &Wizard) {
    if let Some(guard) = CHECK.take() {
        guard.cancel();
    }
    ui.set_can_cancel_probe(false);
    ui.set_scanning(false);
}
pub(super) fn connect(ui: &Wizard, selected: software::Draft) {
    let weak = ui.as_weak();
    ui.on_cancel_probe(move || {
        if let Some(ui) = weak.upgrade() {
            finish(&ui);
            if ui.get_querying() {
                ui.set_probe_generation(ui.get_probe_generation().wrapping_add(1));
                ui.set_querying(false);
                if ui.get_platform_state() == PlatformState::Checking {
                    ui.set_platform_state(PlatformState::Unavailable);
                }
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_network_probe(move || {
        let Some(ui) = weak.upgrade() else { return };
        if !matches!(ui.get_page(), 2 | 6 | 12)
            || ui.get_scanning()
            || ui.get_busy()
            || ui.get_exporting()
        {
            return;
        }
        if ui.get_page() != 12 {
            ui.set_return_page(ui.get_page());
        }
        let from_draft = ui.get_return_page() == 6 && ui.get_install_draft();
        let from_plan = ui.get_return_page() == 2 && ui.get_setup() == 3;
        let context = if (from_draft || from_plan) && !ui.get_resuming() {
            let configure = ui.get_configuring();
            if ui.get_minimal() && !configure {
                Some((None, wslctl_engine::Selection::default(), false))
            } else {
                source(ui.get_source_choice(), configure)
                    .ok()
                    .map(|source| (Some(source), selected.borrow().additions(), configure))
            }
        } else {
            None
        };
        ui.set_page(12);
        ui.set_network_report("".into());
        ui.invoke_reset_clock();
        let guard = begin(&ui);
        let weak = ui.as_weak();
        thread::spawn(move || {
            let report = guard.run(|| match context {
                Some((source, selection, configure)) => {
                    wslctl_windows::network::probe_for(source, selection, configure)
                }
                None => wslctl_windows::network::probe(),
            });
            let output = match report {
                Ok(v) => v["checks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let status = match c["status"].as_str() {
                            Some("ok") => "可达",
                            Some("failed") => "失败",
                            _ => "未证实",
                        };
                        format!(
                            "【{status}】 {}\n    {}",
                            c["label"].as_str().unwrap_or_default(),
                            c["detail"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                Err(e) => format!("{} · {}", e.reason, e.message),
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if guard.cancelled() {
                    return;
                }
                ui.set_network_report(output.into());
                finish(&ui);
            });
        });
    });
    let weak = ui.as_weak();
    ui.on_confirm_repair(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_page() != 13 || ui.get_busy() || ui.get_scanning() || ui.get_exporting() {
            return;
        }
        let migrate = ui.get_can_migrate() && ui.get_return_page() == 9;
        let token = if migrate {
            ui.get_recovery_token()
        } else {
            ui.get_saved_token()
        }
        .to_string();
        if token.is_empty() || (!migrate && ui.get_return_page() != 2) {
            return;
        }
        let rename = ui.get_can_rename() && !migrate;
        if !migrate && !rename && !ui.get_can_switch_source() {
            return;
        }
        let name = ui.get_new_user().to_string();
        if rename && let Err(e) = wslctl_engine::validate_new_user(&name) {
            ui.set_repair_error(e.into());
            return;
        }
        let source = if rename || migrate && ui.get_keep_migration_source() {
            AptSource::Keep
        } else {
            let Ok(source) = source(ui.get_new_source(), false) else {
                ui.set_repair_error("请重新选择 APT 软件源".into());
                return;
            };
            source
        };
        ui.set_scanning(true);
        let weak = ui.as_weak();
        thread::spawn(move || {
            let r = if migrate {
                wizard::migrate_pending(&token, source)
            } else if rename {
                wizard::revise_pending(&token, None, Some(&name))
            } else {
                wizard::revise_pending(&token, Some(source), None)
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_scanning(false);
                match r {
                    Ok(mut job) => {
                        clear(&ui);
                        ui.set_user(job.user.clone().unwrap_or_default().into());
                        ui.set_minimal(job.user.is_none());
                        ui.set_distro(job.target.distro.as_str().into());
                        ui.set_location(job.target.location.as_str().into());
                        ui.set_configuring(false);
                        ui.set_setup(0);
                        ui.set_resuming(true);
                        ui.set_recovery_blocked(true);
                        if let Some(token) = job.resume.as_deref() {
                            pause::remember(&ui, token);
                        }
                        ui.set_source_choice(choice(job.software.apt_source));
                        if migrate {
                            ui.set_auto(false);
                            ui.set_page(0);
                            message(
                                &ui,
                                "已备份并迁移原任务。请核对目标和账号，再点击继续安装。",
                                false,
                            );
                        } else {
                            job.auto = ui.get_auto();
                            launch(&ui, job, None);
                        }
                    }
                    Err(e) => ui.set_repair_error(format!("{} · {}", e.message, e.reason).into()),
                }
            });
        });
    });
}
