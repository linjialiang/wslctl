use super::{
    Wizard,
    software::{docker_choice, docker_source},
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use wslctl_engine::{AptSource, MIRRORS, PNPM_MIRRORS, Sources};
use wslctl_windows::{
    Result,
    management::Instance,
    mirrors,
    preferences::{self as prefs, Mode, Settings},
};

fn system_display(ui: &Wizard, route: Result<prefs::Routing>) {
    use prefs::Routing::*;
    let (source, address) = match route {
        Ok(Static(addr)) => ("windows", addr),
        Ok(Environment(addr)) => ("env", addr),
        Ok(Script(addr)) => ("pac", addr.unwrap_or_default()),
        Ok(Dynamic) => ("dynamic", String::new()),
        Ok(Direct) => ("none", String::new()),
        Err(_) => ("invalid", String::new()),
    };
    ui.set_system_source(source.into());
    ui.set_system_endpoint(address.into());
}

const SCHEMES: [&str; 4] = ["http", "https", "socks4", "socks5"];

fn fields(url: &str, optional: bool) -> (i32, &str, &str) {
    let Some((scheme, address)) = url.split_once("://") else {
        return (0, "", "");
    };
    let Some((host, port)) = address.rsplit_once(':') else {
        return (0, "", "");
    };
    let Some(index) = SCHEMES.iter().position(|&s| s == scheme) else {
        return (0, "", "");
    };
    (index as i32 + i32::from(optional), host, port)
}

fn endpoint(index: i32, host: &str, port: &str, optional: bool) -> Result<String> {
    // Follow host keeps the previous override in the form only. Saving and
    // probing both use an empty guest endpoint to inherit the active route.
    if optional && index == 0 {
        return Ok(String::new());
    }
    let (host, port) = (host.trim(), port.trim());
    let i = usize::try_from(index).map_err(|_| prefs::INVALID)?;
    let scheme = i
        .checked_sub(usize::from(optional))
        .and_then(|i| SCHEMES.get(i))
        .ok_or(prefs::INVALID)?;
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(prefs::INVALID);
    }
    let url = if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("{scheme}://[{host}]:{port}")
    } else {
        format!("{scheme}://{host}:{port}")
    };
    wslctl_engine::valid_proxy(&url)
        .then_some(url)
        .ok_or(prefs::INVALID)
}

fn show_proxies(ui: &Wizard, windows: &str, guest: &str) {
    let (protocol, host, port) = fields(windows, false);
    ui.set_endpoint_protocol(protocol);
    ui.set_endpoint(host.into());
    ui.set_endpoint_port(port.into());
    let (protocol, host, port) = fields(guest, true);
    ui.set_guest_protocol(protocol);
    ui.set_guest_proxy(host.into());
    ui.set_guest_port(port.into());
}

fn show(ui: &Wizard, s: Settings) {
    system_display(ui, prefs::system_preview(false));
    ui.set_connection(match s.mode {
        Mode::Manual => 2,
        Mode::Direct => 1,
        Mode::System => 0,
    });
    ui.set_apt_choice(s.apt().choice());
    show_proxies(ui, &s.windows, &s.guest);
    ui.set_has_bundle(wslctl_windows::offline::available());
    choices(ui, &s.sources);
}

fn choices(ui: &Wizard, s: &Sources) {
    let pos = |source: &Option<String>, ids: &[&str]| match source.as_deref() {
        Some("builtin") if ui.get_has_bundle() => ids.len() as i32,
        value => ids
            .iter()
            .position(|s| Some(*s) == value)
            .unwrap_or_default() as i32,
    };
    ui.set_fnm_choice(pos(&s.fnm, &["github"]));
    ui.set_omz_choice(pos(&s.ohmyzsh, &["github"]));
    ui.set_node_choice(pos(&s.node, &MIRRORS));
    ui.set_pnpm_choice(pos(&s.pnpm, &PNPM_MIRRORS));
    ui.set_docker_choice(docker_choice(s.docker.as_deref()));
}

fn read(ui: &Wizard) -> Result<Settings> {
    let mode = match ui.get_connection() {
        0 => Mode::System,
        1 => Mode::Direct,
        2 => Mode::Manual,
        _ => return Err(prefs::INVALID),
    };
    let source = |i: i32, ids: &[&str]| {
        if ui.get_has_bundle() && i as usize == ids.len() {
            Ok(Some("builtin".into()))
        } else {
            ids.get(i as usize)
                .map(|s| Some(s.to_string()))
                .ok_or(prefs::INVALID)
        }
    };
    let s = Settings {
        mode,
        windows: if mode == Mode::Manual {
            endpoint(
                ui.get_endpoint_protocol(),
                &ui.get_endpoint(),
                &ui.get_endpoint_port(),
                false,
            )?
        } else {
            String::new()
        },
        guest: if mode != Mode::Direct {
            endpoint(
                ui.get_guest_protocol(),
                &ui.get_guest_proxy(),
                &ui.get_guest_port(),
                true,
            )?
        } else {
            String::new()
        },
        apt_official: ui.get_apt_choice() == 1,
        apt_source: Some(
            *AptSource::ONLINE
                .get(ui.get_apt_choice() as usize)
                .ok_or(prefs::INVALID)?,
        ),
        sources: Sources {
            ohmyzsh: source(ui.get_omz_choice(), &["github"])?,
            fnm: source(ui.get_fnm_choice(), &["github"])?,
            node: source(ui.get_node_choice(), &MIRRORS)?,
            pnpm: source(ui.get_pnpm_choice(), &PNPM_MIRRORS)?,
            docker: Some(docker_source(ui.get_docker_choice()).ok_or(prefs::INVALID)?),
        },
    };
    s.validate()?;
    Ok(s)
}

#[derive(Default)]
struct MirrorTest {
    timer: slint::Timer,
    generation: Cell<u64>,
    recommendation: RefCell<Sources>,
    results: RefCell<[slint::SharedString; PROBES.len()]>,
    targets: RefCell<Vec<Instance>>,
    #[cfg(windows)]
    inventory: slint::Timer,
    rows: [slint::Timer; PROBES.len()],
    tokens: [RefCell<Option<Arc<AtomicBool>>>; PROBES.len()],
    cancelled: RefCell<Arc<AtomicBool>>,
}

const PROBES: [&str; 6] = ["apt", "fnm", "node", "pnpm", "docker", "ohmyzsh"];

impl MirrorTest {
    fn update(&self, ui: &Wizard, index: Option<usize>, value: &str) {
        let mut results = self.results.borrow_mut();
        match index {
            Some(i) => results[i] = value.into(),
            None => results.fill(slint::SharedString::default()),
        }
        ui.set_readings(slint::ModelRc::new(slint::VecModel::from(results.to_vec())));
    }

    fn target(&self, ui: &Wizard) -> Result<Option<Instance>> {
        match ui.get_test_target() {
            0 => Ok(None),
            n if n > 0 => self
                .targets
                .borrow()
                .get((n - 1) as usize)
                .filter(|i| mirrors::selectable(i))
                .cloned()
                .map(Some)
                .ok_or(mirrors::TARGET_CHANGED),
            _ => Err(mirrors::TARGET_CHANGED),
        }
    }

    fn populate(&self, ui: &Wizard, items: Vec<Instance>) {
        let current = self.target(ui);
        let index = match &current {
            Ok(None) => 0,
            Ok(Some(old)) => items
                .iter()
                .position(|i| mirrors::same_target(i, old))
                .map_or(-1, |index| index as i32 + 1),
            Err(_) => -1,
        };
        if index < 0 && current.is_ok() {
            self.invalidate(ui);
            self.update(ui, None, "");
            let message = mirrors::TARGET_CHANGED.message;
            ui.set_network_message(message.into());
            ui.set_comparison(message.into());
        }
        let names = std::iter::once(slint::SharedString::default())
            .chain(items.iter().map(|i| i.name.as_str().into()))
            .collect::<Vec<_>>();
        ui.set_test_names(slint::ModelRc::new(slint::VecModel::from(names)));
        ui.set_test_selectable(items.iter().take_while(|i| mirrors::selectable(i)).count() as i32);
        ui.set_test_running(items.iter().take_while(|i| i.running).count() as i32);
        ui.set_test_target(index);
        self.targets.replace(items);
    }

    #[cfg(windows)]
    fn refresh(self: &Rc<Self>, ui: &Wizard) {
        if self.inventory.running() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(mirrors::targets());
        });
        let weak = ui.as_weak();
        let test = Rc::downgrade(self);
        self.inventory.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(80),
            move || {
                let (Some(test), Some(ui)) = (test.upgrade(), weak.upgrade()) else {
                    return;
                };
                let result = match rx.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => Err(mirrors::TARGET_CHANGED),
                };
                test.inventory.stop();
                if !matches!(ui.get_workspace_view().as_str(), "prefs" | "scores") {
                    return;
                }
                match result {
                    Ok(items) => test.populate(&ui, items),
                    Err(e) => {
                        test.populate(&ui, Vec::new());
                        if ui.get_workspace_view() == "scores" {
                            ui.set_comparison(e.message.into());
                        } else {
                            ui.set_network_message(e.message.into());
                        }
                    }
                }
            },
        );
    }

    #[cfg(not(windows))]
    fn refresh(&self, _: &Wizard) {}

    fn stop_row(&self, ui: &Wizard, index: usize) {
        self.rows[index].stop();
        if let Some(token) = self.tokens[index].take() {
            token.store(true, Ordering::Release);
        }
        ui.set_testing(self.tokens.iter().any(|t| t.borrow().is_some()));
    }
    fn probe(self: &Rc<Self>, ui: &Wizard, index: usize) {
        if self.tokens[index].borrow().is_some() {
            return;
        }
        let (settings, target) = match read(ui).and_then(|s| Ok((s, self.target(ui)?))) {
            Ok(request) => request,
            Err(e) => {
                self.update(ui, Some(index), "failed");
                ui.set_network_message(e.message.into());
                return;
            }
        };
        let action = format!("{}-test", PROBES[index]);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.tokens[index].replace(Some(cancelled.clone()));
        self.update(ui, Some(index), "…");
        ui.set_network_message("".into());
        ui.set_testing(true);
        let token = self.generation.get();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = mirrors::sample(&settings, &action, target.as_ref(), &cancelled);
            let _ = tx.send(result);
        });
        let weak = ui.as_weak();
        let test = Rc::downgrade(self);
        self.rows[index].start(
            slint::TimerMode::Repeated,
            Duration::from_millis(120),
            move || {
                let (Some(test), Some(ui)) = (test.upgrade(), weak.upgrade()) else {
                    return;
                };
                if token != test.generation.get() {
                    return;
                }
                if ui.get_workspace_view() != "prefs" {
                    test.invalidate(&ui);
                    return;
                }
                let result = match rx.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => Err(mirrors::UNAVAILABLE),
                };
                test.stop_row(&ui, index);
                if let Err(e) = result {
                    ui.set_network_message(e.message.into());
                    if e.reason == mirrors::TARGET_CHANGED.reason {
                        test.refresh(&ui);
                    }
                }
                test.update(&ui, Some(index), result.as_deref().unwrap_or("failed"));
            },
        );
    }
    fn invalidate(&self, ui: &Wizard) {
        self.cancelled.take().store(true, Ordering::Relaxed);
        self.timer.stop();
        for index in 0..PROBES.len() {
            if self.tokens[index].borrow().is_some() {
                self.stop_row(ui, index);
                self.update(ui, Some(index), "");
            }
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.recommendation.take();
        ui.set_testing(false);
        ui.set_recommended_source(false);
        ui.set_comparison("".into());
    }

    fn start(self: &Rc<Self>, ui: &Wizard, settings: Settings, target: Option<Instance>) {
        self.invalidate(ui);
        ui.set_testing(true);
        let token = self.generation.get();
        let cancelled = self.cancelled.borrow().clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(mirrors::compare_at(&settings, target.as_ref(), &cancelled));
        });
        let weak = ui.as_weak();
        let test = Rc::downgrade(self);
        self.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(120),
            move || {
                let (Some(test), Some(ui)) = (test.upgrade(), weak.upgrade()) else {
                    return;
                };
                // A late result must not stop a newer test or update another page.
                if token != test.generation.get() {
                    return;
                }
                if ui.get_workspace_view() != "scores" {
                    test.invalidate(&ui);
                    return;
                }
                let result = match rx.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => Err(mirrors::UNAVAILABLE),
                };
                test.timer.stop();
                ui.set_testing(false);
                match result {
                    Ok(comparison) => {
                        let sources = comparison.recommendation();
                        ui.set_recommended_source(!sources.is_empty());
                        test.recommendation.replace(sources);
                        ui.set_comparison(comparison.summary().into());
                    }
                    Err(e) => {
                        ui.set_comparison(e.message.into());
                        if e.reason == mirrors::TARGET_CHANGED.reason {
                            test.refresh(&ui);
                        }
                    }
                }
            },
        );
    }
}

fn open(ui: &Wizard) {
    ui.set_network_message("".into());
    ui.set_test_target(0);
    match prefs::load() {
        Ok(s) => show(ui, s),
        Err(e) => {
            show(ui, Settings::default());
            ui.set_network_message(e.message.into());
        }
    }
    super::paths::show(ui, false);
    ui.set_workspace_view("prefs".into());
}

fn save(ui: &Wizard) -> Result<()> {
    super::paths::save(ui, &read(ui)?)?;
    if !ui.get_resuming() && !ui.get_configuring() && ui.get_source_choice() == ui.get_apt_default()
    {
        ui.set_source_choice(ui.get_apt_choice());
    }
    ui.set_apt_default(ui.get_apt_choice());
    if !ui.get_docker_installed() && ui.get_docker_source() == ui.get_docker_default() {
        ui.set_docker_source(ui.get_docker_choice());
    }
    ui.set_docker_default(ui.get_docker_choice());
    Ok(())
}

pub(super) fn connect(ui: &Wizard) {
    if wslctl_windows::offline::available()
        && let Ok(c) = wslctl_catalog::Catalog::embedded()
    {
        let list = PROBES
            .iter()
            .map(|id| {
                c.base
                    .items
                    .iter()
                    .find_map(|row| row.versions.get(*id))
                    .map(|v| {
                        slint::SharedString::from(if *id == "ohmyzsh" {
                            v.get(..10).unwrap_or(v)
                        } else {
                            v
                        })
                    })
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        ui.set_bundle_versions(slint::ModelRc::new(slint::VecModel::from(list)));
    }
    if let Ok(s) = prefs::load() {
        ui.set_apt_default(s.apt().choice());
        if !ui.get_resuming() && !ui.get_configuring() {
            ui.set_source_choice(ui.get_apt_default());
        }
        ui.set_docker_default(docker_choice(s.sources.docker.as_deref()));
    }
    let weak = ui.as_weak();
    let test = Rc::new(MirrorTest::default());
    ui.on_preferences(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        let view = ui.get_workspace_view();
        let close = || {
            test.invalidate(&ui);
            test.update(&ui, None, "");
            ui.set_system_endpoint("".into());
            ui.set_workspace_view("".into());
            ui.set_network_message("".into());
            show_proxies(&ui, "", "");
            #[cfg(windows)]
            test.inventory.stop();
            ui.set_test_target(0);
            test.populate(&ui, Vec::new());
        };
        if action == "close" {
            close();
            return;
        }
        if !ui.get_panel().is_empty() || (ui.get_page() == 1 && !ui.get_software_question()) {
            return;
        }
        // Keep page, setup and the installer's pending response channel intact.
        match (view.as_str(), action.as_str()) {
            ("" | "about", "open") => {
                test.update(&ui, None, "");
                open(&ui);
                test.refresh(&ui);
            }
            ("prefs" | "scores", "refresh-targets") => test.refresh(&ui),
            ("prefs" | "scores", "target-edited") => {
                test.invalidate(&ui);
                test.update(&ui, None, "");
                ui.set_network_message("".into());
            }
            ("prefs", "route-changed") => {
                ui.set_network_message("".into());
                test.invalidate(&ui);
                test.update(&ui, None, "");
                if ui.get_connection() == 0 {
                    system_display(&ui, prefs::system_preview(false));
                }
            }
            ("prefs", op) if op.ends_with("-changed") => {
                if let Some(index) = PROBES
                    .iter()
                    .position(|id| Some(*id) == op.strip_suffix("-changed"))
                {
                    test.stop_row(&ui, index);
                    test.update(&ui, Some(index), "");
                }
            }
            ("prefs", op) if op.ends_with("-test") => {
                if let Some(index) = PROBES
                    .iter()
                    .position(|id| Some(*id) == op.strip_suffix("-test"))
                {
                    test.probe(&ui, index);
                }
            }
            (_, "about") if !ui.get_software_question() => {
                close();
                ui.set_workspace_view("about".into());
            }
            ("prefs", "reset") => {
                test.invalidate(&ui);
                test.update(&ui, None, "");
                ui.set_test_target(0);
                super::paths::show(&ui, true);
                show(&ui, Settings::edition_default());
                ui.set_network_message("点击保存后生效。".into());
            }
            ("prefs", "save") => match save(&ui) {
                Ok(()) => close(),
                Err(e) => ui.set_network_message(e.message.into()),
            },
            ("prefs", "scores") => match read(&ui) {
                Ok(_) => {
                    test.invalidate(&ui);
                    ui.set_workspace_view("scores".into());
                    ui.set_comparison(
                        "选择测试对象后开始检测。检测不会启动实例或安装软件。".into(),
                    );
                }
                Err(e) => ui.set_network_message(e.message.into()),
            },

            ("scores", "back" | "open") => {
                test.invalidate(&ui);
                ui.set_workspace_view("prefs".into());
            }
            ("scores", "apply") if !ui.get_testing() && ui.get_recommended_source() => {
                let Ok(mut s) = read(&ui) else { return };
                s.sources.override_with(&test.recommendation.borrow());
                choices(&ui, &s.sources);
                test.invalidate(&ui);
                ui.set_network_message("已填入推荐来源。请确认后点击保存。".into());
                ui.set_workspace_view("prefs".into());
            }
            ("scores", "compare") if !ui.get_testing() => {
                match read(&ui).and_then(|s| Ok((s, test.target(&ui)?))) {
                    Ok((s, target)) => test.start(&ui, s, target),
                    Err(e) => ui.set_comparison(e.message.into()),
                }
            }
            _ => (),
        }
    });
    ui.on_use_builtin(wslctl_windows::request_builtin);
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn choose(
    weak: &slint::Weak<Wizard>,
    issue: &wslctl_windows::ComponentIssue,
    reason: &str,
    can_skip: bool,
) -> Result<&'static str> {
    use wslctl_windows::{Failure, wizard};

    let paused = Failure {
        code: 130,
        stage: "guest",
        reason: "windows.cancelled",
        message: "已暂停软件安装，可在原任务或软件管理中继续",
    };
    let name = wslctl_engine::SOFTWARE
        .iter()
        .find(|o| o.id == issue.id)
        .map(|o| o.name)
        .unwrap_or("软件组件");
    let reason = reason.to_owned();
    let allow_similar = can_skip && issue.auto_deferrable();
    let offline = issue.offline;
    let baseline = issue.reason == "baseline";
    let online = matches!(issue.reason.as_str(), "apt-cache" | "builtin" | "cache");
    let (tx, rx) = mpsc::channel();
    weak.upgrade_in_event_loop(move |ui| {
        if ui.get_page() != 1 || ui.get_pausing() {
            return;
        }
        ui.invoke_poll();
        ui.set_allow_switch(false);
        ui.set_software_question(true);
        ui.set_software_name(name.into());
        ui.set_offer_offline(offline);
        ui.set_offer_baseline(baseline);
        ui.set_offer_online(online);
        ui.set_software_error(reason.into());
        ui.set_allow_skip(can_skip);
        ui.set_allow_defer_similar(allow_similar);
        ui.set_defer_similar(false);
        let weak = ui.as_weak();
        ui.on_answer_software(move |answer| {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_software_question()
                || !ui.get_panel().is_empty()
                || !ui.get_workspace_view().is_empty()
            {
                return;
            }
            let choice = match answer.as_str() {
                "builtin" if offline && ui.get_offer_offline() => Ok("builtin"),
                "skip" if can_skip && !ui.get_offer_offline() => {
                    Ok(if allow_similar && ui.get_defer_similar() {
                        "skip-similar"
                    } else {
                        "skip"
                    })
                }
                "retry" if !ui.get_offer_offline() => Ok("retry"),
                "online" if online && !ui.get_offer_offline() => Ok("online"),
                "pause" => {
                    ui.set_pausing(true);
                    Err(paused)
                }
                _ => return,
            };
            ui.set_software_question(false);
            let _ = tx.send(choice);
        });
    })
    .map_err(|_| paused)?;
    loop {
        wizard::checkpoint()?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(v) => return v,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => return Err(paused),
        }
    }
}

#[cfg(test)]
#[test]
fn three_part_proxy_round_trips_and_follow_host_ignores_hidden_fields() {
    for (i, scheme) in SCHEMES.iter().enumerate() {
        for optional in [true, false] {
            let index = i as i32 + i32::from(optional);
            for address in ["127.0.0.1", "proxy.example", "[::1]"] {
                let url = endpoint(index, address, "1080", optional).unwrap();
                assert_eq!(url, format!("{scheme}://{address}:1080"));
                assert_eq!(fields(&url, optional), (index, address, "1080"));
            }
        }
    }
    assert_eq!(
        endpoint(3, "::1", "443", false).unwrap(),
        "socks5://[::1]:443"
    );
    assert!(endpoint(0, "", "", true).unwrap().is_empty());
    assert!(endpoint(0, "a", "3128", true).unwrap().is_empty());
    assert!(endpoint(0, "bad host", "65536", true).unwrap().is_empty());
    assert!(endpoint(0, "", "", false).is_err());
    for (protocol, host, port) in [
        (1, "", ""),
        (3, "host", ""),
        (2, "", "80"),
        (4, "[::1]", "65536"),
        (1, "user@host", "80"),
        (5, "host", "80"),
        (2, "https://host", "80"),
    ] {
        assert!(endpoint(protocol, host, port, true).is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn follow_host_drafts_survive_switching_but_never_enter_saved_settings() {
    use super::{Headless, MinimalSoftwareWindow, RepaintBufferType};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    connect(&ui);
    ui.show().unwrap();
    ui.invoke_preferences("open".into());
    ui.set_guest_protocol(4);
    ui.set_guest_proxy("proxy.example".into());
    ui.set_guest_port("65536".into());
    assert!(read(&ui).is_err());

    ui.set_guest_protocol(0);
    let system = read(&ui).unwrap();
    assert!(system.mode == Mode::System && system.guest.is_empty());
    ui.set_connection(2);
    ui.set_endpoint("host.example".into());
    ui.set_endpoint_port("3128".into());
    let inherited = read(&ui).unwrap();
    assert!(inherited.guest.is_empty());
    assert_eq!(
        inherited.endpoint(true).unwrap().as_deref(),
        Some("http://host.example:3128")
    );

    ui.set_guest_protocol(4);
    assert_eq!(ui.get_guest_proxy(), "proxy.example");
    assert_eq!(ui.get_guest_port(), "65536");
    assert!(read(&ui).is_err());
    ui.set_guest_port("1080".into());
    assert_eq!(read(&ui).unwrap().guest, "socks5://proxy.example:1080");
    ui.set_connection(1);
    let direct = read(&ui).unwrap();
    assert!(direct.windows.is_empty() && direct.guest.is_empty());

    // Reopen from the serialized form of the settings passed to save().
    let raw = serde_json::to_string(&inherited).unwrap();
    assert!(!raw.contains("proxy.example"));
    show(&ui, serde_json::from_str(&raw).unwrap());
    assert_eq!(ui.get_guest_protocol(), 0);
    assert!(ui.get_guest_proxy().is_empty() && ui.get_guest_port().is_empty());
    ui.set_guest_protocol(1);
    ui.set_guest_proxy("proxy.example".into());
    ui.set_guest_port("8080".into());
    ui.invoke_preferences("reset".into());
    assert_eq!(ui.get_guest_protocol(), 0);
    assert!(ui.get_guest_proxy().is_empty() && ui.get_guest_port().is_empty());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn stale_test_target_never_becomes_a_windows_probe() {
    use super::{Headless, MinimalSoftwareWindow, RepaintBufferType};
    use slint::Model;
    use wslctl_windows::management::Kind;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win))).unwrap();
    let ui = Wizard::new().unwrap();
    let probe = MirrorTest::default();
    let running = Instance {
        name: "Ubuntu".into(),
        id: "work".into(),
        kind: Kind::External,
        version: 2,
        running: true,
        location: r"D:\Ubuntu".into(),
        default: false,
    };
    let other = Instance {
        name: "Debian".into(),
        id: "other".into(),
        ..running.clone()
    };
    probe.populate(&ui, vec![running.clone()]);
    ui.set_test_target(1);
    probe.populate(&ui, vec![other.clone(), running.clone()]);
    assert_eq!(ui.get_test_target(), 2);
    assert_eq!(probe.target(&ui).unwrap(), Some(running.clone()));
    let cancelled = probe.cancelled.borrow().clone();
    probe.update(&ui, Some(0), "23 KiB/s");
    ui.set_recommended_source(true);
    let stopped = Instance {
        running: false,
        ..running
    };
    probe.populate(&ui, vec![other, stopped]);
    assert_eq!(ui.get_test_target(), -1);
    assert!(probe.target(&ui).is_err());
    assert!(!ui.get_recommended_source());
    assert!(ui.get_readings().iter().all(|r| r.is_empty()));
    assert!(cancelled.load(Ordering::Relaxed));
    ui.set_test_target(0);
    assert!(probe.target(&ui).unwrap().is_none());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn bundled_choices_round_trip_while_online_fields_stay_independent() {
    use super::{Headless, MinimalSoftwareWindow, RepaintBufferType};
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    connect(&ui);
    ui.show().unwrap();
    ui.invoke_preferences("open".into());
    ui.set_has_bundle(true);
    let bundle = Some("builtin".to_string());
    let selection = Sources {
        fnm: bundle.clone(),
        ohmyzsh: bundle.clone(),
        node: bundle.clone(),
        pnpm: bundle,
        docker: Some("domestic".into()),
    };
    choices(&ui, &selection);
    for lang in [true, false] {
        ui.set_chinese(lang);
        slint::platform::update_timers_and_animations();
        assert_eq!(read(&ui).unwrap().sources, selection);
    }
    ui.set_node_choice(3);
    assert_eq!(read(&ui).unwrap().sources.node.as_deref(), Some("aliyun"));
    assert_eq!(read(&ui).unwrap().sources.pnpm.as_deref(), Some("builtin"));
    ui.set_has_bundle(false);
    choices(&ui, &selection);
    assert_eq!(
        read(&ui).unwrap().sources.docker.as_deref(),
        Some("domestic")
    );
    ui.set_docker_choice(2);
    assert!(read(&ui).is_err());
    ui.set_docker_choice(0);
    assert_eq!(
        read(&ui).unwrap().sources.docker.as_deref(),
        Some("official")
    );
    assert_eq!(ui.get_fnm_choice(), 0);
    assert_eq!(ui.get_omz_choice(), 0);
    assert_eq!(ui.get_node_choice(), 0);
    assert_eq!(ui.get_pnpm_choice(), 0);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn all_online_rows_run_independently_until_navigation() {
    use super::{Headless, MinimalSoftwareWindow, RepaintBufferType, click};
    use slint::Model;
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let ui = Wizard::new().unwrap();
    win.set_size(slint::PhysicalSize::new(960, 680));
    connect(&ui);
    ui.show().unwrap();
    ui.invoke_preferences("open".into());
    ui.set_connection(1);
    // Instantiate the conditional panel and its change handlers before probing.
    click(&ui, 247., 60.);
    for item in PROBES {
        ui.invoke_preferences(format!("{item}-test").into());
    }
    assert!(ui.get_testing());
    assert_eq!(
        ui.get_readings()
            .iter()
            .filter(|s| s.as_str() == "…")
            .count(),
        6
    );
    ui.set_docker_choice(1);
    i_slint_core::tests::slint_mock_elapsed_time(0);
    assert!(ui.get_readings().row_data(4).unwrap().is_empty());
    assert_eq!(
        ui.get_readings()
            .iter()
            .filter(|s| s.as_str() == "…")
            .count(),
        5
    );
    click(&ui, 70., 132.);
    assert!(ui.get_workspace_view().is_empty());
    assert!(!ui.get_testing());
    i_slint_core::tests::slint_mock_elapsed_time(180);
    assert!(ui.get_readings().iter().all(|r| r.is_empty()));
}
