use super::*;
use slint::{ModelRc, SharedString};
use wslctl_windows::{
    library::{self, Request},
    management::Instance,
    runtime::Source,
};

fn model(values: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::from(
        values
            .map(SharedString::from)
            .collect::<Vec<_>>()
            .as_slice(),
    )
}
fn selected(ui: &Wizard) -> Option<String> {
    let index = usize::try_from(ui.get_library_index()).ok()?;
    match ui.get_library_mode() {
        0 => ui.get_debians(),
        1 => ui.get_others(),
        _ => ui.get_disks(),
    }
    .row_data(index)
    .map(|s| s.to_string())
}
fn generate(ui: &Wizard) {
    choose_name(ui, true)
}
fn choose_name(ui: &Wizard, prefer_folder: bool) {
    let selected = selected(ui).unwrap_or_default();
    if prefer_folder
        && ui.get_library_mode() == 2
        && let Some(name) = std::path::Path::new(&selected)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        && wizard::check_instance_name(name).is_ok()
    {
        ui.set_distro(name.into());
        ui.invoke_validate_name();
        return;
    }
    let prefix = match ui.get_library_mode() {
        0 => "Debian",
        1 if selected.len() <= 55 && wslctl_engine::validate_new_instance(&selected).is_ok() => {
            &selected
        }
        1 => "Linux",
        _ => "Recovered",
    };
    match crate::names::generate_for(prefix, false) {
        Ok(s) => {
            ui.set_distro(s.into());
            ui.invoke_validate_name();
        }
        Err(e) => {
            ui.set_distro("".into());
            ui.set_distro_error(e.message.into());
        }
    }
}
fn clear_disks(ui: &Wizard) {
    ui.set_trusted(false);
    ui.set_disks(ModelRc::default());
    ui.set_stamps(ModelRc::default());
}
fn online(ui: &Wizard) {
    if ui.get_querying() {
        return;
    }
    if !ui.get_restart_hint().is_empty() {
        catalog::clear(ui);
        ui.set_platform_state(PlatformState::Restart);
        return;
    }
    ui.set_local_ready(false);
    catalog::begin(ui);
    let seq = ui.get_probe_generation().wrapping_add(1);
    ui.set_probe_generation(seq);
    let guard = repair::register(ui);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let mut detected = None;
        let result = guard.run(|| {
            library::catalog(|action| {
                detected = Some(action);
                if matches!(action, wslctl_windows::runtime::Action::Reuse(_)) {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        if ui.get_page() == 14 && ui.get_probe_generation() == seq {
                            catalog::detected(&ui, action);
                        }
                    });
                }
            })
        });
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if guard.cancelled() || ui.get_probe_generation() != seq {
                return;
            }
            repair::finish(&ui);
            if ui.get_page() != 14 {
                ui.set_querying(false);
                return;
            }
            if let Some(action) = detected {
                catalog::detected(&ui, action);
            }
            if let Err(e) = &result
                && e.reason == "library.restart"
            {
                restart::show(&ui, e.message, false);
            }
            catalog::finish(&ui, result);
            if ui.get_library_mode() == 1
                && ui.get_distro().starts_with("Linux-")
                && selected(&ui).is_some()
            {
                generate(&ui);
            }
        });
    });
}

pub(super) fn restore(ui: &Wizard, saved: wizard::PlatformResume, login: Option<String>) {
    ui.set_platform_auto(saved.auto);
    if saved.waiting {
        let hint = catalog::restart_hint(saved.features, true, saved.registered, saved.auto);
        restart::show(ui, &hint, false);
        open(ui);
        return;
    }
    init(ui);
    catalog::clear(ui);
    ui.set_platform_state(PlatformState::Unavailable);
    ui.set_platform_verifying(saved.update == wslctl_storage::RuntimeUpdate::Verify);
    ui.set_platform_resumed(true);
    ui.set_platform_force(true);
    ui.set_features_done(true);
    let source = if saved.offline && !ui.get_platform_verifying() {
        ui.set_platform_source(2);
        let Some(source) =
            library::bundle_near_executable().and_then(|file| Source::parse(&file).ok())
        else {
            message(ui, "请重新选择离线运行时安装包。", false);
            return;
        };
        ui.set_platform_source(4);
        source
    } else {
        Source::Native
    };
    let Some(token) = login else {
        return;
    };
    if ui.get_administrator() {
        work(
            ui,
            Request::Prepare {
                reopen: Some(true),
                update: true,
                continuation: Some(token),
            },
            source,
            "正在继续重启后的 WSL 平台更新…",
        );
        return;
    }
    ui.invoke_reset_clock();
    ui.set_scanning(true);
    message(ui, "等待管理员授权，请查看 UAC 提示…", false);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = wizard::request_platform_update(&token);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_scanning(false);
            match result {
                Ok(()) => {
                    let _ = ui.hide();
                }
                Err(e) => message(&ui, e.message, true),
            }
        });
    });
}
pub(super) fn open(ui: &Wizard) {
    init(ui);
    inspect_platform(ui);
}

fn inspect_platform(ui: &Wizard) {
    if !ui.get_restart_hint().is_empty() {
        ui.set_platform_state(PlatformState::Restart);
        return;
    }
    catalog::begin(ui);
    ui.set_features_done(false);
    ui.set_platform_resumed(false);
    let weak = ui.as_weak();
    let seq = ui.get_probe_generation().wrapping_add(1);
    ui.set_probe_generation(seq);
    let guard = repair::register(ui);
    thread::spawn(move || {
        let state = guard.run(library::platform);
        let bundle = library::bundle_near_executable().is_some();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if guard.cancelled() || ui.get_probe_generation() != seq || ui.get_page() != 14 {
                return;
            }
            repair::finish(&ui);
            ui.set_querying(false);
            if wslctl_windows::offline::available() {
                ui.set_platform_source(if bundle { 4 } else { 2 });
            }
            match state {
                Ok((enabled, action)) => {
                    ui.set_features_done(enabled);
                    if enabled {
                        catalog::detected(&ui, action);
                        if let wslctl_windows::runtime::Action::Reuse(v) = action {
                            if v < wslctl_windows::runtime::offline_version() {
                                ui.set_platform_state(PlatformState::Outdated);
                            } else if wslctl_windows::offline::available() {
                                ui.set_local_ready(true);
                            } else {
                                online(&ui);
                            }
                        }
                    } else {
                        ui.set_platform_state(PlatformState::Missing);
                    }
                }
                Err(e) => {
                    ui.set_features_done(e.reason == "library.update-required");
                    catalog::finish(&ui, Err(e));
                }
            }
        });
    });
}
fn init(ui: &Wizard) {
    ui.set_page(14);
    ui.set_local_ready(false);
    ui.set_install_draft(false);
    ui.set_configuring(false);
    ui.set_preferred("".into());
    ui.set_install_root("".into());
    ui.set_library_mode(0);
    ui.set_library_index(0);
    ui.set_custom_location(false);
    clear_disks(ui);
    message(ui, "", false);
    if ui.get_library_root().is_empty()
        && let Ok(p) = wslctl_windows::location("Debian")
        && let Some((root, _)) = p.rsplit_once('\\')
    {
        ui.set_library_root(root.into());
    }
    generate(ui);
}
fn work(ui: &Wizard, req: Request, source: Source, status: &str) {
    ui.invoke_reset_clock();
    ui.set_download(-1.);
    ui.set_status("".into());
    if ui.get_querying() {
        ui.invoke_cancel_probe();
    }
    let guard = matches!(req, Request::Scan { .. }).then(|| repair::begin(ui));
    ui.set_scanning(true);
    message(ui, status, false);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let execute =
            || wslctl_windows::runtime::with_options(source, None, || library::execute(req, false));
        let result = match &guard {
            Some(g) => g.run(execute),
            None => execute(),
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(guard) = guard {
                if guard.cancelled() {
                    return;
                }
                repair::finish(&ui);
            }
            finished(&ui, result);
        });
    });
}
fn finished(ui: &Wizard, result: Result<serde_json::Value>) {
    ui.invoke_poll();
    ui.set_scanning(false);
    ui.set_download(-1.);
    ui.set_trusted(false);
    let v = match result {
        Ok(value) => value,
        Err(e) => {
            if e.reason.starts_with("windows.wsl-online-") && !ui.get_selecting() {
                catalog::clear(ui);
                ui.set_platform_state(PlatformState::Ready);
                ui.set_platform_resumed(false);
                ui.set_platform_force(false);
                ui.set_platform_verifying(false);
                catalog::finish(ui, Err(e));
                return message(ui, "", false);
            }
            if e.reason == "library.restart" {
                catalog::clear(ui);
                ui.set_platform_state(PlatformState::Restart);
                restart::show(ui, e.message, false);
            } else if matches!(
                e.reason,
                "windows.wsl-update"
                    | "windows.wsl-bootstrap"
                    | "windows.wsl-version"
                    | "library.update-required"
            ) {
                catalog::clear(ui);
                ui.set_platform_force(true);
                ui.set_platform_verifying(false);
                ui.set_platform_state(PlatformState::Unavailable);
            }
            return message(ui, &format!("{}  [{}]", e.message, e.reason), true);
        }
    };
    if v["featuresEnabled"] == true {
        inspect_platform(ui);
    } else if v["offlineRuntime"] == true {
        catalog::clear(ui);
        ui.set_platform_force(false);
        ui.set_platform_verifying(false);
        ui.set_platform_resumed(false);
        ui.set_features_done(true);
        ui.set_local_ready(true);
        if let Ok(version) = serde_json::from_value::<[u32; 3]>(v["runtime"].clone()) {
            catalog::detected(ui, wslctl_windows::runtime::Action::Reuse(version));
        }
        message(ui, "", false);
    } else if let Some(entries) = v["disks"].as_array() {
        let values = |key: &str| {
            model(
                entries
                    .iter()
                    .map(|x| x[key].as_str().unwrap_or("").to_owned()),
            )
        };
        ui.set_disks(values("path"));
        ui.set_stamps(values("stamp"));
        ui.set_library_index(0);
        if entries.is_empty() {
            message(
                ui,
                "没有找到可读取且未占用的 ext4.vhdx，请核对目录、磁盘格式及访问权限。",
                true,
            );
        } else {
            generate(ui);
            message(
                ui,
                "请核对所选磁盘和实例名。关联将使用原文件，磁盘内的系统和文件会保留。",
                false,
            );
        }
    } else if v["restartRequired"] == true {
        let hint = catalog::restart_hint(
            v["platformStage"] == "features",
            v["checkpointSaved"] == true,
            v["reopenRegistered"] == true,
            ui.get_platform_auto(),
        );
        catalog::clear(ui);
        ui.set_platform_state(PlatformState::Restart);
        ui.set_reboot(true);
        restart::show(ui, &hint, true);
        message(ui, "", false);
    } else if v["catalog"].is_object() {
        message(ui, "", false);
        ui.set_platform_resumed(false);
        catalog::begin(ui);
        let Ok(version) = serde_json::from_value::<[u32; 3]>(v["runtime"].clone()) else {
            return catalog::finish(ui, Err(crate::bad("更新后缺少运行时版本，请重新检测。")));
        };
        catalog::detected(ui, wslctl_windows::runtime::Action::Reuse(version));
        catalog::finish(ui, Ok(v["catalog"].clone()));
    } else if v["target"].is_object() {
        let name = ui.get_distro();
        let text = if v["inPlace"] == true {
            clear_disks(ui);
            format!("已关联 {name}。启动前请检查默认用户和服务配置。可到「我的实例」设置自启。")
        } else {
            format!("已安装 {name}。请在「我的实例」中管理账号和 SSH。")
        };
        message(ui, &text, false);
        ui.set_distro_error("".into());
        ui.set_library_index(-1);
    } else {
        message(ui, "", false);
        ui.set_platform_resumed(false);
        online(ui);
    }
}
fn action(ui: &Wizard, op: &str) -> Result<()> {
    if ui.get_resuming() || ui.get_recovery_blocked() || ui.get_busy() || ui.get_scanning() {
        return Ok(());
    }
    if op == "back" && ui.get_page() == 0 {
        ui.set_git_name("".into());
        ui.set_git_email("".into());
        open(ui);
        return Ok(());
    }
    if ui.get_page() != 14 {
        return Ok(());
    }
    message(ui, "", false);
    let linking = ui.get_library_mode() == 2;
    match op {
        "switch" => {
            ui.set_trusted(false);
            ui.set_library_index(0);
            generate(ui);
            if !linking
                && !ui.get_local_ready()
                && !ui.get_querying()
                && ui.get_debians().row_count() + ui.get_others().row_count() == 0
            {
                online(ui);
            }
        }
        "select" | "generate" => {
            ui.set_trusted(false);
            choose_name(ui, op == "select");
        }
        "name" => {
            ui.set_trusted(false);
            ui.invoke_validate_name();
        }
        "edit" => clear_disks(ui),
        "browse" => {
            let Some(owner) = runtime::window_handle(ui) else {
                return Ok(());
            };
            if let Some(path) = wizard::select_directory(owner)? {
                ui.set_library_root(path.into());
                clear_disks(ui);
            }
        }
        "inspect" => inspect_platform(ui),
        "online" => online(ui),
        "settings" if ui.get_platform_state() == PlatformState::Ready && !ui.get_querying() => {
            ui.set_platform_settings(true);
        }
        "return" => ui.set_platform_settings(false),
        "prepare" | "force-update" if ui.get_administrator() && ui.get_can_prepare() => {
            if !ui.get_features_done() {
                work(
                    ui,
                    Request::Features {
                        reopen: ui.get_platform_auto(),
                    },
                    Source::Native,
                    "正在检查 Windows 功能和 WSL 运行时…",
                );
                return Ok(());
            }
            let source = match ui.get_platform_source() {
                4 if wslctl_windows::offline::available() => {
                    let Some(file) = library::bundle_near_executable() else {
                        ui.set_platform_source(2);
                        return Err(crate::bad("请重新选择离线运行时安装包。"));
                    };
                    Source::parse(&file)?
                }
                1 => Source::Github,
                2 => {
                    let Some(owner) = runtime::window_handle(ui) else {
                        return Ok(());
                    };
                    let Some(file) = wizard::select_msi(owner)? else {
                        return Ok(());
                    };
                    Source::parse(&file)?
                }
                3 => Source::Web,
                _ => Source::Native,
            };
            let update = ui.get_platform_state() == PlatformState::Outdated
                || op == "force-update"
                || ui.get_platform_force()
                || source == Source::Web;
            if update {
                catalog::clear(ui);
                ui.set_platform_force(true);
                ui.set_platform_state(PlatformState::Unavailable);
            }
            work(
                ui,
                Request::Prepare {
                    reopen: Some(ui.get_platform_auto()),
                    update,
                    continuation: None,
                },
                source,
                "正在检查 Windows 功能和 WSL 运行时…",
            );
        }
        "scan" if linking => {
            clear_disks(ui);
            work(
                ui,
                Request::Scan {
                    root: ui.get_library_root().to_string(),
                },
                Source::Native,
                "正在读取虚拟磁盘信息…",
            );
        }
        "apply" if ui.get_can_apply() => {
            let Some(choice) = selected(ui) else {
                return Err(crate::bad("请先从列表中选择一项"));
            };
            let name = ui.get_distro().to_string();
            wizard::check_instance_name(&name)?;
            if linking {
                if !ui.get_trusted() {
                    return Err(crate::bad("请先核对磁盘并备份原文件"));
                }
                let stamp = ui
                    .get_stamps()
                    .row_data(ui.get_library_index() as usize)
                    .ok_or_else(|| crate::bad("请重新扫描"))?;
                work(
                    ui,
                    Request::Link {
                        name,
                        path: choice,
                        expected: Some(stamp.to_string()),
                    },
                    Source::Native,
                    "正在核实并原地关联磁盘…",
                );
            } else {
                let root = ui.get_library_root();
                let target = library::target(&root, &name)?;
                if ui.get_library_mode() == 0 {
                    ui.set_preferred(choice.into());
                    ui.set_install_root(root);
                    ui.invoke_manage("debian-settings".into());
                } else {
                    work(
                        ui,
                        Request::Native {
                            distribution: choice,
                            target,
                        },
                        Source::Native,
                        "正在复核微软在线清单…",
                    );
                }
            }
        }
        _ => (),
    }
    Ok(())
}
pub(super) fn connect(ui: &Wizard) {
    ui.on_preview_path(|root, name| {
        library::target(&root, &name).map_or_else(|e| e.message.into(), |t| t.location.into())
    });
    let weak = ui.as_weak();
    ui.on_library(move |op| {
        if let Some(ui) = weak.upgrade()
            && let Err(e) = action(&ui, &op)
        {
            message(&ui, e.message, true);
        }
    });
    let weak = ui.as_weak();
    ui.on_startup(move |name, enabled| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.get_page() != 3 || ui.get_busy() || ui.get_resuming() || ui.get_recovery_blocked() {
            return;
        }
        let Some(i) = serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot())
            .ok()
            .and_then(|all| {
                all.into_iter()
                    .find(|i| i.name == name.as_str() && i.backup())
            })
        else {
            return;
        };
        manager::begin(&ui, "autostart");
        let weak = ui.as_weak();
        thread::spawn(move || {
            let request = Request::Startup {
                name: i.name.clone(),
                expected: Some(i.id),
                enabled,
            };
            let result = library::execute(request, false);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                manager::end(&ui);
                match result {
                    Ok(_) => {
                        let rows = ui
                            .get_rows()
                            .iter()
                            .map(|mut row| {
                                if row.name.as_str() == i.name {
                                    row.autostart = enabled;
                                }
                                row
                            })
                            .collect::<Vec<_>>();
                        ui.set_rows(ModelRc::from(rows.as_slice()));
                        ui.set_problem(false);
                        let note = if enabled {
                            "下次登录本账号时将静默启动。请保留程序原位置，先完成首次初始化。"
                        } else {
                            "已取消登录自启，当前运行状态保持不变。"
                        };
                        ui.set_report(format!("{}  ·  {note}", i.name).into());
                    }
                    Err(e) => {
                        ui.set_report(e.message.into());
                        ui.set_problem(true);
                    }
                }
            });
        });
    });
}
