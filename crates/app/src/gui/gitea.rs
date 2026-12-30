//! Keep the initial password outside normal progress, messages and reports.
use super::*;
use zeroize::Zeroizing;

pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_gitea_action(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_gitea_busy() {
            return;
        }
        let distro = ui.get_distro().to_string();
        let registration = ui.get_selected_registration().to_string();
        match action.as_str() {
            "open"
                if ui.get_gitea_installed()
                    && ui.get_panel().is_empty()
                    && !registration.is_empty()
                    && (ui.get_page() == 2 || ui.get_page() == 0 && ui.get_configuring()) =>
            {
                ui.set_gitea_failed(false);
                ui.set_panel("gitea".into());
            }
            "close" if ui.get_panel() == "gitea" => {
                ui.set_gitea_password("".into());
                ui.set_panel("".into());
            }
            "reveal"
                if ui.get_panel() == "gitea"
                    && ui.get_gitea_password().is_empty()
                    && !registration.is_empty() =>
            {
                ui.set_gitea_busy(true);
                ui.set_gitea_failed(false);
                let weak = ui.as_weak();
                thread::spawn(move || {
                    let password =
                        wslctl_windows::gitea_initial_password(&distro, Some(&registration))
                            .ok()
                            .map(Zeroizing::new);
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_gitea_busy(false);
                        if ui.get_panel() == "gitea"
                            && ui.get_distro() == distro.as_str()
                            && ui.get_selected_registration() == registration.as_str()
                        {
                            if let Some(value) = password {
                                ui.set_gitea_password(value.as_str().into());
                            } else {
                                ui.set_gitea_failed(true);
                            }
                        }
                    });
                });
            }
            _ => {}
        }
    });
}
