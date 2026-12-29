use super::*;

pub(super) fn remember(ui: &Wizard, token: &str) {
    if let Ok(step) = wizard::saved_step(token) {
        ui.set_saved_token(token.into());
        ui.set_saved_step(step.into());
        ui.set_resuming(true);
    }
}
pub(super) fn request(ui: &Wizard) {
    if ui.get_page() == 1 && ui.get_can_pause() && !ui.get_pausing() {
        ui.set_pausing(true);
        wizard::pause();
        ui.invoke_poll();
    }
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_pause_install(move || {
        if let Some(ui) = weak.upgrade() {
            request(&ui)
        }
    });
    let weak = ui.as_weak();
    ui.on_continue_progress(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_page() != 2
            || ui.get_review_required()
            || ui.get_busy()
            || ui.get_exporting()
            || ui.get_discard_modal()
            || ui.get_reboot()
            || ui.get_saved_token().is_empty()
        {
            return;
        }
        match wizard::pending(None) {
            Ok(Some(mut job)) if job.resume.as_deref() == Some(ui.get_saved_token().as_str()) => {
                job.auto = ui.get_auto();
                launch(&ui, job, None);
            }
            _ => ui.set_detail("进度已更改或不可用，请重新打开程序核对。".into()),
        }
    });
    let weak = ui.as_weak();
    ui.on_discard_progress(move || {
        let Some(ui) = weak.upgrade() else { return };
        if !matches!(ui.get_page(), 0 | 2 | 9)
            || !ui.get_discard_modal()
            || ui.get_restart_modal()
            || ui.get_restarting()
            || ui.get_busy()
            || ui.get_scanning()
        {
            return;
        }
        ui.set_discard_modal(false);
        recovery::reset(&ui);
    });
}
