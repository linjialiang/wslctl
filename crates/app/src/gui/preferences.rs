use super::{
    Wizard,
    software::{docker_choice, docker_source},
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};
use wslctl_engine::{MIRRORS, Sources};
use wslctl_windows::{
    Result, mirrors,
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

fn show(ui: &Wizard, s: Settings) {
    system_display(ui, prefs::system_preview(false));
    ui.set_connection(match s.mode {
        Mode::Manual => 2,
        Mode::Direct => 1,
        Mode::System => 0,
    });
    ui.set_apt_choice(i32::from(s.apt_official));
    ui.set_endpoint(s.windows.into());
    ui.set_guest_proxy(s.guest.into());
    ui.set_fnm_choice(i32::from(s.sources.fnm.as_deref() == Some("builtin")));
    choices(ui, &s.sources);
}

fn choices(ui: &Wizard, s: &Sources) {
    let pos = |id: &str| MIRRORS.iter().position(|s| *s == id).unwrap_or_default() as i32;
    ui.set_node_choice(s.node.as_deref().map(pos).unwrap_or_default());
    ui.set_pnpm_choice(s.pnpm.as_deref().map(pos).unwrap_or_default());
    ui.set_docker_choice(docker_choice(s.docker.as_deref()));
}

fn read(ui: &Wizard) -> Result<Settings> {
    let mode = match ui.get_connection() {
        0 => Mode::System,
        1 => Mode::Direct,
        2 => Mode::Manual,
        _ => return Err(prefs::INVALID),
    };
    let source = |i: i32| MIRRORS.get(i as usize).map(|s| s.to_string());
    let s = Settings {
        mode,
        windows: if mode == Mode::Manual {
            ui.get_endpoint().trim().to_owned()
        } else {
            String::new()
        },
        guest: if mode != Mode::Direct {
            ui.get_guest_proxy().trim().to_owned()
        } else {
            String::new()
        },
        apt_official: ui.get_apt_choice() == 1,
        sources: Sources {
            fnm: Some(
                if ui.get_fnm_choice() == 1 {
                    "builtin"
                } else {
                    "github"
                }
                .into(),
            ),
            node: source(ui.get_node_choice()),
            pnpm: source(ui.get_pnpm_choice()),
            docker: docker_source(ui.get_docker_choice()),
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
    results: RefCell<[slint::SharedString; 7]>,
    active: Cell<Option<usize>>,
}

const PROBES: [&str; 7] = ["host", "guest", "apt", "fnm", "node", "pnpm", "docker"];

impl MirrorTest {
    fn update(&self, ui: &Wizard, index: Option<usize>, value: &str) {
        let mut results = self.results.borrow_mut();
        match index {
            Some(i) => results[i] = value.into(),
            None => results.fill(slint::SharedString::default()),
        }
        ui.set_readings(slint::ModelRc::new(slint::VecModel::from(results.to_vec())));
    }

    fn probe(self: &Rc<Self>, ui: &Wizard, index: usize) {
        self.invalidate(ui);
        let settings = match read(ui) {
            Ok(s) => s,
            Err(e) => {
                self.update(ui, Some(index), "✕");
                ui.set_network_message(e.message.into());
                return;
            }
        };
        let action = format!("{}-test", PROBES[index]);
        let distro = ui.get_test_instance().trim().to_owned();
        self.active.set(Some(index));
        self.update(ui, Some(index), "…");
        ui.set_network_message("".into());
        ui.set_testing(true);
        let token = self.generation.get();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = mirrors::sample(&settings, &action, &distro);
            let preview =
                (settings.mode == Mode::System && index == 0).then(|| prefs::system_preview(true));
            let _ = tx.send((result, preview));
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
                if token != test.generation.get() {
                    return;
                }
                if ui.get_workspace_view() != "prefs" {
                    test.invalidate(&ui);
                    return;
                }
                let (result, preview) = match rx.try_recv() {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => (Err(mirrors::UNAVAILABLE), None),
                };
                test.active.set(None);
                test.timer.stop();
                ui.set_testing(false);
                if let Some(route) = preview {
                    system_display(&ui, route)
                }
                if let Err(e) = result {
                    let message = if index == 1 && e.reason == mirrors::UNAVAILABLE.reason {
                        "WSL 测试失败，请核对实例名、curl、代理监听和防火墙。可另填 WSL 代理地址。"
                    } else {
                        e.message
                    };
                    ui.set_network_message(message.into());
                }
                test.update(&ui, Some(index), result.as_deref().unwrap_or("✕"));
            },
        );
    }
    fn invalidate(&self, ui: &Wizard) {
        self.timer.stop();
        if let Some(index) = self.active.take() {
            self.update(ui, Some(index), "");
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.recommendation.take();
        ui.set_testing(false);
        ui.set_recommended_source(false);
        ui.set_comparison("".into());
    }

    fn start(self: &Rc<Self>, ui: &Wizard, settings: Settings, distro: Option<String>) {
        self.invalidate(ui);
        ui.set_testing(true);
        let token = self.generation.get();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(mirrors::compare(&settings, distro.as_deref()));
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
                    Err(e) => ui.set_comparison(e.message.into()),
                }
            },
        );
    }
}

fn open(ui: &Wizard) {
    ui.set_network_message("".into());
    ui.set_test_instance(if ui.get_configuring() || matches!(ui.get_page(), 1 | 2) {
        ui.get_distro()
    } else {
        "".into()
    });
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
    if let Ok(s) = prefs::load() {
        ui.set_apt_default(i32::from(s.apt_official));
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
            test.update(&ui,None,"");
            ui.set_system_endpoint("".into());
            ui.set_workspace_view("".into());
            ui.set_network_message("".into());
            ui.set_endpoint("".into());
            ui.set_guest_proxy("".into());
            ui.set_test_instance("".into());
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
                test.update(&ui,None,"");
                open(&ui);
            }
            ("prefs","route-changed")=>{
                test.invalidate(&ui);
                test.update(&ui,None,"");
                if ui.get_connection()==0{system_display(&ui,prefs::system_preview(false));}
            }
            ("prefs",op) if op.ends_with("-changed")=>{
                if let Some(index)=PROBES.iter().position(|id|Some(*id)==op.strip_suffix("-changed")){
                    if test.active.get()==Some(index){test.invalidate(&ui);}
                    test.update(&ui,Some(index),"");
                }
            }
            ("prefs",op) if !ui.get_testing() && op.ends_with("-test")=>{
                if let Some(index)=PROBES.iter().position(|id|Some(*id)==op.strip_suffix("-test")){
                    test.probe(&ui,index);
                }
            }
            (_, "about") if !ui.get_software_question() => {
                close();
                ui.set_workspace_view("about".into());
            }
            ("prefs", "reset") => {
                test.invalidate(&ui);
                test.update(&ui,None,"");
                super::paths::show(&ui,true);
                show(&ui, Settings::default());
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
                    ui.set_comparison("点击 Windows 预检，或填写受管实例名进行 Debian 实测。检测不会安装软件。".into());
                }
                Err(e) => ui.set_network_message(e.message.into()),
            },
            ("scores", "target-edited") => test.invalidate(&ui),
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
            ("scores", "windows" | "guest") if !ui.get_testing() => {
                let distro = (action == "guest").then(|| ui.get_test_instance().trim().to_owned());
                if distro.as_deref() == Some("") { return; }
                match read(&ui) {
                    Ok(s) => test.start(&ui, s, distro),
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
                "skip" if can_skip && !ui.get_offer_offline() => Ok("skip"),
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
