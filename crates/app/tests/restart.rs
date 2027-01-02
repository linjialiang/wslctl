#![cfg(target_os = "linux")]
use slint::{
    ComponentHandle,
    platform::{
        Key, Platform, PointerEventButton, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{cell::Cell, rc::Rc};
slint::slint! { export { Wizard, OptionRow, InstanceRow, PlatformState } from "src/wizard.slint"; }

#[path = "../src/gui/catalog.rs"]
mod catalog;
#[path = "../src/gui/manager/cleanup.rs"]
mod cleanup;
#[path = "../src/gui/distribution.rs"]
mod distribution;
#[path = "../src/gui/nat.rs"]
mod nat;
#[path = "../src/gui/paths.rs"]
mod paths;
#[path = "../src/gui/preferences.rs"]
mod preferences;
#[path = "../src/gui/software.rs"]
mod software;

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn click(ui: &Wizard, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    slint::platform::update_timers_and_animations();
}

fn key(ui: &Wizard, k: Key) {
    for event in [
        WindowEvent::KeyPressed { text: k.into() },
        WindowEvent::KeyReleased { text: k.into() },
    ] {
        ui.window().dispatch_event(event);
    }
    slint::platform::update_timers_and_animations();
}

fn select_language(ui: &Wizard, chinese: bool) {
    click(ui, 866., 22.);
    click(ui, 866., if chinese { 106. } else { 66. });
}

#[test]
fn install_reports_button_stays_within_the_footer_row() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(14);
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());

    for (state, hint) in [
        (PlatformState::Missing, ""),
        (PlatformState::Ready, ""),
        (PlatformState::Restart, "Restart required"),
    ] {
        ui.set_platform_state(state);
        ui.set_restart_hint(hint.into());
        // The 40 px footer buttons span y = 614..654 at the default window size.
        click(&ui, 470., 652.);
        assert_eq!(rx.try_recv().unwrap(), "reports");
        click(&ui, 470., 656.);
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn platform_gate_restart_retry_and_catalog_errors() {
    use slint::Model;
    use wslctl_windows::{Failure, runtime::Action};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let manage = tx.clone();
    ui.on_manage(move |op| manage.send(op.to_string()).unwrap());
    ui.on_library(move |op| tx.send(op.to_string()).unwrap());
    ui.set_page(14);
    ui.set_library_root(r"D:\WSL".into());
    ui.set_distro("Debian-lab".into());
    let error = |reason| Err(Failure::new("runtime", reason, "测试"));
    catalog::begin(&ui);
    assert!(!ui.get_selecting());
    click(&ui, 800., 631.);
    assert!(rx.try_recv().is_err());
    catalog::detected(&ui, Action::Install);
    catalog::finish(&ui, error("library.runtime-missing"));
    assert!(!ui.get_chinese());
    assert_eq!(ui.get_platform_title(), "Install the WSL runtime");
    let (changes, switched) = std::sync::mpsc::channel();
    ui.on_language_changed(move |chinese| changes.send(chinese).unwrap());
    select_language(&ui, true);
    assert!(switched.try_recv().unwrap());
    assert!(ui.get_chinese());
    assert!(ui.get_platform_title().contains("安装"));
    assert!(!ui.get_selecting());
    assert!(ui.get_can_prepare());
    click(&ui, 800., 631.);
    assert_eq!(rx.try_recv().unwrap(), "elevate");
    ui.set_administrator(true);
    click(&ui, 800., 631.);
    assert_eq!(rx.try_recv().unwrap(), "prepare");
    ui.set_scanning(true);
    click(&ui, 800., 631.);
    assert!(rx.try_recv().is_err());
    ui.set_scanning(false);
    let hint = catalog::restart_hint(true, true, true, true);
    assert!(hint.contains("自动返回"));
    assert!(catalog::restart_hint(false, false, false, true).contains("未能登记"));
    assert!(catalog::restart_hint(true, true, false, false).contains("同一程序"));
    ui.set_restart_hint(hint.into());
    ui.set_platform_state(PlatformState::Restart);
    assert!(!ui.get_can_prepare() && !ui.get_selecting());
    click(&ui, 800., 631.);
    assert!(ui.get_restart_modal());
    assert!(rx.try_recv().is_err());
    ui.set_restart_modal(false);
    ui.set_restart_hint("".into());
    catalog::begin(&ui);
    catalog::detected(&ui, Action::Update([2, 4, 5]));
    catalog::finish(&ui, error("library.runtime-update"));
    assert!(ui.get_platform_title().contains("2.4.5"));
    assert!(ui.get_can_prepare() && !ui.get_selecting());
    catalog::begin(&ui);
    catalog::finish(&ui, error("windows.wsl-version"));
    assert!(ui.get_can_prepare() && ui.get_platform_force() && !ui.get_selecting());
    click(&ui, 800., 631.);
    assert_eq!(rx.try_recv().unwrap(), "prepare");
    catalog::begin(&ui);
    assert!(!ui.get_platform_force());
    catalog::finish(&ui, error("library.update-required"));
    assert!(ui.get_can_prepare() && ui.get_platform_force() && !ui.get_selecting());
    ui.set_platform_verifying(true);
    assert!(ui.get_platform_title().contains("核验"));
    catalog::begin(&ui);
    catalog::detected(&ui, Action::Reuse([3, 0, 5]));
    catalog::finish(&ui, error("windows.wsl-online-timeout"));
    assert!(ui.get_selecting() && !ui.get_can_apply());
    assert!(ui.get_online_error().contains("windows.wsl-online-timeout"));
    click(&ui, 846., 298.);
    assert_eq!(rx.try_recv().unwrap(), "online");
    catalog::begin(&ui);
    catalog::detected(&ui, Action::Reuse([3, 0, 5]));
    catalog::finish(
        &ui,
        Ok(serde_json::json!({"debian":["Debian","Debian-13"], "others":[]})),
    );
    assert!(ui.get_online_error().is_empty());
    assert_eq!(ui.get_debians().row_count(), 2);
    assert!(ui.get_can_apply());
    catalog::begin(&ui);
    assert_eq!(ui.get_debians().row_count(), 0);
    assert!(!ui.get_can_apply());
    catalog::detected(&ui, Action::Reuse([3, 0, 5]));
    catalog::finish(&ui, error("windows.wsl-bootstrap"));
    assert!(!ui.get_selecting() && ui.get_can_prepare() && ui.get_platform_force());
    assert!(ui.get_online_error().contains("windows.wsl-bootstrap"));
}

#[test]
fn install_library_single_debian_offline_link_and_login_toggle() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(14);
    ui.set_library_root(r"D:\WSL".into());
    ui.set_distro("test".into());
    assert_eq!(ui.get_active_tab(), 1);
    let applies = Rc::new(Cell::new(0));
    let count = applies.clone();
    ui.on_library(move |op| {
        if op == "apply" {
            count.set(count.get() + 1)
        }
    });
    click(&ui, 800., 631.);
    assert_eq!(applies.get(), 0);
    catalog::begin(&ui);
    catalog::detected(&ui, wslctl_windows::runtime::Action::Reuse([3, 0, 5]));
    assert!(ui.get_selecting());
    assert!(!ui.get_can_apply());
    catalog::finish(
        &ui,
        Ok(serde_json::json!({"debian":["Debian"], "others":["Ubuntu"]})),
    );
    assert!(ui.get_can_apply());
    assert_eq!(ui.get_library_index(), 0);
    click(&ui, 800., 631.);
    assert_eq!(applies.get(), 1);
    ui.set_querying(true);
    click(&ui, 804., 236.);
    assert_eq!(ui.get_library_mode(), 2);
    ui.set_disks(slint::ModelRc::from(
        [r"D:\WSL\old\ext4.vhdx".into()].as_slice(),
    ));
    ui.set_library_index(0);
    click(&ui, 800., 631.);
    assert_eq!(applies.get(), 1);
    click(&ui, 252., 511.);
    click(&ui, 800., 631.);
    assert_eq!(applies.get(), 2);
    ui.set_querying(false);
    ui.set_page(3);
    let (send, rx) = std::sync::mpsc::channel();
    ui.on_startup(move |name, enabled| send.send((name.to_string(), enabled)).unwrap());
    for autostart in [false, true] {
        ui.set_rows(slint::ModelRc::from(
            [InstanceRow {
                allowed: true,
                running: true,
                keys: true,
                name: "Ubuntu-lab".into(),
                autostart,
                ..Default::default()
            }]
            .as_slice(),
        ));
        click(&ui, 855., 198.);
        assert_eq!(ui.get_panel(), "instance");
        click(&ui, 605., 365.);
        assert_eq!(
            rx.try_recv().unwrap(),
            ("Ubuntu-lab".to_string(), !autostart)
        );
    }
    let (send, rx) = std::sync::mpsc::channel();
    ui.on_support(move |op, name| send.send((op.to_string(), name.to_string())).unwrap());
    let (key_tx, key_rx) = std::sync::mpsc::channel();
    let action_tx = key_tx.clone();
    ui.on_ssh_open(move |name| key_tx.send(name.to_string()).unwrap());
    ui.on_ssh_action(move |op| action_tx.send(op.to_string()).unwrap());
    click(&ui, 855., 198.);
    click(&ui, 344., 312.);
    assert_eq!(key_rx.try_recv().unwrap(), "Ubuntu-lab");
    ui.set_key_mode("plan".into());
    ui.set_panel("account-plan".into());
    click(&ui, 16., 250.);
    assert_eq!(key_rx.try_recv().unwrap(), "close");
    ui.set_key_mode("inspect".into());
    ui.set_panel("keys".into());
    click(&ui, 16., 250.);
    assert_eq!(key_rx.try_recv().unwrap(), "close");
    click(&ui, 732., 596.);
    assert_eq!(key_rx.try_recv().unwrap(), "apply");
    ui.set_panel("credentials".into());
    click(&ui, 16., 250.);
    key(&ui, Key::Escape);
    assert!(key_rx.try_recv().is_err());
    click(&ui, 732., 596.);
    assert_eq!(key_rx.try_recv().unwrap(), "ack");
    ui.set_panel("".into());
    ui.set_item_titles(slint::ModelRc::from(["Ubuntu-lab".into()].as_slice()));
    ui.set_item_index(0);
    for page in [3, 8] {
        ui.set_page(page);
        let stop = || {
            if page == 3 {
                click(&ui, 570., 198.);
                assert!(ui.get_support_op().is_empty());
                click(&ui, 855., 198.);
                click(&ui, 340., 492.);
            } else {
                click(&ui, 840., 160.);
            }
        };
        stop();
        assert_eq!(ui.get_support_op(), "stop");
        assert!(rx.try_recv().is_err());
        click(&ui, 462., 417.);
        assert!(ui.get_support_op().is_empty());
        assert!(rx.try_recv().is_err());
        stop();
        click(&ui, 615., 417.);
        assert_eq!(rx.try_recv().unwrap(), ("stop".into(), "Ubuntu-lab".into()));
    }
    ui.set_guest_name("Debian-wslctl".into());
    ui.set_guest_id("id".into());
    ui.set_page(9);
    click(&ui, 442., 513.);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("open".into(), "Debian-wslctl".into())
    );
    ui.set_page(15);
    ui.set_guest_conflict(true);
    click(&ui, 449., 471.);
    assert_eq!(ui.get_support_op(), "skip");
    click(&ui, 462., 417.);
    assert!(rx.try_recv().is_err());
    click(&ui, 576., 581.);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("removals".into(), "Debian-wslctl".into())
    );
}

#[test]
fn default_button_targets_only_the_clicked_eligible_instance() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(3);
    let (tx, rx) = std::sync::mpsc::channel();
    let weak = ui.as_weak();
    ui.on_manage(move |op| {
        assert_eq!(op, "set-default");
        tx.send(weak.unwrap().get_default_target().to_string())
            .unwrap();
    });
    let current = InstanceRow {
        name: "Debian".into(),
        allowed: true,
        checked: true,
        is_default: true,
        keys: true,
        ..Default::default()
    };
    for chinese in [false, true] {
        ui.set_chinese(chinese);
        for running in [false, true] {
            let mut target = InstanceRow {
                name: "Ubuntu-work".into(),
                allowed: true,
                keys: true,
                running,
                ..Default::default()
            };
            ui.set_rows(slint::ModelRc::from(
                [current.clone(), target.clone()].as_slice(),
            ));
            click(&ui, 855., 198.);
            click(&ui, 344., 365.);
            click(&ui, 42., 199.);
            assert!(ui.get_panel().is_empty());
            assert!(rx.try_recv().is_err(), "the default badge is read-only");
            ui.set_saved_token("pending".into());
            click(&ui, 855., 262.);
            click(&ui, 344., 365.);
            click(&ui, 42., 199.);
            assert!(rx.try_recv().is_err());
            ui.set_saved_token("".into());
            click(&ui, 855., 262.);
            click(&ui, 344., 365.);
            assert_eq!(rx.try_recv().unwrap(), "Ubuntu-work");
            assert!(ui.get_default_target().is_empty());
            target.allowed = false;
            ui.set_rows(slint::ModelRc::from([current.clone(), target].as_slice()));
            click(&ui, 855., 262.);
            click(&ui, 344., 365.);
            click(&ui, 42., 199.);
            assert!(rx.try_recv().is_err());
        }
    }
}
#[test]
fn online_debian_picker_requires_fresh_confirmation_and_preserves_pause_and_reports() {
    use std::sync::mpsc;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let show = |names: &[&str], previous| {
        let (tx, rx) = mpsc::channel();
        let names = names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        distribution::show(&ui, &names, previous, [3, 0, 5], move |choice| {
            tx.send(choice).unwrap();
        });
        slint::platform::update_timers_and_animations();
        rx
    };
    ui.set_page(1);
    ui.set_can_pause(true);
    let _ = show(&["Debian"], None);
    assert!(!ui.get_choosing_distribution());
    ui.set_administrator(true);
    let _ = show(&[], None);
    assert!(!ui.get_choosing_distribution());
    let first = show(&["Debian"], None);
    assert!(ui.get_choosing_distribution());
    assert!(ui.get_distribution_guidance().contains("3.0.5"));
    assert!(first.try_recv().is_err());
    let exports = Rc::new(Cell::new(0));
    let count = exports.clone();
    ui.on_open_report(move || count.set(count.get() + 1));
    click(&ui, 618., 507.);
    assert_eq!(exports.get(), 1);
    click(&ui, 722., 426.);
    assert_eq!(first.try_recv().unwrap(), Some(0));
    ui.invoke_answer_distribution(true);
    assert!(first.try_recv().is_err());
    let unique = show(&["Debian-13"], None);
    assert!(!ui.get_distribution_placeholder());
    assert!(unique.try_recv().is_err());
    click(&ui, 722., 426.);
    assert_eq!(unique.try_recv().unwrap(), Some(0));
    let saved = show(&["Debian", "Debian-14"], Some("Debian-14"));
    click(&ui, 722., 426.);
    assert_eq!(saved.try_recv().unwrap(), Some(1));
    let refresh = show(&["Debian", "Debian-14"], None);
    click(&ui, 411., 426.);
    assert_eq!(refresh.try_recv().unwrap(), None);
    assert!(!ui.get_choosing_distribution());
    let missing = show(&["Debian"], Some("Debian-14"));
    assert!(ui.get_distribution_placeholder());
    assert!(ui.get_distribution_guidance().contains("重新选择"));
    click(&ui, 722., 426.);
    ui.invoke_answer_distribution(false);
    assert!(missing.try_recv().is_err());
    ui.set_distribution_index(1);
    click(&ui, 722., 426.);
    assert_eq!(missing.try_recv().unwrap(), Some(0));
    let paused = show(&["Debian-14", "Debian"], None);
    let weak = ui.as_weak();
    ui.on_pause_install(move || weak.unwrap().set_pausing(true));
    click(&ui, 761., 582.);
    assert!(ui.get_pausing());
    click(&ui, 722., 426.);
    ui.invoke_answer_distribution(true);
    distribution::clear(&ui);
    ui.set_pausing(false);
    ui.invoke_answer_distribution(false);
    assert_eq!(paused.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let reordered = show(&["Debian-14", "Debian"], None);
    click(&ui, 722., 426.);
    assert_eq!(reordered.try_recv().unwrap(), Some(1));
}

#[test]
fn runtime_choices_pause_and_name_validation_are_independent() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let weak = ui.as_weak();
    ui.on_refresh_name(move || weak.unwrap().set_distro("Debian-1234abcd".into()));
    click(&ui, 525., 197.);
    assert_eq!(ui.get_distro(), "Debian-1234abcd");
    let started = Rc::new(Cell::new(false));
    let flag = started.clone();
    ui.on_start(move || flag.set(true));
    ui.set_distro_error("已占用".into());
    click(&ui, 745., 582.);
    assert!(!started.get());
    ui.set_distro_error("".into());
    click(&ui, 745., 582.);
    assert!(started.get());

    ui.set_page(1);
    ui.set_choosing_runtime(true);
    let answer = Rc::new(Cell::new(-1));
    let out = answer.clone();
    ui.on_answer_runtime(move |n| out.set(n));
    for (n, x, y) in [
        (0, 410., 392.),
        (1, 670., 392.),
        (2, 410., 440.),
        (3, 670., 440.),
    ] {
        click(&ui, x, y);
        assert_eq!(answer.get(), n);
    }
    ui.set_pausing(true);
    click(&ui, 410., 392.);
    assert_eq!(answer.get(), 3);
}

#[test]
fn restart_requires_explicit_confirmation() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let calls = Rc::new(Cell::new(0));
    let counter = calls.clone();
    let weak = ui.as_weak();
    ui.on_restart_windows(move || {
        counter.set(counter.get() + 1);
        weak.unwrap().set_restarting(true);
    });
    ui.set_page(1);
    ui.set_can_pause(true);
    let weak = ui.as_weak();
    ui.on_pause_install(move || weak.unwrap().set_pausing(true));
    click(&ui, 761., 582.);
    assert!(ui.get_pausing());
    ui.set_pausing(false);
    let discarded = Rc::new(Cell::new(0));
    let n = discarded.clone();
    ui.on_discard_progress(move || n.set(n.get() + 1));
    ui.set_saved_token("token".into());
    ui.set_resuming(true);
    ui.set_page(0);
    click(&ui, 394., 585.);
    assert!(ui.get_discard_modal());
    key(&ui, Key::Escape);
    assert!(!ui.get_discard_modal());
    ui.set_page(2);
    click(&ui, 397., 585.);
    assert!(ui.get_discard_modal());
    key(&ui, Key::Return);
    assert!(!ui.get_discard_modal());
    assert_eq!(discarded.get(), 0);
    click(&ui, 397., 585.);
    click(&ui, 614., 419.);
    assert_eq!(discarded.get(), 1);
    ui.set_discard_modal(false);
    ui.set_saved_token("".into());
    ui.set_resuming(false);
    ui.set_page(1);
    let exports = Rc::new(Cell::new(0));
    let count = exports.clone();
    ui.on_open_report(move || count.set(count.get() + 1));
    click(&ui, 618., 507.);
    assert_eq!(exports.get(), 1);
    ui.set_exporting(true);
    click(&ui, 618., 507.);
    assert_eq!(exports.get(), 1);
    ui.set_exporting(false);
    ui.set_page(2);
    click(&ui, 82., 635.);
    assert!(!ui.get_restart_modal());
    ui.set_restart_hint("resume".into());
    ui.set_restart_modal(true);
    slint::platform::update_timers_and_animations();
    key(&ui, Key::Return);
    assert!(!ui.get_restart_modal(), "default action must defer");
    click(&ui, 82., 635.);
    assert!(ui.get_restart_modal());
    key(&ui, Key::Escape);
    assert!(!ui.get_restart_modal());
    click(&ui, 82., 635.);
    click(&ui, 447., 445.);
    assert!(!ui.get_restart_modal());
    ui.set_page(3);
    ui.set_reboot(false);
    ui.set_busy(true);
    click(&ui, 83., 635.);
    assert!(!ui.get_restart_modal());
    ui.set_busy(false);
    click(&ui, 83., 635.);
    assert!(ui.get_restart_modal());
    click(&ui, 665., 232.);
    assert!(!ui.get_restart_modal());
    assert_eq!(calls.get(), 0);
    click(&ui, 83., 635.);
    click(&ui, 610., 445.);
    click(&ui, 610., 445.);
    assert_eq!(calls.get(), 1);
    ui.set_restarting(false);
    ui.set_restart_error("failed".into());
    click(&ui, 610., 445.);
    assert_eq!(calls.get(), 2);
}

#[test]
fn navigation_and_permission_switch_keep_the_same_destinations() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let events = actions.clone();
    ui.on_manage(move |event| events.borrow_mut().push(event.to_string()));
    preferences::connect(&ui);
    let routes = [
        "refresh", "install", "backups", "removals", "apps", "doctor", "reports", "recovery",
    ];
    for (administrator, chinese) in [(false, false), (true, false), (false, true), (true, true)] {
        ui.set_chinese(chinese);
        ui.set_administrator(administrator);
        for (page, tab) in [
            (3, 0),
            (4, 2),
            (5, 3),
            (8, 3),
            (0, 1),
            (2, 1),
            (6, 5),
            (7, 6),
            (9, 7),
            (10, 4),
            (11, 4),
        ] {
            ui.set_page(page);
            assert_eq!(ui.get_active_tab(), tab);
            for y in [132., 168., 203., 238., 302., 366., 401., 436.] {
                click(&ui, 72., y);
            }
            assert_eq!(
                actions.borrow().as_slice(),
                routes,
                "page {page} admin {administrator}"
            );
            actions.borrow_mut().clear();
            click(&ui, 70., 501.);
            assert_eq!(ui.get_workspace_view(), "prefs");
            assert_eq!(ui.get_active_tab(), 8);
            click(&ui, 70., 538.);
            assert_eq!(ui.get_workspace_view(), "about");
            assert_eq!(ui.get_active_tab(), 9);
            click(&ui, 290., 626.);
            assert!(ui.get_workspace_view().is_empty());
            assert_eq!(ui.get_active_tab(), tab);
            assert!(actions.borrow().is_empty());
        }
        ui.set_page(1);
        click(&ui, 72., 187.);
        ui.set_page(3);
        ui.set_busy(true);
        click(&ui, 72., 237.);
        ui.set_busy(false);
        ui.set_scanning(true);
        click(&ui, 72., 264.);
        ui.set_scanning(false);
        assert!(actions.borrow().is_empty());
        click(&ui, 78., 585.);
        assert_eq!(ui.get_elevation_modal(), !administrator);
        if !administrator {
            click(&ui, 72., 187.);
            click(&ui, 459., 419.);
            assert!(!ui.get_elevation_modal());
            assert!(actions.borrow().is_empty());
            click(&ui, 78., 585.);
            click(&ui, 607., 419.);
            assert_eq!(actions.borrow().as_slice(), ["elevate"]);
            actions.borrow_mut().clear();
        }
    }
    ui.set_page(9);
    ui.set_recovery_blocked(true);
    click(&ui, 439., 585.);
    assert!(!ui.get_discard_modal());
    ui.set_recovery_token("confirmed-record".into());
    click(&ui, 439., 585.);
    assert!(ui.get_discard_modal());
    click(&ui, 447., 418.);
    assert!(!ui.get_discard_modal());
    click(&ui, 714., 584.);
    assert!(actions.borrow().is_empty());
    click(&ui, 714., 512.);
    assert_eq!(actions.borrow().as_slice(), ["snapshot"]);
    actions.borrow_mut().clear();
    ui.set_recovery_blocked(false);
    ui.set_page(7);
    click(&ui, 764., 190.);
    click(&ui, 764., 308.);
    click(&ui, 764., 584.);
    assert_eq!(actions.borrow().as_slice(), ["snapshot", "diagnostics"]);
    actions.borrow_mut().clear();
    ui.set_page(3);
    ui.set_checked_count(1);
    ui.set_software_ready(true);
    ui.set_rows(slint::ModelRc::from(
        [InstanceRow {
            name: "Debian".into(),
            keys: true,
            running: true,
            allowed: true,
            ..Default::default()
        }]
        .as_slice(),
    ));
    click(&ui, 855., 198.);
    click(&ui, 610., 312.);
    ui.set_page(4);
    ui.set_item_titles(slint::ModelRc::from(["Debian".into()].as_slice()));
    ui.set_item_index(0);
    ui.set_source("backup".into());
    ui.set_destination("instance".into());
    ui.set_restore_name("Debian".into());
    ui.set_restore_conflict(true);
    click(&ui, 790., 622.);
    ui.set_restore_conflict(false);
    click(&ui, 790., 622.);
    click(&ui, 509., 78.);
    ui.set_page(16);
    click(&ui, 789., 626.);
    assert_eq!(ui.get_support_op(), "backup");
    click(&ui, 615., 417.);
    assert_eq!(
        actions.borrow().as_slice(),
        ["software", "restore", "backups", "backup"]
    );
    actions.borrow_mut().clear();
    ui.set_page(8);
    ui.set_snapshot("[]".into());
    click(&ui, 330., 630.);
    assert!(actions.borrow().is_empty());
    for count in [0, 1, 2] {
        ui.set_checked_count(count);
        click(&ui, 780., 630.);
    }
    assert_eq!(actions.borrow().as_slice(), ["remove"]);
    actions.borrow_mut().clear();
    ui.set_rows(slint::ModelRc::default());
    ui.set_item_titles(slint::ModelRc::default());
    ui.set_item_index(-1);
    click(&ui, 330., 630.);
    click(&ui, 864., 85.);
    assert_eq!(actions.borrow().as_slice(), ["purge", "removals"]);
    actions.borrow_mut().clear();
    ui.set_resuming(true);
    click(&ui, 330., 630.);
    assert!(actions.borrow().is_empty());
}

#[test]
fn tab_presets_and_git_identity_do_not_leak_between_instances() {
    use wslctl_engine::{Selection, SoftwareDraft};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let draft = software::connect(&ui);
    ui.set_setup(1);
    click(&ui, 635., 130.);
    assert_eq!(ui.get_dev_count(), "5/14");
    assert_eq!(ui.get_tool_count(), "0/18");
    ui.set_git_email("dev@example.org".into());
    click(&ui, 457., 129.);
    assert!(ui.get_utilities());
    click(&ui, 740., 130.);
    assert_eq!(ui.get_tool_count(), "18/18");
    assert_eq!(ui.get_total(), 23);
    ui.set_distro("Test-WSL".into());
    ui.set_location(r"D:\实例\Test-WSL".into());
    ui.set_source_choice(1);
    for chinese in [true, false] {
        select_language(&ui, chinese);
        assert_eq!(ui.get_chinese(), chinese);
        assert_eq!(ui.get_distro(), "Test-WSL");
        assert_eq!(ui.get_location(), r"D:\实例\Test-WSL");
        assert_eq!(ui.get_source_choice(), 1);
        assert_eq!(ui.get_git_email(), "dev@example.org");
        assert_eq!(ui.get_total(), 23);
        assert!(ui.get_utilities());
    }
    ui.set_source_choice(0);
    click(&ui, 852., 130.);
    assert_eq!(ui.get_dev_count(), "5/14");
    assert_eq!(ui.get_tool_count(), "0/18");
    assert_eq!(ui.get_git_email(), "dev@example.org");
    click(&ui, 635., 130.);
    assert_eq!(ui.get_total(), 11);
    click(&ui, 294., 129.);
    click(&ui, 852., 130.);
    assert_eq!(ui.get_total(), 6);
    assert!(ui.get_git_email().is_empty());
    software::reset(
        &ui,
        &draft,
        SoftwareDraft::for_instance(Selection::parse("ohmyzsh").unwrap(), true),
    );
    assert_eq!(ui.get_total(), 1);
    assert!(ui.get_needs_git());
    assert!(ui.get_summary().contains("保留已装"));
    ui.set_git_name("private".into());
    ui.set_plan_path("former".into());
    ui.invoke_target_edited();
    assert!(ui.get_plan_path().is_empty());
    assert_eq!(ui.get_total(), 0);
    assert!(ui.get_git_name().is_empty());
    assert!(!ui.get_needs_git());
    ui.set_setup(0);
    ui.set_page(0);
    assert_eq!(ui.get_source_choice(), 0);
    let starts = Rc::new(Cell::new(0));
    let count = starts.clone();
    ui.on_start(move || count.set(count.get() + 1));
    ui.set_user("debian".into());
    ui.invoke_validate_user(ui.get_user());
    assert!(!ui.get_user_error().is_empty());
    click(&ui, 741., 586.);
    assert_eq!(starts.get(), 0);
    ui.set_user("developer".into());
    ui.invoke_validate_user(ui.get_user());
    click(&ui, 741., 586.);
    assert_eq!(starts.get(), 1);
    ui.set_page(2);
    ui.set_saved_token("test".into());
    ui.set_problem(true);
    ui.set_can_switch_source(true);
    click(&ui, 632., 95.);
    assert_eq!(ui.get_page(), 13);
    assert_eq!(ui.get_new_source(), 1);
    assert_eq!(ui.get_source_choice(), 0);
    click(&ui, 366., 582.);
    assert_eq!(ui.get_page(), 2);
    ui.set_can_switch_source(false);
    ui.set_can_rename(true);
    click(&ui, 630., 96.);
    assert_eq!(ui.get_page(), 13);
    ui.invoke_validate_user("users".into());
    assert!(!ui.get_repair_error().is_empty());
    ui.invoke_validate_user("dev".into());
    assert!(ui.get_repair_error().is_empty());
    ui.set_page(9);
    ui.set_can_rename(false);
    ui.set_can_migrate(true);
    click(&ui, 733., 400.);
    assert_eq!(ui.get_page(), 13);
    assert_eq!(ui.get_return_page(), 9);
    click(&ui, 366., 582.);
    assert_eq!(ui.get_page(), 9);
    ui.set_keep_migration_source(true);
    for saved in [1, 2] {
        ui.set_new_source(saved);
        click(&ui, 733., 400.);
        assert_eq!(ui.get_page(), 13);
        assert_eq!(ui.get_new_source(), saved);
        click(&ui, 366., 582.);
        assert_eq!(ui.get_page(), 9);
    }
    ui.set_page(6);
    let probes = Rc::new(Cell::new(0));
    let count = probes.clone();
    ui.on_network_probe(move || count.set(count.get() + 1));
    click(&ui, 562., 584.);
    assert_eq!(probes.get(), 1);
}

#[test]
fn scrolled_wizard_keeps_confirmation_reachable_and_upgrade_explicit() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(700, 470));
    ui.show().unwrap();
    let _draft = software::connect(&ui);
    ui.set_setup(1);
    let clicks = Rc::new(Cell::new(0));
    let started = clicks.clone();
    ui.on_start(move || started.set(started.get() + 1));
    // Only Zsh is required when enabling suggestions.
    click(&ui, 245., 274.);
    assert_eq!(ui.get_dev_count(), "2/14");
    assert!(!ui.get_needs_git());
    click(&ui, 245., 274.);
    assert_eq!(ui.get_total(), 0);
    for (delta_x, delta_y) in [(-800., 0.), (0., -800.)] {
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(218., 288.),
            delta_x,
            delta_y,
        });
        slint::platform::update_timers_and_animations();
    }
    click(&ui, 580., 412.);
    assert_eq!(clicks.get(), 1);
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.set_page(11);
    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let events = actions.clone();
    ui.on_manage(move |event| events.borrow_mut().push(event.to_string()));
    ui.set_recovery_blocked(true);
    click(&ui, 800., 629.);
    assert!(actions.borrow().is_empty());
    ui.set_recovery_blocked(false);
    click(&ui, 312., 629.);
    assert_eq!(actions.borrow().as_slice(), ["apps"]);
    click(&ui, 800., 629.);
    assert_eq!(actions.borrow().as_slice(), ["apps", "upgrade-agent"]);
}

#[test]
fn offline_offer_is_explicit_and_settings_do_not_answer_the_installer() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    preferences::connect(&ui);
    let answers = tx.clone();
    ui.on_answer_software(move |answer| answers.send(answer.to_string()).unwrap());
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    ui.set_page(1);
    ui.set_software_question(true);
    ui.set_offer_offline(true);
    ui.set_allow_skip(true);
    ui.set_software_name("fnm".into());
    ui.set_fraction(0.4);
    for chinese in [true, false] {
        select_language(&ui, chinese);
        assert_eq!(ui.get_chinese(), chinese);
        assert_eq!(ui.get_page(), 1);
        assert_eq!(ui.get_fraction(), 0.4);
        assert!(ui.get_software_question() && ui.get_offer_offline());
        assert!(rx.try_recv().is_err());
    }
    click(&ui, 260., 432.);
    assert_eq!(ui.get_workspace_view(), "prefs");
    assert!(ui.get_panel().is_empty());
    // Even a valid form cannot be persisted on Linux. Keep the request pending.
    click(&ui, 845., 626.);
    assert!(!ui.get_network_message().is_empty());
    assert_eq!(ui.get_workspace_view(), "prefs");
    assert!(ui.get_software_question());
    click(&ui, 286., 490.);
    assert!(rx.try_recv().is_err());
    click(&ui, 705., 626.);
    assert!(ui.get_workspace_view().is_empty());
    assert!(ui.get_software_question());
    assert!(ui.get_offer_offline());
    click(&ui, 286., 490.);
    assert_eq!(rx.try_recv().unwrap(), "builtin");
    click(&ui, 496., 490.);
    assert!(!ui.get_offer_offline());
    assert!(rx.try_recv().is_err());
    ui.set_offer_online(true);
    for (x, action) in [
        (250., "retry"),
        (390., "online"),
        (540., "skip"),
        (690., "pause"),
    ] {
        click(&ui, x, 490.);
        assert_eq!(rx.try_recv().unwrap(), action);
    }
    ui.set_allow_skip(false);
    click(&ui, 540., 490.);
    assert!(rx.try_recv().is_err());
    ui.set_software_question(false);
    ui.set_page(2);
    ui.set_pending_list("fnm".into());
    click(&ui, 389., 587.);
    assert_eq!(rx.try_recv().unwrap(), "deferred");
    click(&ui, 562., 587.);
    assert_eq!(rx.try_recv().unwrap(), "enter");
    ui.set_administrator(true);
    click(&ui, 562., 587.);
    assert_eq!(rx.try_recv().unwrap(), "refresh");
}

#[test]
fn small_window_keeps_language_and_software_pause_reachable() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(500, 340));
    ui.set_page(1);
    ui.set_software_question(true);
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_answer_software(move |answer| tx.send(answer.to_string()).unwrap());
    click(&ui, 410., 22.);
    click(&ui, 410., 106.);
    assert!(ui.get_chinese());
    assert!(rx.try_recv().is_err());
    for (delta_x, delta_y) in [(-800., 0.), (0., -800.)] {
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(10., 150.),
            delta_x,
            delta_y,
        });
        slint::platform::update_timers_and_animations();
    }
    click(&ui, 395., 245.);
    assert_eq!(rx.try_recv().unwrap(), "pause");
}

#[test]
fn language_menu_only_commits_a_new_selection_and_keeps_confirmation_open() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_language_changed(move |value| tx.send(value).unwrap());
    ui.set_elevation_modal(true);
    slint::platform::update_timers_and_animations();
    select_language(&ui, false);
    click(&ui, 866., 22.);
    key(&ui, Key::DownArrow);
    key(&ui, Key::Escape);
    assert!(ui.get_elevation_modal());
    click(&ui, 866., 22.);
    click(&ui, 530., 30.);
    assert!(
        ui.get_elevation_modal(),
        "outside click dismisses only the language menu"
    );
    assert!(!ui.get_chinese());
    assert!(rx.try_recv().is_err());

    click(&ui, 866., 22.);
    key(&ui, Key::DownArrow);
    assert!(!ui.get_chinese());
    key(&ui, Key::Return);
    assert!(rx.try_recv().unwrap());
    assert!(ui.get_chinese() && ui.get_elevation_modal());
    select_language(&ui, false);
    assert!(!rx.try_recv().unwrap());
    assert!(rx.try_recv().is_err());
    assert!(ui.get_elevation_modal());
    key(&ui, Key::Escape);
    assert!(!ui.get_elevation_modal());
    ui.set_elevation_modal(true);
    click(&ui, 866., 106.);
    assert!(!ui.get_elevation_modal(), "outside the confirmation card");
}

#[test]
fn network_pages_isolate_drafts_and_discard_obsolete_measurements() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    preferences::connect(&ui);
    ui.show().unwrap();
    ui.set_page(0);
    ui.set_setup(2);
    ui.set_return_page(9);
    ui.set_git_name("working copy".into());
    ui.set_docker_source(0);
    click(&ui, 70., 501.);
    ui.set_connection(2);
    ui.set_endpoint("invalid".into());
    click(&ui, 845., 626.);
    assert_eq!(ui.get_workspace_view(), "prefs");
    assert!(!ui.get_network_message().is_empty());
    click(&ui, 299., 626.);
    assert_eq!(ui.get_connection(), 0);
    assert!(ui.get_endpoint().is_empty());
    ui.set_connection(2);
    ui.set_endpoint("127.0.0.1".into());
    ui.set_endpoint_port("7890".into());
    click(&ui, 522., 532.);
    key(&ui, Key::DownArrow);
    key(&ui, Key::DownArrow);
    key(&ui, Key::Return);
    assert_eq!(ui.get_docker_choice(), 1, "only two Docker sources");
    click(&ui, 450., 626.);
    assert_eq!(ui.get_workspace_view(), "scores");
    assert_eq!(ui.get_active_tab(), 8);
    select_language(&ui, true);
    ui.set_recommended_source(true);
    ui.set_comparison("previous results".into());
    ui.set_test_names(slint::ModelRc::from(
        ["".into(), "work".into(), "offline".into()].as_slice(),
    ));
    ui.set_test_selectable(1);
    ui.set_test_running(1);
    click(&ui, 524., 205.);
    key(&ui, Key::DownArrow);
    key(&ui, Key::DownArrow);
    key(&ui, Key::Return);
    assert_eq!(ui.get_test_target(), 1, "cannot select a stopped instance");
    click(&ui, 524., 205.);
    key(&ui, Key::UpArrow);
    key(&ui, Key::Return);
    assert_eq!(ui.get_test_target(), 0);
    assert!(!ui.get_recommended_source());
    assert!(ui.get_comparison().is_empty());
    // Linux has a local unsupported-platform stub, so this never contacts mirrors.
    click(&ui, 835., 205.);
    assert!(ui.get_testing());
    click(&ui, 310., 626.);
    assert_eq!(ui.get_workspace_view(), "prefs");
    assert!(!ui.get_testing());
    assert_eq!(ui.get_docker_choice(), 1);
    assert_eq!(ui.get_endpoint(), "127.0.0.1");
    assert_eq!(ui.get_endpoint_port(), "7890");
    click(&ui, 450., 626.);
    let initial = ui.get_comparison();
    assert!(!initial.is_empty());
    i_slint_core::tests::slint_mock_elapsed_time(150);
    assert_eq!(ui.get_comparison(), initial);
    click(&ui, 70., 501.);
    click(&ui, 705., 626.);
    assert!(ui.get_endpoint().is_empty() && ui.get_workspace_view().is_empty());
    assert_eq!(ui.get_docker_source(), 0);
    assert_eq!(ui.get_page(), 0);
    assert_eq!(ui.get_setup(), 2);
    assert_eq!(ui.get_return_page(), 9);
    assert_eq!(ui.get_git_name(), "working copy");

    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |action| tx.send(action.to_string()).unwrap());
    click(&ui, 70., 501.);
    click(&ui, 450., 626.);
    click(&ui, 835., 205.);
    click(&ui, 70., 132.);
    assert_eq!(rx.try_recv().unwrap(), "refresh");
    assert!(ui.get_workspace_view().is_empty());
    assert!(!ui.get_testing() && !ui.get_recommended_source());
    assert!(ui.get_comparison().is_empty());
}

#[test]
fn gui_locales_expose_the_same_labels() {
    fn keys(text: &str) -> std::collections::BTreeSet<&str> {
        text.lines()
            .filter_map(|line| {
                let line = line.trim();
                if let Some(item) = line.strip_prefix("out property <string> ") {
                    let (key, value) = item.split_once(':').unwrap();
                    assert_ne!(value.trim(), r#""";"#, "empty label {key}");
                    Some(key)
                } else {
                    line.strip_prefix("public pure function ")
                        .map(|item| item.split_once('{').unwrap().0.trim())
                }
            })
            .collect()
    }
    let en = include_str!("../../../locales/en/gui.slint");
    let zh = include_str!("../../../locales/zh-CN/gui.slint");
    for (locale, author) in [(en, "madnesslin"), (zh, "地上马")] {
        assert!(
            locale
                .lines()
                .any(|line| line.contains("about-info:") && line.contains(author))
        );
        let credits = locale
            .lines()
            .find(|line| line.contains("acknowledgments:"))
            .unwrap();
        assert!(credits.contains("乐乐") && credits.contains("龙港市产业OPC创客社区"));
    }
    let english = keys(en);
    assert!(!english.is_empty());
    assert_eq!(english, keys(zh));
    assert_eq!(english, keys(include_str!("../src/labels.slint")));
}

#[test]
fn visible_combo_boxes_keep_the_chosen_sources_across_language_switches() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let draw = || {
        slint::platform::update_timers_and_animations();
        win.draw_if_needed(|renderer| {
            renderer.render(&mut vec![slint::Rgb8Pixel::default(); 960 * 680], 960);
        });
        slint::platform::update_timers_and_animations();
    };
    let switch = |chinese| {
        draw();
        select_language(&ui, chinese);
        draw();
        assert_eq!(ui.get_chinese(), chinese);
    };

    ui.set_source_choice(1);
    draw();
    assert_eq!(ui.get_source_choice(), 1, "before switch");
    switch(true);
    assert_eq!(ui.get_source_choice(), 1);
    ui.set_setup(3);
    ui.set_configuring(true);
    ui.set_source_choice(2);
    switch(false);
    assert_eq!(ui.get_source_choice(), 2);

    ui.set_page(13);
    ui.set_new_source(1);
    switch(true);
    assert_eq!(ui.get_new_source(), 1);
    ui.set_page(14);
    ui.set_administrator(true);
    ui.set_platform_settings(true);
    ui.set_platform_source(2);
    switch(false);
    assert_eq!(ui.get_platform_source(), 2);

    ui.set_workspace_view("prefs".into());
    ui.set_connection(2);
    ui.set_endpoint_protocol(3);
    ui.set_endpoint("127.0.0.1".into());
    ui.set_endpoint_port("7890".into());
    ui.set_guest_protocol(2);
    ui.set_guest_proxy("proxy.example".into());
    ui.set_guest_port("3128".into());
    ui.set_fnm_choice(1);
    ui.set_node_choice(2);
    ui.set_pnpm_choice(1);
    ui.set_docker_choice(1);
    for chinese in [true, false] {
        switch(chinese);
        assert_eq!(ui.get_connection(), 2);
        assert_eq!(ui.get_endpoint_protocol(), 3);
        assert_eq!(ui.get_endpoint(), "127.0.0.1");
        assert_eq!(ui.get_endpoint_port(), "7890");
        assert_eq!(ui.get_guest_protocol(), 2);
        assert_eq!(ui.get_guest_proxy(), "proxy.example");
        assert_eq!(ui.get_guest_port(), "3128");
        assert_eq!(ui.get_fnm_choice(), 1);
        assert_eq!(ui.get_node_choice(), 2);
        assert_eq!(ui.get_pnpm_choice(), 1);
        assert_eq!(ui.get_docker_choice(), 1);
    }
    ui.set_workspace_view("".into());
    ui.set_page(0);
    ui.set_setup(2);
    ui.set_docker_selected(true);
    ui.set_docker_source(1);
    for chinese in [true, false] {
        switch(chinese);
        assert_eq!(ui.get_docker_source(), 1);
        assert_eq!(ui.get_docker_choice(), 1);
    }
}

#[test]
fn software_settings_are_scoped_to_the_instance_and_allow_config_only_edits() {
    use wslctl_engine::{Gitea, SoftwareDraft};
    use wslctl_storage::Software;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win))).unwrap();
    let ui = Wizard::new().unwrap();
    let draft = software::connect(&ui);
    let plan = || {
        let mut result = Software::default();
        software::apply(&ui, &draft.borrow(), &mut result).then_some(result)
    };
    assert!(!ui.get_has_options());
    ui.invoke_pick("gitea".into(), true);
    assert!(ui.get_has_options());
    assert!(!ui.get_needs_git());
    let local = plan().unwrap();
    assert_eq!(local.selection.csv(), "docker,gitea");
    assert_eq!(local.sources.docker.as_deref(), Some("official"));
    assert_eq!(local.gitea, Some(Gitea::default()));
    assert_eq!(ui.get_gitea_url(), "http://localhost:3000/");
    ui.set_gitea_lan(true);
    assert!(plan().is_none());
    assert_eq!(ui.get_setup(), 2);
    ui.set_gitea_host("192.168.1.30".into());
    ui.set_gitea_web("2222".into());
    assert!(plan().is_none());
    ui.set_gitea_web("65536".into());
    assert!(plan().is_none());
    ui.set_gitea_web("8443".into());
    ui.invoke_pick("git".into(), true);
    ui.set_docker_source(1);
    let deployed = plan().unwrap();
    assert_eq!(deployed.git_credential_store, Some(true));
    assert_eq!(deployed.sources.docker.as_deref(), Some("domestic"));
    assert_eq!(ui.get_gitea_url(), "https://192.168.1.30:8443/");

    software::reset(
        &ui,
        &draft,
        SoftwareDraft::for_instance(deployed.selection.clone(), false),
    );
    software::load(&ui, &deployed);
    assert!(ui.get_gitea_installed());
    assert!(!ui.get_needs_git());
    assert_eq!(ui.get_docker_source(), 1);
    let unchanged = plan().unwrap();
    assert!(unchanged.selection.csv().is_empty());
    assert_eq!(unchanged.git_credential_store, None);
    assert_eq!(unchanged.sources.docker, None);
    ui.set_git_store(false);
    ui.set_docker_source(0);
    let edits = plan().unwrap();
    assert!(edits.selection.has("git"));
    assert!(edits.selection.has("docker"));
    assert!(!edits.selection.has("gitea"));
    assert_eq!(edits.git_credential_store, Some(false));
    assert_eq!(edits.sources.docker.as_deref(), Some("official"));

    ui.set_docker_default(1);
    ui.invoke_target_edited();
    assert!(ui.get_git_store());
    assert!(!ui.get_gitea_installed());
    assert!(ui.get_gitea_host().is_empty());
    ui.invoke_pick("docker".into(), true);
    assert_eq!(plan().unwrap().sources.docker.as_deref(), Some("domestic"));
}

#[test]
fn legacy_docker_sources_are_preserved_until_explicitly_replaced() {
    use wslctl_engine::{LEGACY_DOCKER_SOURCES, SoftwareDraft};
    use wslctl_storage::Software;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let draft = software::connect(&ui);
    let plan = || {
        let mut result = Software::default();
        assert!(software::apply(&ui, &draft.borrow(), &mut result));
        result
    };
    ui.set_page(0);
    ui.set_setup(2);
    ui.set_docker_default(1);
    let mut old = Software::default();
    old.selection.toggle("docker", true);
    for id in LEGACY_DOCKER_SOURCES {
        old.sources.docker = Some(id.into());
        software::reset(
            &ui,
            &draft,
            SoftwareDraft::for_instance(old.selection.clone(), false),
        );
        software::load(&ui, &old);
        for chinese in [true, false] {
            ui.set_chinese(chinese);
            slint::platform::update_timers_and_animations();
            assert_eq!(ui.get_docker_source(), -1);
            assert_eq!(ui.get_docker_legacy(), id);
            assert!(!plan().selection.has("docker"));
            assert_eq!(plan().sources.docker, None);
        }
        for (index, source) in [(1, "domestic"), (0, "official")] {
            software::load(&ui, &old);
            click(&ui, 522., 136.);
            if index == 1 {
                key(&ui, Key::DownArrow);
            }
            key(&ui, Key::Return);
            assert_eq!(ui.get_docker_source(), index);
            let change = plan();
            assert!(change.selection.has("docker"));
            assert_eq!(change.sources.docker.as_deref(), Some(source));
        }
        software::reset(
            &ui,
            &draft,
            SoftwareDraft::with_missing(old.selection.clone(), &["docker".into()].into()),
        );
        software::load(&ui, &old);
        assert_eq!(plan().sources.docker, old.sources.docker);
    }
    ui.invoke_target_edited();
    assert!(ui.get_docker_legacy().is_empty());
    assert_eq!(ui.get_docker_source(), 1);
}

#[test]
fn stale_review_is_separate_from_normal_removal_and_requires_fresh_consent() {
    use wslctl_windows::management::{Instance, InstanceIssue, IssueReason, Kind, Request};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    ui.set_page(8);
    let item = Instance {
        name: "已完成".into(),
        id: "stale".into(),
        location: r"D:\已停止\旧实例".into(),
        default: false,
        version: 2,
        running: false,
        kind: Kind::Unknown,
    };
    let issue = InstanceIssue {
        reason: IssueReason::MissingDirectory,
        can_cleanup: true,
        origin: Some(Kind::External),
    };
    let issues = cleanup::Issues::from([(item.id.clone(), issue)]);
    ui.set_instance_issues(serde_json::to_string(&issues).unwrap().into());
    ui.set_rows(slint::ModelRc::from(
        [InstanceRow {
            name: item.name.as_str().into(),
            cleanup_id: item.id.as_str().into(),
            ..Default::default()
        }]
        .as_slice(),
    ));
    ui.set_item_titles(slint::ModelRc::from([item.name.as_str().into()].as_slice()));
    ui.set_item_index(0);
    let all = [item.clone()];
    ui.set_recovery_blocked(true);
    click(&ui, 760., 630.);
    assert!(rx.try_recv().is_err());
    ui.set_recovery_blocked(false);
    click(&ui, 760., 630.);
    assert_eq!(rx.try_recv().unwrap(), "review-stale");
    assert_eq!(ui.get_cleanup_id(), "stale");
    ui.set_cleanup_id("".into());
    assert!(cleanup::blocked(&ui, &all));
    assert!(ui.get_management_summary().contains(&item.location));
    click(&ui, 797., 630.);
    assert_eq!(rx.try_recv().unwrap(), "review-stale");
    assert_eq!(cleanup::target(&ui, &all).unwrap().1, Kind::External);
    ui.set_page(5);
    ui.set_external(true);
    ui.set_selected(item.name.as_str().into());
    ui.set_cleanup_path(item.location.as_str().into());
    ui.set_confirmation(item.name.as_str().into());
    for (skip, consent, ready) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        ui.set_skip_backup(skip);
        ui.set_external_ack(consent);
        click(&ui, 759., 620.);
        assert_eq!(
            rx.try_recv().ok().as_deref(),
            ready.then_some("cleanup-stale")
        );
        assert_eq!(cleanup::request(&ui, &all).is_some(), ready);
    }
    assert!(
        matches!(cleanup::request(&ui, &all), Some(Request::CleanupStale {
        registration: Some(id), expected_origin: Some(Kind::External), ..
    }) if id == item.id)
    );
    ui.set_change_default(true);
    assert!(cleanup::request(&ui, &all).is_none());
    ui.set_replacement("Debian".into());
    assert!(cleanup::request(&ui, &all).is_some());
    ui.set_confirmation("other".into());
    assert!(cleanup::request(&ui, &all).is_none());
    ui.set_instance_issues("{}".into());
    assert!(cleanup::target(&ui, &all).is_none());
}

#[test]
fn removal_summary_keeps_identifiers_independent_of_the_language() {
    use wslctl_windows::i18n::Language;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win))).unwrap();
    let ui = Wizard::new().unwrap();
    ui.on_localize(|source, zh| {
        let lang = if zh {
            Language::Chinese
        } else {
            Language::English
        };
        lang.render(&source).into()
    });
    ui.set_page(5);
    let name = "已完成";
    let en = r"已完成 (internal)   D:\已停止\实例";
    let zh = r"已完成（应用内部）   D:\已停止\实例";
    ui.set_selected(name.into());
    ui.set_confirmation(name.into());
    ui.set_summary_zh(zh.into());
    ui.set_summary_en(en.into());
    for chinese in [false, true, false] {
        ui.set_chinese(chinese);
        assert_eq!(ui.get_management_summary(), if chinese { zh } else { en });
        assert_eq!(ui.get_selected(), name);
        assert_eq!(ui.get_confirmation(), name);
    }
    ui.set_report("失败".into());
    assert_eq!(ui.get_management_summary(), "Failed");
}

#[test]
fn settings_test_buttons_validate_routes_and_reset_clears_stale_results() {
    use slint::Model;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    preferences::connect(&ui);
    ui.show().unwrap();
    ui.invoke_preferences("open".into());
    assert_eq!(ui.get_workspace_view(), "prefs");
    assert_eq!(ui.get_readings().row_count(), 6);
    assert!(ui.get_endpoint().is_empty());
    ui.set_connection(2);
    ui.set_endpoint("invalid".into());
    ui.invoke_preferences("apt-test".into());
    assert!(!ui.get_testing());
    assert_eq!(ui.get_readings().row_data(0).unwrap(), "failed");
    // Direct mode ignores both old fields, even if they held an invalid draft.
    ui.set_guest_proxy("invalid".into());
    ui.set_connection(1);
    ui.invoke_preferences("route-changed".into());
    assert!(ui.get_readings().row_data(0).unwrap().is_empty());
    ui.invoke_preferences("node-test".into());
    assert!(ui.get_testing());
    ui.invoke_preferences("pnpm-test".into());
    ui.invoke_preferences("node-changed".into());
    assert!(ui.get_testing());
    assert_eq!(ui.get_readings().row_data(3).unwrap(), "…");
    ui.invoke_preferences("pnpm-changed".into());
    assert!(!ui.get_testing());
    assert!(ui.get_readings().row_data(2).unwrap().is_empty());
    ui.set_apt_choice(1);
    ui.invoke_preferences("reset".into());
    assert_eq!(ui.get_apt_choice(), 0);
    assert!(ui.get_guest_proxy().is_empty());
    assert!(ui.get_readings().iter().all(|r| r.is_empty()));
    assert_eq!(ui.get_connection(), 0);
    ui.invoke_preferences("close".into());
    assert!(ui.get_system_endpoint().is_empty());
}

#[test]
fn network_detection_is_informational_even_when_unknown_or_busy() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_nat_state("unknown".into());
    ui.set_nat_configured("default".into());
    ui.set_nat_actual("unknown".into());
    ui.set_page(3);
    ui.set_rows(slint::ModelRc::from(
        [InstanceRow {
            allowed: true,
            keys: true,
            name: "Work".into(),
            ..Default::default()
        }]
        .as_slice(),
    ));
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    let (send, started) = std::sync::mpsc::channel();
    ui.on_start_instance(move |name| send.send(name.to_string()).unwrap());
    for busy in [true, false] {
        ui.set_nat_busy(busy);
        click(&ui, 70., 167.);
        assert_eq!(rx.try_recv().unwrap(), "install");
        click(&ui, 70., 237.);
        assert_eq!(rx.try_recv().unwrap(), "removals");
        click(&ui, 573., 198.);
        assert!(started.try_recv().is_err());
        click(&ui, 855., 198.);
        assert_eq!(ui.get_panel(), "instance");
        click(&ui, 340., 492.);
        assert_eq!(started.try_recv().unwrap(), "Work");
    }
    click(&ui, 855., 198.);
    click(&ui, 344., 420.);
    assert_eq!(rx.try_recv().unwrap(), "review-backup");
    ui.set_page(16);
    ui.set_item_titles(slint::ModelRc::from(["Work".into()].as_slice()));
    ui.set_item_index(0);
    ui.set_checked_count(1);
    click(&ui, 789., 626.);
    assert_eq!(rx.try_recv().unwrap(), "backup");
    assert!(ui.get_support_op().is_empty());
    ui.set_rows(slint::ModelRc::from(
        [InstanceRow {
            running: true,
            allowed: true,
            name: "Work".into(),
            ..Default::default()
        }]
        .as_slice(),
    ));
    click(&ui, 789., 626.);
    assert_eq!(ui.get_support_op(), "backup");
    click(&ui, 540., 355.);
    assert_eq!(
        ui.get_support_op(),
        "backup",
        "clicking inside a modal should not dismiss it"
    );
    click(&ui, 55., 100.);
    assert!(ui.get_support_op().is_empty());
    assert!(rx.try_recv().is_err());
    click(&ui, 70., 201.);
    assert_eq!(rx.try_recv().unwrap(), "backups");
}

#[test]
fn network_dialog_applies_only_explicit_choices_and_keeps_known_modes_usable() {
    use wslctl_windows::nat::Status;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(3);
    nat::connect(&ui);
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    for (actual, state) in [
        ("mirrored", "verified"),
        ("nat", "fallback"),
        ("none", "verified"),
        ("bridged", "verified"),
        ("virtioproxy", "fallback"),
        ("consomme", "verified"),
        ("nat", "restart"),
    ] {
        let configured = if state == "verified" {
            actual
        } else {
            "mirrored"
        };
        nat::display(
            &ui,
            Ok(Status {
                configured: configured.into(),
                actual: Some(actual.into()),
                recommended: "mirrored",
                state,
                candidate: Some("Work".into()),
                candidate_id: Some("{01234567-89ab-cdef-0123-456789abcdef}".into()),
            }),
        );
        assert!(ui.get_panel().is_empty());
        click(&ui, 70., 167.);
        assert_eq!(rx.try_recv().unwrap(), "install");
    }
    click(&ui, 709., 22.);
    assert_eq!(ui.get_panel(), "nat");
    let (cmd, ops) = std::sync::mpsc::channel();
    ui.on_nat_action(move |op| cmd.send(op.to_string()).unwrap());
    slint::platform::update_timers_and_animations();
    assert_eq!(ui.get_nat_selection(), 1);
    for (i, mode) in ["auto", "mirrored", "nat", "virtioproxy", "none", "bridged"]
        .iter()
        .enumerate()
    {
        ui.set_nat_selection(i as i32);
        select_language(&ui, i % 2 == 0);
        assert_eq!(ui.get_nat_selection(), i as i32);
        assert!(ops.try_recv().is_err());
        click(&ui, 675., 537.);
        assert_eq!(ops.try_recv().unwrap(), format!("apply:{mode}"));
    }
    ui.set_nat_selection(1);
    ui.set_nat_recommended("nat".into());
    click(&ui, 675., 537.);
    assert_eq!(ops.try_recv().unwrap(), "apply:mirrored");
    click(&ui, 570., 537.);
    assert_eq!(ops.try_recv().unwrap(), "refresh");
    click(&ui, 40., 175.);
    assert_eq!(ops.try_recv().unwrap(), "close");
}

#[test]
fn network_dialog_at_minimum_size_keeps_verify_and_apply_separate() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(500, 340));
    ui.show().unwrap();
    let (cmd, ops) = std::sync::mpsc::channel();
    ui.on_nat_action(move |op| cmd.send(op.to_string()).unwrap());
    nat::display(
        &ui,
        Ok(wslctl_windows::nat::Status {
            configured: "default".into(),
            actual: None,
            recommended: "nat",
            state: "stopped",
            candidate: Some("Work".into()),
            candidate_id: Some("{01234567-89ab-cdef-0123-456789abcdef}".into()),
        }),
    );
    assert!(ui.get_panel().is_empty());
    assert_eq!(
        ui.get_nat_candidate_id(),
        "{01234567-89ab-cdef-0123-456789abcdef}"
    );
    ui.set_panel("nat".into());
    click(&ui, 410., 260.);
    assert_eq!(ops.try_recv().unwrap(), "apply:auto");
    click(&ui, 289., 260.);
    assert_eq!(ops.try_recv().unwrap(), "verify");
    click(&ui, 168., 260.);
    assert_eq!(ops.try_recv().unwrap(), "refresh");
    click(&ui, 56., 260.);
    assert_eq!(ops.try_recv().unwrap(), "close");
}

#[test]
fn restart_all_confirms_only_the_displayed_targets() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(3);
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    click(&ui, 710., 80.);
    assert!(ui.get_support_op().is_empty());
    ui.set_restart_targets("Work\nLab".into());
    ui.set_snapshot("before".into());
    click(&ui, 710., 80.);
    assert_eq!(ui.get_support_op(), "restart-instances");
    assert_eq!(ui.get_support_name(), "Work\nLab");
    key(&ui, Key::Escape);
    assert!(ui.get_support_op().is_empty());
    assert!(rx.try_recv().is_err());
    click(&ui, 710., 80.);
    ui.set_snapshot("after".into());
    click(&ui, 615., 466.);
    assert_eq!(ui.get_restart_snapshot(), "before");
    assert_eq!(rx.try_recv().unwrap(), "restart-instances");
    assert!(!ui.get_restart_modal());
}

#[test]
fn fullscreen_shortcuts_respect_modals_and_keep_drafts() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_distro("My-draft".into());
    key(&ui, Key::F11);
    assert!(ui.window().is_fullscreen());
    ui.set_support_op("stop".into());
    slint::platform::update_timers_and_animations();
    key(&ui, Key::Escape);
    assert!(ui.get_support_op().is_empty());
    assert!(ui.window().is_fullscreen());
    key(&ui, Key::Escape);
    assert!(!ui.window().is_fullscreen());
    click(&ui, 411., 235.);
    key(&ui, Key::F11);
    assert!(ui.window().is_fullscreen());
    key(&ui, Key::F11);
    assert!(!ui.window().is_fullscreen());
    key(&ui, Key::Escape);
    assert_eq!(ui.get_distro(), "My-draft");
}

#[test]
fn settings_proxy_fields_and_fnm_branches_follow_the_layout() {
    use slint::Rgb8Pixel;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    preferences::connect(&ui);
    ui.show().unwrap();
    ui.invoke_preferences("open".into());
    ui.set_connection(2);
    ui.set_endpoint("127.0.0.1".into());
    ui.set_endpoint_port("1080".into());
    ui.set_guest_proxy("proxy.example".into());
    ui.set_guest_port("3128".into());

    for (width, height, scale_factor, chinese, bundled, protocol) in [
        (960, 680, 1., true, false, 0),
        (960, 680, 1., false, true, 1),
        (1366, 768, 1., true, true, 4),
        (1920, 1080, 1., false, false, 0),
        (1920, 1080, 1.25, true, false, 2),
        (2560, 1440, 1.5, false, true, 3),
        (3840, 2160, 2., true, true, 0),
    ] {
        ui.window()
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
        win.set_size(slint::PhysicalSize::new(width, height));
        ui.set_chinese(chinese);
        ui.set_has_bundle(bundled);
        ui.set_fnm_choice(i32::from(bundled));
        ui.set_node_choice(if bundled { 6 } else { 0 });
        ui.set_pnpm_choice(if bundled { 6 } else { 0 });
        ui.set_guest_protocol(protocol);
        if width == 1920 && scale_factor == 1. {
            key(&ui, Key::F11);
            assert!(ui.window().is_fullscreen());
        }
        slint::platform::update_timers_and_animations();
        let mut frame = vec![Rgb8Pixel::default(); (width * height) as usize];
        win.draw_if_needed(|renderer| {
            renderer.render(&mut frame, width as usize);
        });

        // Inspect the two elbows and their shared vertical stroke in the
        // rendered frame, independently of font metrics and form offsets.
        let branch = Rgb8Pixel::new(0x9c, 0xb2, 0xc4);
        let mut elbows = vec![];
        let mut stem = vec![];
        for (y, line) in frame.chunks_exact(width as usize).enumerate() {
            let hits = line.iter().filter(|&&p| p == branch).count();
            if hits != 0 {
                stem.push(y);
            }
            if hits >= 8 && elbows.last().is_none_or(|last| y > last + 2) {
                elbows.push(y);
            }
        }
        assert_eq!(elbows.len(), 2, "{width} × {height}, {scale_factor}×");
        let pitch = (elbows[1] - elbows[0]) as f32 / scale_factor;
        assert!((30.5..=48.5).contains(&pitch), "{pitch}");
        assert!(stem.windows(2).all(|rows| rows[1] == rows[0] + 1));
        assert!(stem[0] < elbows[0] && *stem.last().unwrap() <= elbows[1] + 2);

        if width == 960 {
            // The second row starts at y=248 in the minimum settings viewport.
            for x in [600, 870] {
                let border =
                    (248..282).any(|y| frame[y * 960 + x] == Rgb8Pixel::new(0xd4, 0xdf, 0xe8));
                assert_eq!(border, protocol != 0);
            }
        }
        assert_eq!(ui.get_guest_proxy(), "proxy.example");
        assert_eq!(ui.get_guest_port(), "3128");
        if ui.window().is_fullscreen() {
            key(&ui, Key::Escape);
        }
    }
}

#[test]
fn resized_pages_keep_actions_aligned_to_the_available_space() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    for (w, h) in [
        (1366, 768),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
        (960, 680),
    ] {
        win.set_size(slint::PhysicalSize::new(w, h));
        ui.set_page(3);
        click(&ui, w as f32 - 103., 79.);
        assert_eq!(rx.try_recv().unwrap(), "refresh");
        ui.set_page(10);
        click(&ui, w as f32 - 103., 75.);
        assert_eq!(rx.try_recv().unwrap(), "apps");
        ui.set_page(14);
        ui.set_platform_state(PlatformState::Ready);
        click(&ui, 300., h as f32 - 46.);
        assert_eq!(rx.try_recv().unwrap(), "refresh");
    }
}

#[test]
fn large_backup_picker_keeps_an_explicit_selection_and_navigation_cancels_checks() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    ui.set_page(4);
    let names = (0..2000)
        .map(|i| slint::SharedString::from(format!("Debian-{i}")))
        .collect::<Vec<_>>();
    ui.set_item_titles(slint::ModelRc::from(names.as_slice()));
    ui.set_item_index(1800);
    let selected = Rc::new(Cell::new(-1));
    let got = selected.clone();
    ui.on_pick_item(move |i| got.set(i));
    click(&ui, 505., 134.);
    key(&ui, Key::DownArrow);
    key(&ui, Key::Return);
    assert_eq!(selected.get(), 1801);
    ui.set_page(12);
    ui.set_network_report("WSL\n".repeat(500).into());
    ui.set_scanning(true);
    ui.set_can_cancel_probe(true);
    let (tx, rx) = std::sync::mpsc::channel();
    let cancel = tx.clone();
    ui.on_cancel_probe(move || cancel.send("cancel".to_string()).unwrap());
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    click(&ui, 75., 130.);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["cancel", "refresh"]);
}
