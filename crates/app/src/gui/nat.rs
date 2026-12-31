use super::Wizard;
use slint::ComponentHandle;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use wslctl_windows::{Result, nat};

pub(super) fn display(ui: &Wizard, result: Result<nat::Status>) {
    ui.set_nat_busy(false);
    match result {
        Ok(status) => {
            ui.set_nat_state(status.state.into());
            ui.set_nat_recommended(status.recommended.into());
            ui.set_nat_candidate(status.candidate.unwrap_or_default().into());
            ui.set_nat_candidate_id(status.candidate_id.unwrap_or_default().into());
            ui.set_nat_configured(status.configured.into());
            ui.set_nat_actual(status.actual.unwrap_or_default().into());
            ui.set_nat_error("".into());
        }
        Err(e) => {
            ui.set_nat_state("unknown".into());
            ui.set_nat_recommended("".into());
            ui.set_nat_candidate("".into());
            ui.set_nat_candidate_id("".into());
            ui.set_nat_actual("".into());
            ui.set_nat_configured("".into());
            ui.set_nat_error(format!("{}  [{}]", e.message, e.reason).into());
        }
    }
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    let pending = Arc::new(AtomicBool::new(false));
    ui.on_nat_action(move |op| {
        let Some(ui) = weak.upgrade() else { return };
        if op == "close" {
            ui.set_panel("".into());
            return;
        }
        if ui.get_nat_busy() {
            if op == "detect" {
                // An instance changed state while an older probe was in flight.
                pending.store(true, Ordering::Relaxed);
            }
            return;
        }
        if op == "open" {
            ui.set_panel("nat".into());
            return;
        }
        let name = ui.get_nat_candidate().to_string();
        let id = ui.get_nat_candidate_id().to_string();
        ui.set_nat_busy(true);
        let weak = ui.as_weak();
        let pending = pending.clone();
        thread::spawn(move || {
            let result = if let Some(choice) = op.strip_prefix("apply:") {
                nat::switch_mode(choice)
            } else {
                match op.as_str() {
                    "verify" => nat::verify_candidate(&name, &id),
                    "refresh" => nat::recheck(),
                    _ => nat::detect(),
                }
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let rerun = pending.swap(false, Ordering::Relaxed);
                if rerun && op == "detect" {
                    ui.set_nat_busy(false);
                } else {
                    display(&ui, result);
                }
                if op == "verify" && ui.get_page() == 3 && !ui.get_busy() {
                    ui.invoke_manage("refresh".into());
                } else if rerun {
                    ui.invoke_nat_action("detect".into());
                }
            });
        });
    });
}
