use super::*;
use serde_json::Value;
use slint::{Model, ModelRc};
use wslctl_windows::management::{self, Instance, Kind, Request};

mod cleanup;
mod picker;

fn report(ui: &Wizard, text: &str, err: bool) {
    ui.set_report(text.into());
    ui.set_problem(err)
}
// Render labels independently from names and paths. The same verbatim list
// is used for display and copying, including after a language switch.
fn summary(ui: &Wizard, err: bool, render: impl Fn(Language) -> String) {
    ui.set_summary_en(render(Language::English).into());
    ui.set_summary_zh(render(Language::Chinese).into());
    report(ui, "", err);
}

pub(super) fn removal_title(ui: &Wizard) -> String {
    let title = if ui.get_purge() {
        format!("彻底卸载WSL及{}个实例", ui.get_rows().row_count())
    } else {
        format!("删除{}个实例", ui.get_checked_count())
    };
    super::language(ui.get_chinese()).render(&title)
}
fn selection(ui: &Wizard) {
    ui.set_running_count(ui.get_rows().iter().filter(|r| r.running).count() as i32);
    let checked = ui
        .get_rows()
        .iter()
        .filter(|row| row.checked)
        .map(|row| row.name)
        .collect::<Vec<_>>();
    ui.set_checked_count(checked.len() as i32);
    ui.set_software_ready(
        checked.len() == 1
            && serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot()).is_ok_and(|rows| {
                rows.iter()
                    .any(|r| r.kind == Kind::Managed && r.name == checked[0].as_str())
            }),
    );
}
fn render_list(ui: &Wizard, v: &Value) -> Result<Vec<Instance>> {
    let all: Vec<Instance> = serde_json::from_value(v["instances"].clone())
        .map_err(|_| super::super::bad("无法读取实例列表"))?;
    let issues: cleanup::Issues = serde_json::from_value(v["issues"].clone()).unwrap_or_default();
    let rows = all
        .iter()
        .map(|i| {
            let kind = match i.kind {
                Kind::Managed => "受管",
                Kind::Restored => "已恢复",
                Kind::Linked => "已关联 · 原盘保护",
                Kind::External => "外部",
                Kind::Protected => "系统保护",
                Kind::Unknown => issues
                    .get(&i.id)
                    .map_or("身份异常", |issue| issue.reason.label()),
            };
            InstanceRow {
                cleanup_id: if ui.get_page() == 8 && cleanup::origin(i, &issues).is_some() {
                    i.id.as_str().into()
                } else {
                    "".into()
                },
                name: i.name.as_str().into(),
                location: i.location.as_str().into(),
                running: i.running,
                is_default: i.default,
                keys: i.version == 2,
                checked: matches!(ui.get_page(), 8 | 16)
                    && i.id == ui.get_guest_id().as_str()
                    && i.name == ui.get_guest_name().as_str()
                    && i.backup()
                    && (ui.get_page() == 16 || i.kind != Kind::Linked),
                autostart: v["autostartIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == &i.id)),
                allowed: if ui.get_page() == 10 {
                    i.kind == Kind::Managed
                } else {
                    i.backup() && !(ui.get_page() == 8 && i.kind == Kind::Linked)
                },
                description: {
                    let default = if i.default && ui.get_page() != 3 {
                        "默认 · "
                    } else {
                        ""
                    };
                    if i.kind == Kind::Unknown {
                        format!("{default}{kind}")
                    } else {
                        let status = if i.running { "运行中" } else { "已停止" };
                        format!("{default}{status} · WSL {} · {kind}", i.version)
                    }
                    .into()
                },
            }
        })
        .collect::<Vec<_>>();
    if ui.get_page() == 8
        && !ui.get_guest_id().is_empty()
        && ui.get_pending_remove()
        && rows.iter().filter(|i| i.checked).count() != 1
    {
        return Err(crate::bad(
            "原实例身份已变化，未选择任何卸载目标，请返回修复与续装重新检查。",
        ));
    }
    if matches!(ui.get_page(), 8 | 16) && !ui.get_guest_id().is_empty() {
        let selected = all.iter().position(|i| {
            i.id == ui.get_guest_id().as_str() && i.name == ui.get_guest_name().as_str()
        });
        if !ui.get_pending_remove() {
            ui.set_guest_id("".into());
        }
        let index = selected.ok_or_else(|| crate::bad("实例已更改，请刷新列表。"))?;
        ui.set_item_index(index as i32);
    }
    ui.set_startup_unavailable(v["autostartError"].is_string());
    ui.set_snapshot(v["instances"].to_string().into());
    ui.set_restart_snapshot("".into());
    ui.set_restart_targets(
        all.iter()
            .filter(|i| i.restartable())
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
    );
    super::keys::recover(ui, &all);
    ui.set_instance_issues(v["issues"].to_string().into());
    ui.set_rows(ModelRc::from(rows.as_slice()));
    selection(ui);
    Ok(all)
}
fn clear_review(ui: &Wizard) {
    ui.set_confirmation("".into());
    ui.set_external_ack(false);
    ui.set_skip_backup(false);
    ui.set_replacement("".into());
    ui.set_selected("".into());
    ui.set_purge(false);
    ui.set_cleanup_id("".into());
    ui.set_cleanup_path("".into());
    ui.set_next_cleanup("".into());
}

fn clear_list(ui: &Wizard) {
    ui.set_rows(ModelRc::default());
    ui.set_snapshot("".into());
    ui.set_restart_targets("".into());
    ui.set_restart_snapshot("".into());
    ui.set_instance_issues("".into());
    ui.set_next_cleanup("".into());
    selection(ui);
}

fn default_choices(ui: &Wizard, all: &[Instance], selected: &[&Instance], replacing: bool) {
    let choices = std::iter::once(slint::SharedString::from(
        super::language(ui.get_chinese()).render("请选择保留的发行版"),
    ))
    .chain(
        all.iter()
            .filter(|i| i.backup() && !selected.contains(i))
            .map(|i| i.name.as_str().into()),
    )
    .collect::<Vec<_>>();
    ui.set_change_default(replacing && choices.len() > 1);
    ui.set_choices(ModelRc::from(choices.as_slice()));
}

// A failed command may still have changed the default or removed a registration.
fn finish_registration_change(
    ui: &Wizard,
    result: Result<Value>,
    refresh: Result<Value>,
    new_default: Option<Instance>,
) {
    if new_default.is_none() {
        clear_review(ui);
    }
    clear_list(ui);
    ui.set_page(if new_default.is_some() { 3 } else { 8 });
    picker::reset(ui);
    let fresh = refresh.and_then(|v| render_list(ui, &v));
    if ui.get_page() == 8 && fresh.is_ok() {
        picker::instances(ui);
    }
    let unavailable = fresh.is_err();
    if let (Ok(data), Some(expected)) = (&result, new_default) {
        if let Ok(items) = fresh {
            if data["newDefault"] == expected.name
                && items.iter().any(|i| {
                    i.default && i.id == expected.id && i.name == expected.name && i.backup()
                })
            {
                summary(ui, false, |lang| {
                    format!("{}   {}", expected.name, lang.render("已设为默认实例。"))
                });
            } else {
                report(ui, "实例已更改，请刷新列表。", true);
            }
        } else {
            report(ui, "无法核实最新列表，请刷新后再操作。", true);
        }
        return;
    }
    summary(ui, unavailable || result.is_err(), |lang| {
        let mut text = match &result {
            Ok(data) => format!(
                "{}   {}",
                data["removed"].as_str().unwrap_or_default(),
                lang.render("失效注册已清理，未创建备份。")
            ),
            Err(e) => format!("{}  [{}]", lang.render(e.message), e.reason),
        };
        if unavailable {
            text.push('\n');
            text.push_str(&lang.render("无法核实最新列表，请刷新后再操作。"));
        }
        text
    });
}

pub(super) fn refresh_sessions(ui: &Wizard, fresh: Result<Value>) -> bool {
    clear_list(ui);
    ui.invoke_nat_action("detect".into());
    if fresh.and_then(|v| render_list(ui, &v)).is_ok() {
        return true;
    }
    report(ui, "无法核实最新列表，请刷新后再操作。", true);
    false
}

fn finish_restarts(ui: &Wizard, result: Result<Value>, fresh: Result<Value>) {
    let unavailable = !refresh_sessions(ui, fresh);
    let failed = !result.as_ref().is_ok_and(|data| data["failed"] == false);
    summary(ui, unavailable || failed, |lang| {
        let mut lines = Vec::new();
        match &result {
            Ok(data) => {
                for row in data["results"].as_array().into_iter().flatten() {
                    let name = row["name"].as_str().unwrap_or_default();
                    let status = if row["restarted"] == true {
                        lang.render("已重启")
                    } else if row["skipped"] == true {
                        lang.render("未执行")
                    } else {
                        format!(
                            "{} · {}",
                            lang.render("重启失败"),
                            lang.render(row["error"].as_str().unwrap_or_default())
                        )
                    };
                    lines.push(format!("{name}   {status}"));
                }
            }
            Err(e) => lines.push(format!("{}  [{}]", lang.render(e.message), e.reason)),
        }
        if unavailable {
            lines.push(lang.render("无法核实最新列表，请刷新后再操作。"));
        }
        lines.join("\n")
    });
}

fn show(ui: &Wizard, v: Value, refresh: Option<Result<Value>>) {
    if let Some(r) = refresh {
        ui.set_page(3);
        clear_list(ui);
        if let Ok(data) = r {
            let _ = render_list(ui, &data);
        }
    }
    if v.get("instances").is_some() {
        match render_list(ui, &v) {
            Ok(_) if matches!(ui.get_page(), 8 | 16) => {
                picker::instances(ui);
                if ui.get_pending_remove() {
                    report(ui, "请先继续安装或放弃进度。", true);
                }
            }
            Ok(_) => {
                let hint = if ui.get_page() == 3 && v["autostartError"].is_string() {
                    "无法读取登录启动项。请核对当前账号权限。备份和管理仍可用。"
                } else if ui.get_page() == 10 {
                    "选择一个受管实例，查看已安装软件或补装组件。"
                } else {
                    "登录自启仅对当前 Windows 账号生效，请保留程序原位置。取消自启会保留当前运行状态。"
                };
                report(ui, hint, false)
            }
            Err(e) => report(ui, e.message, true),
        }
    } else if v["backups"].is_array() {
        picker::archives(ui, &v);
    } else if let Some(records) = v["results"].as_array() {
        summary(ui, v["failed"] == true, |lang| {
            let lines = records
                .iter()
                .map(|r| {
                    let name = r["name"].as_str().unwrap_or_default();
                    let status = r["error"].as_str().unwrap_or(if r["removed"].is_string() {
                        "已注销"
                    } else {
                        "已备份"
                    });
                    let backup = r["backup"].as_str().map(str::to_owned).unwrap_or_else(|| {
                        if v["operation"] == "uninstall" {
                            lang.render("未创建备份")
                        } else {
                            String::new()
                        }
                    });
                    format!("{name}   {}   {backup}", lang.render(status))
                })
                .collect::<Vec<_>>()
                .join("\n");
            let heading = if let Some(msg) = v["platformError"].as_str() {
                format!("系统卸载中止  {msg}\n")
            } else if v["platformRemoved"] == true {
                if v["restartRequired"] == true {
                    "系统卸载已提交，请保存工作并重启 Windows。\n".to_string()
                } else {
                    "WSL 运行时及系统功能已处理。\n".to_string()
                }
            } else if v.get("platformPlan").is_some() {
                "实例卸载未完成，未执行系统卸载。\n".to_string()
            } else {
                String::new()
            };
            format!("{}{lines}", lang.render(&heading))
        })
    } else if let Some(m) = v.get("verified") {
        let name = m["distro"].as_str().unwrap_or_default();
        report(
            ui,
            &format!(
                "校验通过   {name}\nSHA256  {}",
                m["sha256"].as_str().unwrap_or_default()
            ),
            false,
        )
    } else if let Some(name) = v["removed"].as_str() {
        report(
            ui,
            &format!(
                "已注销 {name}，备份  {}",
                v["backup"].as_str().unwrap_or("未创建")
            ),
            false,
        )
    } else if let Some(name) = v["restored"].as_str() {
        report(
            ui,
            &format!("已独立恢复 {name}，请先检查网络和服务身份再启动。"),
            false,
        )
    }
}
pub(super) fn begin(ui: &Wizard, op: &str) {
    ui.invoke_reset_clock();
    ui.set_fraction(0.);
    ui.set_busy(true);
    ui.set_operation(
        match op {
            "start" => "启动选中实例",
            "restart-instances" => "重启运行中的实例",
            "stop" => "停止选中实例",
            "set-default" => "切换默认发行版",
            "autostart" => "设置实例登录启动",
            "elevate" => "申请管理员权限",
            "upgrade-agent" => "升级实例管理组件",
            "backup" => "备份 WSL 实例",
            "uninstall" if ui.get_purge() => "彻底卸载 WSL",
            "uninstall" => "卸载 WSL 实例",
            "cleanup-stale" => "清理失效注册",
            "restore" => "恢复 WSL 实例",
            "verify" => "校验备份",
            "diagnostics" => "导出完整诊断包",
            "snapshot" => "导出进度快照",
            "archives" => "扫描备份目录",
            _ => "刷新实例列表",
        }
        .into(),
    );
}
pub(super) fn end(ui: &Wizard) {
    ui.set_busy(false);
    ui.set_show_meter(true);
    if !ui.get_problem() && !ui.get_reboot() {
        ui.set_fraction(1.);
    }
}
fn prepare_draft(ui: &Wizard, draft: &software::Draft, t: wslctl_storage::Task) {
    ui.set_source_choice(wslctl_engine::AptSource::Keep.choice());
    ui.set_user_error("".into());
    ui.set_user_fixed(t.base_user.is_some());
    software::reset(
        ui,
        draft,
        wslctl_engine::SoftwareDraft::with_missing(
            t.software.selection.clone(),
            &t.software.missing(),
        ),
    );
    software::load(ui, &t.software);
    ui.set_utilities(false);
    ui.set_install_draft(false);
    ui.set_configuring(true);
    ui.set_minimal(false);
    ui.set_distro(t.target.distro.into());
    ui.set_location(t.target.location.into());
    ui.set_user(t.base_user.unwrap_or_else(|| "dev".into()).into());
    ui.set_can_update_fnm(draft.borrow().installed.has("fnm"));
    ui.set_can_update(draft.borrow().installed.has("ohmyzsh") && !t.software.pending);

    ui.set_setup(1);
    ui.set_page(0);
    message(ui, "", false);
}

fn action(ui: &Wizard, op: &str, draft: &software::Draft) -> Result<()> {
    if matches!(op, "deferred" | "enter")
        && ui.get_page() == 2
        && !ui.get_pending_list().is_empty()
        && !ui.get_resuming()
    {
        let (t, upgrade) = wizard::settings(&ui.get_distro())?;
        if upgrade.is_some()
            || t.software.missing().is_empty()
            || t.registration.as_deref() != Some(ui.get_selected_registration().as_str())
        {
            return Err(super::super::bad("请在软件管理中刷新并核实实例状态"));
        }
        if op == "enter" {
            return wizard::open_terminal(&t);
        }
        ui.set_selected_registration(t.registration.clone().unwrap_or_default().into());
        prepare_draft(ui, draft, t);
        return Ok(());
    }
    if op == "removals" && !ui.get_pending_remove() && ui.get_page() != 8 {
        ui.set_guest_id("".into());
    }
    if op != "removals"
        && matches!(
            op,
            "refresh"
                | "apps"
                | "backups"
                | "archives"
                | "install"
                | "doctor"
                | "reports"
                | "recovery"
        )
    {
        ui.set_pending_remove(false);
        ui.set_guest_id("".into());
    }
    use wizard::ManagerPage;
    if matches!(op, "purge" | "remove" | "review-stale") && ui.get_page() != 8
        || matches!(op, "uninstall" | "cleanup-stale") && ui.get_page() != 5
        || op == "uninstall" && !ui.get_cleanup_id().is_empty()
        || op == "purge" && (ui.get_snapshot().is_empty() || ui.get_rows().row_count() != 0)
    {
        return Err(super::super::bad("请在卸载管理中重新核对实例列表。"));
    }
    if (ui.get_resuming()
        || ui.get_recovery_blocked()
        || !ui.get_saved_token().is_empty()
        || ui.get_pending_remove())
        && matches!(
            op,
            "review-stale" | "cleanup-stale" | "set-default" | "restart-instances"
        )
    {
        return Err(super::super::bad("请先继续安装或放弃进度。"));
    }
    if (ui.get_resuming() || ui.get_recovery_blocked())
        && matches!(
            op,
            "backup"
                | "restore"
                | "software"
                | "upgrade-agent"
                | "remove"
                | "purge"
                | "uninstall"
                | "elevate"
        )
    {
        return Err(super::super::bad("请先继续安装或放弃进度。"));
    }
    if op == "install" && ui.get_page() == 0 && !ui.get_configuring() {
        return Ok(());
    }
    let snapshot = || {
        serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot())
            .map_err(|_| super::super::bad("请刷新列表"))
    };
    // Explain blockers in the original session, before raising a UAC prompt.
    if op == "purge" && cleanup::blocked(ui, &snapshot()?) {
        return Ok(());
    }
    if op == "elevate" || (op == "purge" && !ui.get_administrator()) {
        if ui.get_administrator() {
            return Ok(());
        }
        let destination = match (op, ui.get_page()) {
            ("purge", 8) => ManagerPage::Review,
            ("elevate", 10 | 11) => ManagerPage::Software,
            ("elevate", 9) => ManagerPage::Recovery,
            ("elevate", 8) => ManagerPage::Removals,
            ("elevate", 16) => ManagerPage::Backups,
            ("elevate", 4) => ManagerPage::Archives,
            ("elevate", 6) => ManagerPage::Doctor,
            ("elevate", 7) => ManagerPage::Reports,
            ("elevate", 0 | 14) if !ui.get_configuring() => ManagerPage::Install,
            ("elevate", 0 | 2) if ui.get_configuring() => ManagerPage::Software,
            ("elevate", 0 | 2 | 3) => ManagerPage::Home,
            _ => return Ok(()),
        };
        let previous = ui.get_report();
        begin(ui, "elevate");
        ui.set_report("请用当前 Windows 账号确认 UAC。".into());
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = wizard::request_manager(destination);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_busy(false);
                ui.set_report(previous);
                match result {
                    Ok(()) => {
                        let _ = ui.hide();
                    }
                    Err(e) => {
                        ui.set_elevation_error(e.message.into());
                        ui.set_elevation_modal(true);
                    }
                }
            });
        });
        return Ok(());
    }
    if matches!(
        op,
        "refresh"
            | "backups"
            | "apps"
            | "removals"
            | "archives"
            | "install"
            | "doctor"
            | "reports"
            | "diagnostics"
            | "recovery"
    ) {
        if ui.get_page() == 5 {
            clear_review(ui);
        }
        if ui.get_page() == 0 && op != "install" {
            ui.set_git_name("".into());
            ui.set_git_email("".into());
            if ui.get_setup() == 3 && ui.get_needs_git() {
                ui.set_setup(2);
            }
        }
    }
    ui.set_show_meter(false);
    ui.set_reboot(false);
    if op == "recovery" || (op == "install" && ui.get_recovery_blocked() && !ui.get_resuming()) {
        recovery::show(ui);
        return Ok(());
    }
    if op == "doctor" {
        if ui.get_page() == 0 && ui.get_install_draft() {
            ui.set_probe_name(ui.get_distro());
            ui.set_probe_path(ui.get_location());
        }
        ui.set_page(6);
        ui.invoke_detect();
        return Ok(());
    }
    if op == "reports" {
        ui.set_page(7);
        if ui.get_archive_path().is_empty() && !ui.get_install_archive().is_empty() {
            ui.set_archive_path(ui.get_install_archive());
            ui.set_report_status(format!("本次安装快照\n{}", ui.get_install_archive()).into());
            ui.set_report_problem(false);
        }
        return Ok(());
    }
    if op == "open-archive" {
        if wizard::open_report(ui.get_archive_path().as_str()).is_err() {
            ui.set_report_problem(true);
            ui.set_report_status("打开失败，请核对 ZIP 路径或重新导出。".into());
        }
        return Ok(());
    }
    if matches!(op, "snapshot" | "diagnostics") {
        let snapshot = op == "snapshot";
        ui.set_page(7);
        begin(ui, op);
        report(
            ui,
            if snapshot {
                "正在汇总本地事件…"
            } else {
                "正在检测环境和实例…"
            },
            false,
        );
        ui.set_archive_path("".into());
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = wslctl_windows::report(snapshot, None);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.invoke_poll();
                let (message, problem) = match result {
                    Ok(v) => {
                        let path = v["archive"].as_str().unwrap_or_default();
                        ui.set_archive_path(path.into());
                        let partial = v["incomplete"] == true
                            || !snapshot
                                && (v["hostAvailable"] != true || v["instancesAvailable"] != true);
                        let title = if partial {
                            "部分事件或环境信息不可用，已导出"
                        } else if snapshot && v["events"] == 0 {
                            "未找到本版本事件，快照内容有限"
                        } else if snapshot {
                            "已导出进度快照"
                        } else {
                            "已导出完整诊断包"
                        };
                        (format!("{title}\n{path}"), partial)
                    }
                    Err(e) => (e.message.to_owned(), true),
                };
                ui.set_report_status(message.into());
                ui.set_report_problem(problem);
                ui.set_problem(problem);
                end(&ui);
            });
        });
        return Ok(());
    }
    let root = ui.get_backup_root().to_string();
    let source = ui.get_source().to_string();
    let names: Vec<String> = ui
        .get_rows()
        .iter()
        .filter(|r| r.checked)
        .map(|r| r.name.to_string())
        .collect();
    let mut bound = None;
    let mut new_default = None;
    let req = match op {
        "restart-instances" if ui.get_page() == 3 => {
            if ui.get_restart_snapshot().is_empty()
                || ui.get_restart_snapshot() != ui.get_snapshot()
                || ui.get_restart_targets().is_empty()
                || ui.get_restart_targets() != ui.get_support_name()
            {
                return Err(crate::bad("实例已更改，请刷新列表。"));
            }
            bound = Some(snapshot()?);
            ui.set_restart_snapshot("".into());
            Request::RestartInstances
        }
        "review-instance" | "review-backup" if ui.get_page() == 3 => {
            let all = snapshot()?;
            let i = all
                .get(ui.get_active_instance() as usize)
                .ok_or_else(|| crate::bad("请刷新列表"))?;
            ui.set_guest_id(i.id.as_str().into());
            ui.set_guest_name(i.name.as_str().into());
            ui.set_page(if op == "review-backup" { 16 } else { 8 });
            clear_list(ui);
            picker::reset(ui);
            Request::Instances
        }
        "set-default" if ui.get_page() == 3 => {
            let all = snapshot()?;
            let name = ui.get_default_target().to_string();
            let item = all
                .iter()
                .find(|i| i.name == name && i.backup() && !i.default)
                .ok_or_else(|| super::super::bad("实例已更改，请刷新列表。"))?;
            new_default = Some(item.clone());
            bound = Some(all);
            Request::SetDefault { name }
        }
        "software" => {
            if names.len() != 1 || ui.get_resuming() {
                return Err(super::super::bad("请勾选一个受管实例并完成待续装任务"));
            }
            let (t, upgrade) = wizard::settings(&names[0])?;
            let original = snapshot()?;
            if !original.iter().any(|r| {
                r.kind == Kind::Managed
                    && r.name == names[0]
                    && Some(&r.id) == t.registration.as_ref()
            }) {
                return Err(super::super::bad("实例已更改，请刷新列表。"));
            }
            ui.set_selected_registration(t.registration.clone().unwrap_or_default().into());
            if let Some(old) = upgrade {
                ui.set_upgrade_version(old.into());
                ui.set_upgrade_name(names[0].as_str().into());
                ui.set_page(11);
                report(
                    ui,
                    "升级只安装新版管理程序并核验原配置，已安装软件和旧程序都会保留。",
                    false,
                );
                return Ok(());
            }
            prepare_draft(ui, draft, t);
            return Ok(());
        }
        "install" | "debian-settings" => {
            if !ui.get_saved_token().is_empty()
                && let Some(registered) = wizard::waiting_install(ui.get_saved_token().as_str())?
            {
                restart::install(ui, registered, ui.get_auto(), false);
                return Ok(());
            }
            if ui.get_install_draft() && !ui.get_resuming() {
                ui.set_page(0);
                message(ui, "", false);
                return Ok(());
            }
            if op == "install" && !ui.get_resuming() {
                library::open(ui);
                return Ok(());
            }
            ui.set_install_draft(!ui.get_resuming());
            if !ui.get_resuming() {
                ui.set_minimal(false);
                ui.set_user("dev".into());
                ui.set_source_choice(ui.get_apt_default());
                ui.set_user_error("".into());
                ui.set_user_fixed(false);
                ui.set_custom_location(false);
                ui.invoke_target_edited();
                ui.invoke_validate_name();
            }
            ui.set_utilities(false);
            ui.set_configuring(false);
            ui.set_can_update(false);
            ui.set_can_update_fnm(false);
            ui.set_setup(0);
            software::reset(ui, draft, Default::default());
            ui.set_page(0);
            message(ui, "", false);
            return Ok(());
        }
        "upgrade-agent" if ui.get_page() == 11 => {
            let name = ui.get_upgrade_name().to_string();
            let expected = ui.get_selected_registration().to_string();
            begin(ui, op);
            report(ui, "正在核对实例、日常账号和已装组件…", false);
            let weak = ui.as_weak();
            thread::spawn(move || {
                let result = wslctl_windows::upgrade_agent(&name, Some(&expected));
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.invoke_poll();
                    end(&ui);
                    match result {
                        Ok(_) => {
                            ui.set_page(10);
                            ui.invoke_manage("software".into());
                        }
                        Err(e) => report(
                            &ui,
                            &format!("{}  [{}]，原登记保留。", e.message, e.reason),
                            true,
                        ),
                    }
                });
            });
            return Ok(());
        }
        "refresh" | "apps" | "removals" | "refresh-review" | "backups" => {
            ui.set_page(match op {
                "refresh" => 3,
                "backups" => 16,
                "apps" => 10,
                _ => 8,
            });
            clear_list(ui);
            picker::reset(ui);
            Request::Instances
        }
        "archives" => {
            picker::reset(ui);
            ui.set_page(4);
            ui.set_source("".into());
            Request::Backups { root }
        }
        "verify" => Request::Verify { source },
        "restore" => {
            let name = ui.get_restore_name().to_string();
            let mut location = ui.get_destination().to_string();
            if ui.get_restore_conflict() || source.is_empty() || name.is_empty() {
                return Err(super::super::bad("请选择备份并输入新实例名"));
            }
            if location.is_empty() {
                location = wslctl_windows::location(&name)?
            }
            Request::Restore {
                source,
                name,
                location,
            }
        }
        "backup" if ui.get_page() == 16 => {
            if names.len() != 1 {
                return Err(super::super::bad("请刷新列表"));
            }
            let preview = ui
                .get_preview_time()
                .parse()
                .map_err(|_| crate::bad("请刷新列表"))?;
            if management::backup_name(&names[0], preview) != ui.get_backup_preview().as_str() {
                return Err(crate::bad("请刷新列表"));
            }
            bound = Some(snapshot()?);
            Request::Backup {
                names,
                root,
                preview: Some(preview),
            }
        }
        "review-stale" => {
            let all = snapshot()?;
            let (item, kind) = cleanup::target(ui, &all)
                .ok_or_else(|| super::super::bad("请在卸载管理中重新核对实例列表。"))?;
            // The single stale registration is independent of any checked batch.
            let rows = ui
                .get_rows()
                .iter()
                .map(|mut row| {
                    row.checked = false;
                    row
                })
                .collect::<Vec<_>>();
            ui.set_rows(ModelRc::from(rows.as_slice()));
            selection(ui);
            clear_review(ui);
            ui.set_cleanup_id(item.id.as_str().into());
            ui.set_cleanup_path(item.location.as_str().into());
            ui.set_selected(item.name.as_str().into());
            ui.set_external(kind == Kind::External);
            default_choices(ui, &all, &[item], item.default);
            ui.set_page(5);
            summary(ui, false, |lang| {
                let origin = match kind {
                    Kind::Managed => "受管",
                    Kind::Restored => "已恢复",
                    _ => "外部",
                };
                format!(
                    "{}   {}\n{}\n{}",
                    item.name,
                    lang.render(origin),
                    item.location,
                    item.id
                )
            });
            return Ok(());
        }
        "cleanup-stale" => {
            let all = snapshot()?;
            let req =
                cleanup::request(ui, &all).ok_or_else(|| super::super::bad("请确认卸载目标"))?;
            bound = Some(all);
            req
        }
        "remove" | "purge" => {
            if op == "remove" && names.len() != 1 {
                return Err(super::super::bad("请选择一个可卸载的实例。"));
            }
            let all = snapshot()?;
            let purge = op == "purge";
            if purge && !all.is_empty() {
                return Err(crate::bad("请先逐个卸载所有实例。"));
            }
            clear_review(ui);
            ui.set_purge(purge);
            let selected = all
                .iter()
                .filter(|i| {
                    purge || (i.backup() && i.kind != Kind::Linked && names.contains(&i.name))
                })
                .collect::<Vec<_>>();
            if !purge && (names.is_empty() || selected.len() != names.len()) {
                return Err(super::super::bad(
                    "请选择可卸载的实例。系统保护和身份异常实例将保留。",
                ));
            }
            ui.set_external(purge || selected.iter().any(|i| i.kind == Kind::External));
            ui.set_selected(
                if !purge && names.len() == 1 {
                    names[0].clone()
                } else {
                    removal_title(ui)
                }
                .into(),
            );
            default_choices(
                ui,
                &all,
                &selected,
                !purge && selected.iter().any(|i| i.default),
            );
            ui.set_page(5);
            summary(ui, false, |lang| {
                let protected = lang.render("（应用内部）");
                selected
                    .iter()
                    .map(|i| {
                        let label = if i.kind == Kind::Protected {
                            protected.as_str()
                        } else {
                            ""
                        };
                        format!("{}{label}   {}", i.name, i.location)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            return Ok(());
        }
        "uninstall" => {
            if ui.get_confirmation() != ui.get_selected() || (!ui.get_purge() && names.is_empty()) {
                return Err(super::super::bad("请确认卸载目标"));
            }
            let all = snapshot()?;
            if (ui.get_purge() && !all.is_empty()) || (!ui.get_purge() && names.len() != 1) {
                return Err(crate::bad("请刷新列表"));
            }
            let confirmed = all.iter().map(|i| i.name.clone()).collect();
            bound = Some(all);
            if ui.get_purge() {
                Request::Purge {
                    root: None,
                    confirm: confirmed,
                    platform_ack: ui.get_external_ack(),
                }
            } else {
                Request::Uninstall {
                    confirm: names.clone(),
                    names,
                    all: false,
                    root: (!ui.get_skip_backup()).then_some(root),
                    allow_external: ui.get_external() && ui.get_external_ack(),
                    replacement: ui
                        .get_change_default()
                        .then(|| ui.get_replacement().to_string()),
                }
            }
        }
        _ => return Err(super::super::bad("未知操作")),
    };
    let write = matches!(
        req,
        Request::Restore { .. }
            | Request::Purge { .. }
            | Request::Uninstall { .. }
            | Request::Backup { .. }
    );
    let review = op == "refresh-review" && ui.get_administrator();
    let cleanup = matches!(req, Request::CleanupStale { .. });
    let restart = matches!(req, Request::RestartInstances);
    let detect = op == "refresh" || write;
    begin(ui, op);
    report(ui, "正在核对本机状态…", false);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let archives = matches!(req, Request::Backups { .. });
        let result = management::execute(req, false, bound).and_then(|mut value| {
            if archives {
                let all = management::execute(Request::Instances, false, None)?;
                let items: Vec<Instance> = serde_json::from_value(all["instances"].clone())
                    .map_err(|_| crate::bad("请刷新列表"))?;
                value["names"] =
                    serde_json::json!(items.into_iter().map(|i| i.name).collect::<Vec<_>>());
            }
            Ok(value)
        });
        if restart || cleanup || new_default.is_some() {
            let fresh = management::execute(Request::Instances, false, None);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.invoke_poll();
                if restart {
                    finish_restarts(&ui, result, fresh);
                } else {
                    finish_registration_change(&ui, result, fresh, new_default);
                }
                end(&ui);
            });
            return;
        }
        let refresh =
            (write && result.is_ok()).then(|| management::execute(Request::Instances, false, None));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.invoke_poll();
            match result {
                Ok(data) => {
                    let reboot = data["restartRequired"] == true;
                    ui.set_reboot(reboot);
                    if reboot {
                        let hint = if data["failed"] == true {
                            "卸载未全部完成。已更改的系统组件需要重启，请先检查卸载结果。"
                        } else {
                            restart::PURGE
                        };
                        restart::show(&ui, hint, true);
                        if data["restartReminderFailed"] == true {
                            ui.set_restart_error(
                                "无法保存提醒。请保存所有工作，在关闭程序前安排重启。".into(),
                            );
                        }
                    }
                    show(&ui, data, refresh);
                }
                Err(e) => {
                    ui.set_confirmation("".into());
                    ui.set_external_ack(false);
                    report(&ui, &format!("{}  [{}]", e.message, e.reason), true)
                }
            }
            end(&ui);
            if detect {
                ui.invoke_nat_action("detect".into());
            }
            if review && !ui.get_problem() && !ui.get_snapshot().is_empty() {
                ui.invoke_manage("purge".into());
            }
        });
    });
    Ok(())
}
pub(super) fn connect(ui: &Wizard, draft: software::Draft) {
    let weak = ui.as_weak();
    ui.on_start_instance(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_busy() || ui.get_page() != 3 {
            return;
        }
        let Some(item) = serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot())
            .ok()
            .and_then(|all| {
                all.into_iter()
                    .find(|i| i.name == name.as_str() && i.backup() && !i.running)
            })
        else {
            return;
        };
        begin(&ui, "start");
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = wslctl_windows::library::start(&item.name, &item.id);
            let fresh = management::execute(Request::Instances, false, None);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                end(&ui);
                if refresh_sessions(&ui, fresh) {
                    summary(&ui, false, |lang| {
                        format!("{}   {}", item.name, lang.render("运行中"))
                    });
                }
                if let Err(e) = result {
                    report(&ui, e.message, true)
                }
            });
        });
    });
    let weak = ui.as_weak();
    ui.on_pick_item(move |index| {
        if let Some(ui) = weak.upgrade()
            && !ui.get_busy()
            && !ui.get_pending_remove()
        {
            picker::choose(&ui, index);
        }
    });
    let weak = ui.as_weak();
    ui.on_restore_edited(move || {
        if let Some(ui) = weak.upgrade() {
            picker::restore_fields(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_browse_restore(move || {
        if let Some(ui) = weak.upgrade()
            && ui.get_page() == 4
            && let Some(owner) = runtime::window_handle(&ui)
        {
            if wslctl_engine::validate_new_instance(&ui.get_restore_name()).is_err() {
                return report(&ui, "请选择备份并输入新实例名", true);
            }
            match wizard::select_directory(owner) {
                Ok(Some(path)) => {
                    ui.set_custom_destination(true);
                    ui.set_destination(
                        std::path::Path::new(&path)
                            .join(ui.get_restore_name().as_str())
                            .to_string_lossy()
                            .as_ref()
                            .into(),
                    );
                }
                Err(e) => report(&ui, e.message, true),
                _ => (),
            }
        }
    });
    ui.set_backup_root(wslctl_windows::backup_location().unwrap_or_default().into());
    let weak = ui.as_weak();
    ui.on_select_instance(move |name, on| {
        if let Some(ui) = weak.upgrade()
            && matches!(ui.get_page(), 3 | 10)
            && !ui.get_busy()
        {
            let rows = ui
                .get_rows()
                .iter()
                .map(|mut row| {
                    row.checked = on && row.allowed && row.name == name;
                    row
                })
                .collect::<Vec<_>>();
            ui.set_rows(ModelRc::from(rows.as_slice()));
            selection(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_selection_changed(move || {
        if let Some(ui) = weak.upgrade() {
            selection(&ui)
        }
    });
    let weak = ui.as_weak();
    ui.on_manage(move |op| {
        if let Some(ui) = weak.upgrade()
            && !ui.get_restart_modal()
            && !ui.get_restarting()
            && !ui.get_blocked()
            && !ui.get_exporting()
            && !ui.get_discard_modal()
            && !ui.get_elevation_modal()
            && !ui.get_busy()
            && !ui.get_scanning()
            && ui.get_page() != 1
            && let Err(e) = action(&ui, &op, &draft)
        {
            if matches!(op.as_str(), "enter" | "deferred") {
                ui.set_detail(e.message.into());
            } else {
                report(&ui, e.message, true)
            }
        }
    })
}
