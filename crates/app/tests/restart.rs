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
#[path = "../src/gui/distribution.rs"]
mod distribution;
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

#[test]
fn platform_gate_restart_retry_and_catalog_errors() {
    use slint::Model;
    use wslctl_windows::{Failure, runtime::Action};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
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
    click(800., 615.);
    assert!(rx.try_recv().is_err());
    catalog::detected(&ui, Action::Install);
    catalog::finish(&ui, error("library.runtime-missing"));
    assert!(!ui.get_chinese());
    assert_eq!(ui.get_platform_title(), "Install the WSL runtime");
    let (changes, switched) = std::sync::mpsc::channel();
    ui.on_language_changed(move |chinese| changes.send(chinese).unwrap());
    click(904., 14.);
    assert!(switched.try_recv().unwrap());
    assert!(ui.get_chinese());
    assert!(ui.get_platform_title().contains("安装"));
    assert!(!ui.get_selecting());
    assert!(ui.get_can_prepare());
    click(800., 615.);
    assert_eq!(rx.try_recv().unwrap(), "elevate");
    ui.set_administrator(true);
    click(800., 615.);
    assert_eq!(rx.try_recv().unwrap(), "prepare");
    ui.set_scanning(true);
    click(800., 615.);
    assert!(rx.try_recv().is_err());
    ui.set_scanning(false);
    let hint = catalog::restart_hint(true, true, true, true);
    assert!(hint.contains("自动返回"));
    assert!(catalog::restart_hint(false, false, false, true).contains("未能登记"));
    assert!(catalog::restart_hint(true, true, false, false).contains("同一程序"));
    ui.set_restart_hint(hint.into());
    ui.set_platform_state(PlatformState::Restart);
    assert!(!ui.get_can_prepare() && !ui.get_selecting());
    click(800., 615.);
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
    click(800., 615.);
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
    click(846., 282.);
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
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
    click(800., 615.);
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
    click(800., 615.);
    assert_eq!(applies.get(), 1);
    ui.set_querying(true);
    click(804., 220.);
    assert_eq!(ui.get_library_mode(), 2);
    ui.set_disks(slint::ModelRc::from(
        [r"D:\WSL\old\ext4.vhdx".into()].as_slice(),
    ));
    ui.set_library_index(0);
    click(800., 615.);
    assert_eq!(applies.get(), 1);
    click(252., 495.);
    click(800., 615.);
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
        click(742., 284.);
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
    click(550., 284.);
    assert_eq!(key_rx.try_recv().unwrap(), "Ubuntu-lab");
    ui.set_panel("keys".into());
    click(685., 575.);
    assert!(key_rx.try_recv().is_err());
    click(505., 575.);
    assert_eq!(key_rx.try_recv().unwrap(), "inspect");
    ui.set_key_binding("opaque".into());
    click(685., 575.);
    assert_eq!(key_rx.try_recv().unwrap(), "apply");
    ui.set_key_authorized(true);
    click(685., 575.);
    assert!(key_rx.try_recv().is_err());
    ui.set_panel("".into());
    for (page, x) in [(3, 675.), (8, 801.)] {
        ui.set_page(page);
        click(x, 284.);
        assert_eq!(ui.get_support_op(), "stop");
        assert!(rx.try_recv().is_err());
        click(462., 417.);
        assert!(ui.get_support_op().is_empty());
        assert!(rx.try_recv().is_err());
        click(x, 284.);
        click(615., 417.);
        assert_eq!(rx.try_recv().unwrap(), ("stop".into(), "Ubuntu-lab".into()));
    }
    ui.set_guest_name("Debian-wslctl".into());
    ui.set_guest_id("id".into());
    ui.set_page(9);
    click(442., 497.);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("open".into(), "Debian-wslctl".into())
    );
    ui.set_page(15);
    ui.set_guest_conflict(true);
    click(449., 455.);
    assert_eq!(ui.get_support_op(), "skip");
    click(462., 417.);
    assert!(rx.try_recv().is_err());
    click(576., 565.);
    assert_eq!(
        rx.try_recv().unwrap(),
        ("removals".into(), "Debian-wslctl".into())
    );
}
#[test]
fn online_debian_picker_requires_fresh_confirmation_and_preserves_pause_and_reports() {
    use std::sync::mpsc;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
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
    click(618., 491.);
    assert_eq!(exports.get(), 1);
    click(722., 410.);
    assert_eq!(first.try_recv().unwrap(), Some(0));
    ui.invoke_answer_distribution(true);
    assert!(first.try_recv().is_err());
    let unique = show(&["Debian-13"], None);
    assert!(!ui.get_distribution_placeholder());
    assert!(unique.try_recv().is_err());
    click(722., 410.);
    assert_eq!(unique.try_recv().unwrap(), Some(0));
    let saved = show(&["Debian", "Debian-14"], Some("Debian-14"));
    click(722., 410.);
    assert_eq!(saved.try_recv().unwrap(), Some(1));
    let refresh = show(&["Debian", "Debian-14"], None);
    click(411., 410.);
    assert_eq!(refresh.try_recv().unwrap(), None);
    assert!(!ui.get_choosing_distribution());
    let missing = show(&["Debian"], Some("Debian-14"));
    assert!(ui.get_distribution_placeholder());
    assert!(ui.get_distribution_guidance().contains("重新选择"));
    click(722., 410.);
    ui.invoke_answer_distribution(false);
    assert!(missing.try_recv().is_err());
    ui.set_distribution_index(1);
    click(722., 410.);
    assert_eq!(missing.try_recv().unwrap(), Some(0));
    let paused = show(&["Debian-14", "Debian"], None);
    let weak = ui.as_weak();
    ui.on_pause_install(move || weak.unwrap().set_pausing(true));
    click(761., 566.);
    assert!(ui.get_pausing());
    click(722., 410.);
    ui.invoke_answer_distribution(true);
    distribution::clear(&ui);
    ui.set_pausing(false);
    ui.invoke_answer_distribution(false);
    assert_eq!(paused.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let reordered = show(&["Debian-14", "Debian"], None);
    click(722., 410.);
    assert_eq!(reordered.try_recv().unwrap(), Some(1));
}

#[test]
fn runtime_choices_pause_and_name_validation_are_independent() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
    let weak = ui.as_weak();
    ui.on_refresh_name(move || weak.unwrap().set_distro("Debian-1234abcd".into()));
    click(525., 181.);
    assert_eq!(ui.get_distro(), "Debian-1234abcd");
    let started = Rc::new(Cell::new(false));
    let flag = started.clone();
    ui.on_start(move || flag.set(true));
    ui.set_distro_error("已占用".into());
    click(745., 566.);
    assert!(!started.get());
    ui.set_distro_error("".into());
    click(745., 566.);
    assert!(started.get());

    ui.set_page(1);
    ui.set_choosing_runtime(true);
    let answer = Rc::new(Cell::new(-1));
    let out = answer.clone();
    ui.on_answer_runtime(move |n| out.set(n));
    for (n, x) in [(0, 410.), (1, 550.), (2, 720.)] {
        click(x, 410.);
        assert_eq!(answer.get(), n);
    }
    ui.set_pausing(true);
    click(410., 410.);
    assert_eq!(answer.get(), 2);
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for e in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(e)
        }
        slint::platform::update_timers_and_animations();
    };
    let key = |k: Key| {
        for e in [
            WindowEvent::KeyPressed { text: k.into() },
            WindowEvent::KeyReleased { text: k.into() },
        ] {
            ui.window().dispatch_event(e)
        }
        slint::platform::update_timers_and_animations();
    };
    ui.set_page(1);
    ui.set_can_pause(true);
    let weak = ui.as_weak();
    ui.on_pause_install(move || weak.unwrap().set_pausing(true));
    click(761., 566.);
    assert!(ui.get_pausing());
    ui.set_pausing(false);
    let discarded = Rc::new(Cell::new(0));
    let n = discarded.clone();
    ui.on_discard_progress(move || n.set(n.get() + 1));
    ui.set_saved_token("token".into());
    ui.set_resuming(true);
    ui.set_page(0);
    click(394., 569.);
    assert!(ui.get_discard_modal());
    key(Key::Escape);
    assert!(!ui.get_discard_modal());
    ui.set_page(2);
    click(397., 569.);
    assert!(ui.get_discard_modal());
    key(Key::Return);
    assert!(!ui.get_discard_modal());
    assert_eq!(discarded.get(), 0);
    click(397., 569.);
    click(614., 419.);
    assert_eq!(discarded.get(), 1);
    ui.set_discard_modal(false);
    ui.set_saved_token("".into());
    ui.set_resuming(false);
    ui.set_page(1);
    let exports = Rc::new(Cell::new(0));
    let count = exports.clone();
    ui.on_open_report(move || count.set(count.get() + 1));
    click(618., 491.);
    assert_eq!(exports.get(), 1);
    ui.set_exporting(true);
    click(618., 491.);
    assert_eq!(exports.get(), 1);
    ui.set_exporting(false);
    ui.set_page(2);
    click(82., 635.);
    assert!(!ui.get_restart_modal());
    ui.set_restart_hint("resume".into());
    ui.set_restart_modal(true);
    slint::platform::update_timers_and_animations();
    key(Key::Return);
    assert!(!ui.get_restart_modal(), "default action must defer");
    click(82., 635.);
    assert!(ui.get_restart_modal());
    key(Key::Escape);
    assert!(!ui.get_restart_modal());
    click(82., 635.);
    click(447., 445.);
    assert!(!ui.get_restart_modal());
    ui.set_page(3);
    ui.set_reboot(false);
    ui.set_busy(true);
    click(83., 635.);
    assert!(!ui.get_restart_modal());
    ui.set_busy(false);
    click(83., 635.);
    assert!(ui.get_restart_modal());
    click(665., 232.);
    assert!(!ui.get_restart_modal());
    assert_eq!(calls.get(), 0);
    click(83., 635.);
    click(610., 445.);
    click(610., 445.);
    assert_eq!(calls.get(), 1);
    ui.set_restarting(false);
    ui.set_restart_error("failed".into());
    click(610., 445.);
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
    let prefs = actions.clone();
    ui.on_preferences(move |a| prefs.borrow_mut().push(a.to_string()));
    let routes = [
        "refresh", "install", "archives", "removals", "apps", "doctor", "reports", "recovery",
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
            for y in [132., 168., 203., 238., 302., 396., 431., 466.] {
                click(72., y);
            }
            assert_eq!(
                actions.borrow().as_slice(),
                routes,
                "page {page} admin {administrator}"
            );
            actions.borrow_mut().clear();
            click(70., 337.);
            assert_eq!(actions.borrow().as_slice(), ["open"]);
            actions.borrow_mut().clear();
            click(70., 504.);
            assert_eq!(ui.get_panel(), "about");
            ui.set_panel("".into());
        }
        ui.set_page(1);
        click(72., 187.);
        ui.set_page(3);
        ui.set_busy(true);
        click(72., 237.);
        ui.set_busy(false);
        ui.set_scanning(true);
        click(72., 264.);
        ui.set_scanning(false);
        assert!(actions.borrow().is_empty());
        click(78., 585.);
        assert_eq!(ui.get_elevation_modal(), !administrator);
        if !administrator {
            click(72., 187.);
            click(459., 419.);
            assert!(!ui.get_elevation_modal());
            assert!(actions.borrow().is_empty());
            click(78., 585.);
            click(607., 419.);
            assert_eq!(actions.borrow().as_slice(), ["elevate"]);
            actions.borrow_mut().clear();
        }
    }
    ui.set_page(9);
    ui.set_recovery_blocked(true);
    click(439., 569.);
    assert!(!ui.get_discard_modal());
    ui.set_recovery_token("confirmed-record".into());
    click(439., 569.);
    assert!(ui.get_discard_modal());
    click(447., 418.);
    assert!(!ui.get_discard_modal());
    click(714., 568.);
    assert!(actions.borrow().is_empty());
    click(714., 496.);
    assert_eq!(actions.borrow().as_slice(), ["snapshot"]);
    actions.borrow_mut().clear();
    ui.set_recovery_blocked(false);
    ui.set_page(7);
    click(764., 226.);
    click(764., 344.);
    click(764., 568.);
    assert_eq!(actions.borrow().as_slice(), ["snapshot", "diagnostics"]);
    actions.borrow_mut().clear();
    ui.set_page(3);
    ui.set_checked_count(1);
    ui.set_software_ready(true);
    click(569., 571.);
    click(759., 571.);
    assert_eq!(actions.borrow().as_slice(), ["software", "backup"]);
    actions.borrow_mut().clear();
    ui.set_page(8);
    ui.set_snapshot("[]".into());
    click(759., 571.);
    assert_eq!(actions.borrow().as_slice(), ["purge"]);
    actions.borrow_mut().clear();
    for count in [0, 1, 2] {
        ui.set_checked_count(count);
        click(564., 571.);
    }
    assert_eq!(actions.borrow().as_slice(), ["remove", "batch-remove"]);
    actions.borrow_mut().clear();
    ui.set_resuming(true);
    ui.set_snapshot("[]".into());
    click(596., 571.);
    click(759., 571.);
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
    click(635., 114.);
    assert_eq!(ui.get_dev_count(), "5/14");
    assert_eq!(ui.get_tool_count(), "0/18");
    ui.set_git_email("dev@example.org".into());
    click(457., 113.);
    assert!(ui.get_utilities());
    click(740., 114.);
    assert_eq!(ui.get_tool_count(), "18/18");
    assert_eq!(ui.get_total(), 23);
    ui.set_distro("Test-WSL".into());
    ui.set_location(r"D:\实例\Test-WSL".into());
    ui.set_source_choice(1);
    for (x, chinese) in [(904., true), (840., false)] {
        click(x, 14.);
        assert_eq!(ui.get_chinese(), chinese);
        assert_eq!(ui.get_distro(), "Test-WSL");
        assert_eq!(ui.get_location(), r"D:\实例\Test-WSL");
        assert_eq!(ui.get_source_choice(), 1);
        assert_eq!(ui.get_git_email(), "dev@example.org");
        assert_eq!(ui.get_total(), 23);
        assert!(ui.get_utilities());
    }
    ui.set_source_choice(0);
    click(852., 114.);
    assert_eq!(ui.get_dev_count(), "5/14");
    assert_eq!(ui.get_tool_count(), "0/18");
    assert_eq!(ui.get_git_email(), "dev@example.org");
    click(635., 114.);
    assert_eq!(ui.get_total(), 11);
    click(294., 113.);
    click(852., 114.);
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
    click(741., 570.);
    assert_eq!(starts.get(), 0);
    ui.set_user("developer".into());
    ui.invoke_validate_user(ui.get_user());
    click(741., 570.);
    assert_eq!(starts.get(), 1);
    ui.set_page(2);
    ui.set_saved_token("test".into());
    ui.set_problem(true);
    ui.set_can_switch_source(true);
    click(632., 79.);
    assert_eq!(ui.get_page(), 13);
    assert_eq!(ui.get_new_source(), 1);
    assert_eq!(ui.get_source_choice(), 0);
    click(366., 566.);
    assert_eq!(ui.get_page(), 2);
    ui.set_can_switch_source(false);
    ui.set_can_rename(true);
    click(630., 80.);
    assert_eq!(ui.get_page(), 13);
    ui.invoke_validate_user("users".into());
    assert!(!ui.get_repair_error().is_empty());
    ui.invoke_validate_user("dev".into());
    assert!(ui.get_repair_error().is_empty());
    ui.set_page(9);
    ui.set_can_rename(false);
    ui.set_can_migrate(true);
    click(733., 384.);
    assert_eq!(ui.get_page(), 13);
    assert_eq!(ui.get_return_page(), 9);
    click(366., 566.);
    assert_eq!(ui.get_page(), 9);
    ui.set_keep_migration_source(true);
    for saved in [1, 2] {
        ui.set_new_source(saved);
        click(733., 384.);
        assert_eq!(ui.get_page(), 13);
        assert_eq!(ui.get_new_source(), saved);
        click(366., 566.);
        assert_eq!(ui.get_page(), 9);
    }
    ui.set_page(6);
    let probes = Rc::new(Cell::new(0));
    let count = probes.clone();
    ui.on_network_probe(move || count.set(count.get() + 1));
    click(562., 568.);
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
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
        slint::platform::update_timers_and_animations();
    };
    // Only Zsh is required when enabling suggestions.
    click(245., 248.);
    assert_eq!(ui.get_dev_count(), "2/14");
    assert!(!ui.get_needs_git());
    click(245., 248.);
    assert_eq!(ui.get_total(), 0);
    for (delta_x, delta_y) in [(-800., 0.), (0., -800.)] {
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(190., 288.),
            delta_x,
            delta_y,
        });
        slint::platform::update_timers_and_animations();
    }
    click(580., 405.);
    assert_eq!(clicks.get(), 1);
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.set_page(11);
    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let events = actions.clone();
    ui.on_manage(move |event| events.borrow_mut().push(event.to_string()));
    ui.set_recovery_blocked(true);
    click(800., 613.);
    assert!(actions.borrow().is_empty());
    ui.set_recovery_blocked(false);
    click(312., 613.);
    assert_eq!(actions.borrow().as_slice(), ["apps"]);
    click(800., 613.);
    assert_eq!(actions.borrow().as_slice(), ["apps", "upgrade-agent"]);
}

#[test]
fn offline_offer_is_explicit_and_settings_do_not_answer_the_installer() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    ui.show().unwrap();
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        for e in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(e);
        }
        slint::platform::update_timers_and_animations();
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let weak = ui.as_weak();
    ui.on_preferences(move |op| {
        let ui = weak.upgrade().unwrap();
        ui.set_panel(
            match op.as_str() {
                "open" => "prefs",
                "close" => "",
                _ => panic!("unexpected preference action"),
            }
            .into(),
        );
    });
    let answers = tx.clone();
    ui.on_answer_software(move |answer| answers.send(answer.to_string()).unwrap());
    ui.on_manage(move |op| tx.send(op.to_string()).unwrap());
    ui.set_page(1);
    ui.set_software_question(true);
    ui.set_offer_offline(true);
    ui.set_allow_skip(true);
    ui.set_software_name("fnm".into());
    ui.set_fraction(0.4);
    for (x, chinese) in [(904., true), (840., false)] {
        click(x, 14.);
        assert_eq!(ui.get_chinese(), chinese);
        assert_eq!(ui.get_page(), 1);
        assert_eq!(ui.get_fraction(), 0.4);
        assert!(ui.get_software_question() && ui.get_offer_offline());
        assert!(rx.try_recv().is_err());
    }
    click(260., 432.);
    assert_eq!(ui.get_panel(), "prefs");
    click(286., 490.);
    assert!(rx.try_recv().is_err());
    click(750., 68.);
    assert_eq!(ui.get_panel(), "");
    assert!(ui.get_offer_offline());
    click(286., 490.);
    assert_eq!(rx.try_recv().unwrap(), "builtin");
    click(496., 490.);
    assert!(!ui.get_offer_offline());
    assert!(rx.try_recv().is_err());
    ui.set_offer_online(true);
    for (x, action) in [
        (250., "retry"),
        (390., "online"),
        (540., "skip"),
        (690., "pause"),
    ] {
        click(x, 490.);
        assert_eq!(rx.try_recv().unwrap(), action);
    }
    ui.set_allow_skip(false);
    click(540., 490.);
    assert!(rx.try_recv().is_err());
    ui.set_software_question(false);
    ui.set_page(2);
    ui.set_pending_list("fnm".into());
    click(389., 571.);
    assert_eq!(rx.try_recv().unwrap(), "deferred");
    click(562., 571.);
    assert_eq!(rx.try_recv().unwrap(), "enter");
    ui.set_administrator(true);
    click(562., 571.);
    assert_eq!(rx.try_recv().unwrap(), "refresh");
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
    let english = keys(include_str!("../../../locales/en/gui.slint"));
    assert!(!english.is_empty());
    assert_eq!(
        english,
        keys(include_str!("../../../locales/zh-CN/gui.slint"))
    );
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
        let position = slint::LogicalPosition::new(if chinese { 904. } else { 840. }, 14.);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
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

    ui.set_panel("prefs".into());
    ui.set_connection(2);
    ui.set_endpoint("http://127.0.0.1:7890".into());
    ui.set_fnm_choice(1);
    ui.set_node_choice(2);
    ui.set_pnpm_choice(1);
    ui.set_docker_choice(2);
    for chinese in [true, false] {
        switch(chinese);
        assert_eq!(ui.get_connection(), 2);
        assert_eq!(ui.get_endpoint(), "http://127.0.0.1:7890");
        assert_eq!(ui.get_fnm_choice(), 1);
        assert_eq!(ui.get_node_choice(), 2);
        assert_eq!(ui.get_pnpm_choice(), 1);
        assert_eq!(ui.get_docker_choice(), 2);
    }
    ui.set_panel("".into());
    ui.set_page(0);
    ui.set_setup(2);
    ui.set_docker_selected(true);
    ui.set_docker_source(1);
    for chinese in [true, false] {
        switch(chinese);
        assert_eq!(ui.get_docker_source(), 1);
        assert_eq!(ui.get_docker_choice(), 2);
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
    ui.set_docker_source(2);
    let deployed = plan().unwrap();
    assert_eq!(deployed.git_credential_store, Some(true));
    assert_eq!(deployed.sources.docker.as_deref(), Some("1ms"));
    assert_eq!(ui.get_gitea_url(), "https://192.168.1.30:8443/");

    software::reset(
        &ui,
        &draft,
        SoftwareDraft::for_instance(deployed.selection.clone(), false),
    );
    software::load(&ui, &deployed);
    assert!(ui.get_gitea_installed());
    assert!(!ui.get_needs_git());
    assert_eq!(ui.get_docker_source(), 2);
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
    assert_eq!(plan().unwrap().sources.docker.as_deref(), Some("daocloud"));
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
