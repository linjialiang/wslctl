use super::*;

fn exists(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "存在",
        Some(false) => "不存在",
        None => "未知",
    }
}
pub(super) fn clear(ui: &Wizard) {
    ui.set_pending_remove(false);
    ui.set_guest_name("".into());
    ui.set_guest_id("".into());

    repair::clear(ui);
    ui.set_saved_token("".into());
    ui.set_saved_step("".into());
    ui.set_resuming(false);
    ui.set_recovery_token("".into());
    ui.set_recovery_blocked(true);
}
fn problem(ui: &Wizard, e: wslctl_windows::Failure) {
    clear(ui);
    ui.set_page(9);
    ui.set_recovery_title(format!("安装进度检查  ·  {}", e.reason).into());
    ui.set_recovery_detail(e.message.into());
    ui.set_recovery_info(
        format!(
            "当前版本  {}\n请排除上述问题后重新检测。",
            env!("CARGO_PKG_VERSION")
        )
        .into(),
    );
}
pub(super) fn show(ui: &Wizard) {
    clear(ui);
    ui.set_page(9);
    ui.set_scanning(true);
    ui.set_recovery_title("正在检查本机进度…".into());
    ui.set_recovery_detail("".into());
    ui.set_recovery_info("".into());
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = wizard::inspect_progress().and_then(|s| {
            let job = wizard::recovery_job(&s)?;
            let migrate = s.code == "state.version"
                && s.resettable()
                && wizard::migration_available(&s.token);
            let registered = if migrate || s.resumable() {
                wizard::registered_progress(&s.token).ok()
            } else {
                None
            };
            Ok((s, job, migrate, registered))
        });
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_scanning(false);
            match result {
                Err(e) => problem(&ui, e),
                Ok((status, job, migrate, registered)) => {
                    if let Some((target, id)) = registered {
                        ui.set_guest_name(target.distro.into());
                        ui.set_guest_id(id.into());
                    }
                    ui.set_can_migrate(migrate);
                    display(&ui, status, job)
                }
            }
        });
    });
}
fn display(ui: &Wizard, s: wizard::Status, job: Option<(Job, &str)>) {
    repair::set_migration_source(ui, &s);
    ui.set_recovery_blocked(s.code != "state.idle");
    if let Some((job, step)) = job
        && let Some(token) = job.resume
    {
        ui.set_source_choice(repair::choice(job.software.apt_source));
        ui.set_distro(job.target.distro.into());
        ui.set_location(job.target.location.into());
        ui.set_minimal(job.user.is_none());
        ui.set_user(job.user.unwrap_or_default().into());
        ui.set_install_draft(false);
        ui.set_configuring(false);
        ui.set_saved_token(token.into());
        ui.set_saved_step(step.into());
        ui.set_resuming(true);
    }
    let once = match s.run_once {
        "absent" => "未登记",
        "matched" => "匹配",
        "preserved" => "不匹配，保留",
        _ => "未知",
    };
    ui.set_recovery_title(format!("安装进度检查  ·  {}", s.code).into());
    ui.set_recovery_detail(if ui.get_can_migrate() {
        "可备份并迁移此任务。已注册的实例请先检查账号和包管理状态。请保留实例与原记录。".into()
    } else {
        format!("{}\n{}", s.message(), ui.get_saved_step()).into()
    });
    let versions = format!(
        "当前版本  {}     记录版本  {}",
        env!("CARGO_PKG_VERSION"),
        s.saved_version.as_deref().unwrap_or("未知")
    );
    let target = format!(
        "同名实例  {}     目标目录  {}",
        exists(s.instance),
        exists(s.directory)
    );
    ui.set_recovery_info(format!("{versions}\n{target}\n任务锁  空闲     自动续装  {once}").into());
    if s.resettable() {
        ui.set_recovery_token(s.token.into());
    }
}
pub(super) fn reset(ui: &Wizard) {
    let recovery = ui.get_page() == 9;
    let token = if recovery {
        ui.get_recovery_token()
    } else {
        ui.get_saved_token()
    }
    .to_string();
    if token.is_empty() {
        return;
    }
    ui.set_scanning(true);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = if recovery {
            wizard::reset_progress(&token)
        } else {
            wizard::discard(&token)
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_scanning(false);
            let once = match result {
                Ok(v) => v,
                Err(e) => return problem(&ui, e),
            };
            clear(&ui);
            ui.set_recovery_blocked(false);
            if ui.get_restart_hint() != restart::PURGE {
                ui.set_restart_hint("".into());
            }
            ui.set_reboot(false);
            ui.set_problem(false);
            ui.set_setup(0);
            ui.set_configuring(false);
            ui.set_install_draft(false);
            ui.set_snapshot("".into());
            ui.set_selected("".into());
            ui.set_checked_count(0);
            ui.set_page(9);
            ui.set_recovery_title("已重置安装进度".into());
            ui.set_recovery_detail("原进度已隔离，未卸载任何实例。可立即开始新安装。".into());
            ui.set_recovery_info(
                match once {
                    "cleared" => "已清除匹配的自动续装项。",
                    "absent" => "未发现自动续装项。",
                    _ => "无法确认或清除自动续装项，请在下次登录时核对提示。",
                }
                .into(),
            );
        });
    });
}
