use super::*;

pub(super) const PURGE: &str =
    "卸载操作更改了 Windows 系统组件，需要重启才能生效。重启后请核对卸载结果。";

pub(super) fn install(ui: &Wizard, registered: bool, auto: bool, prompt: bool) {
    let hint = if registered {
        "安装进度已保存。请保留程序在原位置。重启登录原账号并确认管理员授权后，程序将先更新或核验 WSL，再查询 Debian 发行版。"
    } else if auto {
        "安装进度已保存，但自动续装登记失败。重启后请用原账号打开同一程序，选择「继续安装」。"
    } else {
        "安装进度已保存。重启后请用原账号打开同一程序，选择「继续安装」。"
    };
    ui.set_page(2);
    ui.set_reboot(true);
    ui.set_problem(false);
    ui.set_completed(false);
    ui.set_headline("等待重启 Windows".into());
    ui.set_detail(hint.into());
    ui.set_status(
        if registered {
            "已登记登录后自动续装"
        } else {
            "等待手动续装"
        }
        .into(),
    );
    log(ui, "等待重启 Windows");
    show(ui, hint, prompt);
}

pub(super) fn show(ui: &Wizard, hint: &str, prompt: bool) {
    ui.set_restart_hint(hint.into());
    ui.set_restart_error("".into());
    ui.set_restart_modal(prompt);
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_restart_windows(move || {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_restart_modal()
            || ui.get_restart_hint().is_empty()
            || ui.get_restarting()
            || ui.get_busy()
            || ui.get_scanning()
            || ui.get_page() == 1
        {
            return;
        }
        ui.set_restarting(true);
        ui.set_restart_error("".into());
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = wizard::restart_windows();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if let Err(e) = result {
                    ui.set_restarting(false);
                    ui.set_restart_error(e.message.into());
                    return;
                }
                // Submission is not proof of a new boot. Windows can still cancel shutdown.
                ui.set_restart_sent(true);
                ui.set_restart_modal(false);
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_secs(10), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_restart_sent(false);
                        ui.set_restarting(false);
                    }
                });
            });
        });
    });
}
