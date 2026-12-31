use super::Wizard;
use wslctl_windows::{Result, paths::Paths, preferences::Settings};
pub(super) fn show(ui: &Wizard, defaults: bool) {
    match if defaults {
        Paths::defaults()
    } else {
        Paths::load()
    } {
        Ok(paths) => {
            ui.set_install_preference(paths.install.into());
            ui.set_backup_preference(paths.backup.into());
        }
        Err(e) => {
            ui.set_install_preference("".into());
            ui.set_backup_preference("".into());
            ui.set_network_message(e.message.into())
        }
    }
}
pub(super) fn save(ui: &Wizard, prefs: &Settings) -> Result<()> {
    let paths = Paths {
        install: ui.get_install_preference().to_string(),
        backup: ui.get_backup_preference().to_string(),
    };
    let prior = Paths::load().ok();
    paths.save(prefs)?;
    // Change live defaults only after both writes succeeded. A running setup
    // and a manually selected one-off location keep their original target.
    if !ui.get_resuming()
        && !ui.get_install_draft()
        && ui.get_library_mode() != 2
        && (ui.get_library_root().is_empty()
            || prior.is_some_and(|p| p.install.eq_ignore_ascii_case(&ui.get_library_root())))
    {
        ui.set_library_root(paths.install.into());
    }
    ui.set_backup_root(paths.backup.into());
    Ok(())
}

fn selected(ui: &Wizard, backup: bool, choice: Result<Option<String>>) {
    match choice {
        Ok(Some(path)) => {
            if backup {
                ui.set_backup_preference(path.into());
            } else {
                ui.set_install_preference(path.into());
            }
            ui.set_network_message("".into());
        }
        Ok(None) => (),
        Err(e) => ui.set_network_message(e.message.into()),
    }
}

#[cfg(windows)]
pub(super) fn connect(ui: &Wizard) {
    use slint::ComponentHandle;
    let weak = ui.as_weak();
    ui.on_browse_preference(move |backup| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(owner) = super::runtime::window_handle(&ui) else {
            return;
        };
        let choice = super::wizard::select_directory(owner).and_then(|path| {
            if let Some(path) = &path {
                Paths::check_choice(path, backup)?;
            }
            Ok(path)
        });
        selected(&ui, backup, choice);
    });
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn browse_and_reset_only_edit_the_draft() {
    use super::{Headless, MinimalSoftwareWindow, RepaintBufferType, click, preferences};
    use slint::ComponentHandle;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    preferences::connect(&ui);
    let weak = ui.as_weak();
    ui.on_browse_preference(move |backup| {
        let path = if backup { r"E:\archives" } else { r"D:\WSL" };
        selected(&weak.upgrade().unwrap(), backup, Ok(Some(path.into())));
    });
    ui.show().unwrap();
    ui.set_library_root("original".into());
    ui.set_backup_root("original-backup".into());
    ui.invoke_preferences("open".into());
    let defaults = Paths::defaults().unwrap();
    click(&ui, 844., 120.);
    assert_eq!(ui.get_install_preference(), r"D:\WSL");
    assert_eq!(ui.get_backup_preference(), defaults.backup.as_str());
    click(&ui, 844., 164.);
    assert_eq!(ui.get_backup_preference(), r"E:\archives");
    selected(&ui, false, Ok(None));
    selected(&ui, true, Err(wslctl_windows::library::DIRECTORY));
    assert_eq!(ui.get_install_preference(), r"D:\WSL");
    assert_eq!(ui.get_backup_preference(), r"E:\archives");
    assert!(!ui.get_network_message().is_empty());
    ui.invoke_preferences("reset".into());
    assert_eq!(ui.get_install_preference(), defaults.install.as_str());
    assert_eq!(ui.get_backup_preference(), defaults.backup.as_str());
    ui.invoke_preferences("close".into());
    assert_eq!(ui.get_library_root(), "original");
    assert_eq!(ui.get_backup_root(), "original-backup");
}
