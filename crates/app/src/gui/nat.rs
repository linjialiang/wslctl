use super::Wizard;
use slint::ComponentHandle;
use std::thread;
use wslctl_windows::{Result, nat};

pub(super) fn display(ui: &Wizard, result: Result<nat::Status>, popup: bool) {
    ui.set_nat_busy(false);
    match result {
        Ok(status) => {
            let locked = status.restricted() && status.state != "platform";
            ui.set_nat_state(status.state.into());
            ui.set_nat_recommended(status.recommended.into());
            ui.set_nat_candidate(status.candidate.unwrap_or_default().into());
            ui.set_nat_configured(status.configured.into());
            ui.set_nat_actual(status.actual.unwrap_or_default().into());
            ui.set_nat_locked(locked);
            ui.set_nat_error("".into());
        }
        Err(e) => {
            ui.set_nat_state("unknown".into());
            ui.set_nat_recommended("".into());
            ui.set_nat_candidate("".into());
            ui.set_nat_actual("".into());
            ui.set_nat_configured("".into());
            ui.set_nat_locked(true);
            ui.set_nat_error(format!("{}  [{}]", e.message, e.reason).into());
        }
    }
    if popup && ui.get_nat_locked() && ui.get_panel().is_empty() {
        ui.set_panel("nat".into());
    }
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_nat_action(move |op| {
        let Some(ui) = weak.upgrade() else { return };
        if op == "close" {
            ui.set_panel("".into());
            return;
        }
        if ui.get_nat_busy() {
            return;
        }
        if op == "open" {
            ui.set_panel("nat".into());
            return;
        }
        let name = ui.get_nat_candidate().to_string();
        ui.set_nat_busy(true);
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = if let Some(choice) = op.strip_prefix("apply:") {
                nat::switch_mode(choice)
            } else {
                match op.as_str() {
                    "verify" if !name.is_empty() => nat::verify(&name),
                    "refresh" => nat::recheck(),
                    _ => nat::detect(),
                }
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                display(&ui, result, op == "blocked");
                if !ui.get_nat_locked() && ui.get_page() == 3 {
                    ui.invoke_manage("refresh".into());
                }
            });
        });
    });
}
