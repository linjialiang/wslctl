use super::*;
use serde_json::Value;
use wslctl_windows::management::{self, Instance, Request};

fn reset(ui: &Wizard) {
    ui.set_guest_conflict(false);
    ui.set_guest_rename(false);
    ui.set_guest_repair("".into());
    ui.set_guest_release(false);
    ui.set_new_user("".into());
    ui.set_repair_error("".into());
}
fn display(ui: &Wizard, v: Value) {
    reset(ui);
    let write = v["canWrite"] == true;
    let conflict = v["conflict"].as_str();
    let account = match conflict {
        Some("account.taken") => "同名账号已存在",
        Some("account.group") => "同名组已存在",
        Some("account.home") => "主目录已占用",
        Some("account.uid") => "默认 UID 已占用",
        Some(_) => "用户名不可用",
        None if v["accountBound"] == true => "已核实绑定",
        None => "未发现绑定冲突",
    };
    let lock = match v["locked"].as_bool() {
        Some(true) => "占用",
        Some(false) => "空闲",
        None => "未知",
    };
    let source = match v["sources"].as_str() {
        Some("matched") => "三个仓库配置匹配",
        Some("existing") => "沿用原配置",
        Some("missing") => "尚无托管源",
        _ => "配置不匹配",
    };
    let ca_state = v["caPackageState"].as_str();
    let ca_label = match ca_state {
        Some("installed") => "已安装",
        Some("not-installed") => "未安装",
        Some("config-files") => "仅保留配置",
        Some("half-installed") => "安装中断",
        Some("unpacked") => "已解包，待配置",
        Some("half-configured") => "配置中断",
        Some("triggers-awaited") => "等待触发器",
        Some("triggers-pending") => "触发器待处理",
        _ => "状态未知",
    };
    let num = |key: &str, divisor: u64| {
        v[key]
            .as_u64()
            .map(|n| (n / divisor).to_string())
            .unwrap_or_else(|| "未知".into())
    };
    let summary = format!(
        "Debian {}  ·  {}     日常账号  {} \n包管理锁  {lock}    dpkg  {}    APT 检查退出码  {} \n软件源  {source}    CA 证书包文件  {}\nca-certificates  {ca_label} {}    候选 {}\n可用空间  Windows {} MiB    Debian {} MiB    inode {}",
        v["versionId"].as_str().unwrap_or_default(),
        v["codename"].as_str().unwrap_or_default(),
        account,
        if v["auditClean"] == true {
            "正常"
        } else {
            "待核对"
        },
        v["checkExit"],
        match v["caBundlePresent"].as_bool() {
            Some(true) => "已确认",
            Some(false) => "缺失或权限异常",
            None => "未确认",
        },
        v["caInstalledVersion"].as_str().unwrap_or_default(),
        v["caCandidateVersion"].as_str().unwrap_or("未知"),
        num("hostFreeBytes", 1048576),
        num("freeKiB", 1024),
        num("freeInodes", 1)
    );
    ui.set_guest_summary(summary.into());
    ui.set_guest_conflict(write && conflict.is_some());
    ui.set_guest_rename(write && v["canRename"] == true);
    ui.set_guest_release(write && v["releaseConfirmed"] == false);
    if write {
        ui.set_guest_repair(v["repair"].as_str().unwrap_or_default().into());
    }
    let hint = if !write {
        if ui.get_can_migrate() {
            "请返回修复与续装，先备份并迁移旧任务，再重新检查。"
        } else {
            "请先返回并继续核验发行版身份。"
        }
    } else if conflict.is_some() && !ui.get_guest_rename() {
        "默认 UID 不可用。换名字也无法解决。可跳过用户及软件配置，或进入卸载管理。不会接管已有用户。"
    } else if conflict.is_some() {
        "原用户、组和文件会保留。可改用未占用的名称，跳过个人配置，或转到卸载管理。"
    } else if v["locked"] == true {
        "请等待持锁进程正常退出，再检查一次。请勿删除锁文件。"
    } else if v["releaseConfirmed"] == false {
        "目标为其他 Debian 版本。请先核对上方版本与代号。"
    } else if v["repair"] == "dpkg" {
        "请先备份，再选择「完成待配置的软件包」。修复后会复检，复检通过后可继续原任务。"
    } else if v["auditClean"] != true
        || v["checkExit"] != 0
        || !matches!(
            ca_state,
            Some("installed" | "not-installed" | "config-files")
        )
    {
        "发现包管理异常。只有证据明确时才会提供修复。若未提供，请保留进度并导出报告。"
    } else {
        "检查完成。可返回修复与续装继续上次安装。源配置匹配不代表网络可达。"
    };
    ui.set_guest_hint(hint.into());
}
fn stop(ui: &Wizard, name: String) {
    let Ok(all) = serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot()) else {
        return;
    };
    if !all
        .iter()
        .any(|i| i.name == name && i.running && i.backup())
    {
        return;
    }
    let refresh = ui.get_page() == 3;
    manager::begin(ui, "stop");
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = management::execute(Request::Stop { name: name.clone() }, false, Some(all));
        let fresh = refresh.then(|| management::execute(Request::Instances, false, None));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            manager::end(&ui);
            if let Some(fresh) = fresh {
                if !manager::refresh_sessions(&ui, fresh) {
                    return;
                }
            } else {
                ui.invoke_nat_action("detect".into());
            }
            match result {
                Ok(_) => {
                    if !refresh {
                        let rows = ui
                            .get_rows()
                            .iter()
                            .map(|mut row| {
                                if row.name.as_str() == name {
                                    row.running = false;
                                    row.description =
                                        row.description.replace("运行中", "已停止").into();
                                }
                                row
                            })
                            .collect::<Vec<_>>();
                        ui.set_rows(slint::ModelRc::from(rows.as_slice()));
                    }
                    ui.set_problem(false);
                    ui.set_report(
                        format!("已确认 {name} 停止。其他实例及登录启动设置保留。").into(),
                    );
                }
                Err(e) => {
                    ui.set_problem(true);
                    ui.set_report(format!("{} · {}", e.message, e.reason).into());
                }
            }
        });
    });
}
fn run(op: &str, token: &str, id: &str, name: &str, user: &str) -> Result<Option<Value>> {
    let (target, current) = wizard::registered_progress(token)?;
    if current != id || target.distro != name {
        return Err(crate::bad("实例已变化，请重新检测。"));
    }
    match op {
        "inspect" => return wizard::inspect_guest(Some(token), name).map(Some),
        "stop" => {
            let all = management::execute(Request::Instances, false, None)?;
            let bound: Vec<Instance> = serde_json::from_value(all["instances"].clone())
                .map_err(|_| crate::bad("无法核实实例清单"))?;
            if !bound.iter().any(|i| i.id == id && i.name == name) {
                return Err(crate::bad("实例已变化，请重新检测。"));
            }
            management::execute(Request::Stop { name: name.into() }, false, Some(bound))?;
        }
        "abandon" => wizard::abandon_for_removal(token, id)?,
        "release" => wizard::confirm_release(token)?,
        "skip" => wizard::resolve_account(token, None)?,
        "rename" => wizard::resolve_account(token, Some(user))?,
        "dpkg" | "dependencies" => return wizard::repair_guest(token, op).map(Some),
        _ => return Err(crate::bad("请重新检查实例。")),
    }
    Ok(None)
}
fn complete(ui: &Wizard, result: Result<Option<Value>>, op: &str, id: String, name: String) {
    ui.set_scanning(false);
    match result {
        Err(e) => {
            let msg = format!("{} · {}", e.message, e.reason);
            if ui.get_page() == 8 {
                ui.set_problem(true);
                ui.set_report(msg.into());
            } else {
                if matches!(op, "dpkg" | "dependencies" | "inspect") {
                    reset(ui);
                    ui.set_guest_summary("请重新检查原实例，确认当前软件包状态。".into());
                }
                ui.set_repair_error("".into());
                ui.set_guest_hint(msg.into());
            }
        }
        Ok(Some(v)) => {
            display(ui, v);
            if op != "inspect" {
                ui.set_guest_hint("包管理器修复和复检已完成，可返回修复与续装继续安装。".into());
            }
        }
        Ok(None) if op == "stop" => {
            reset(ui);
            ui.set_guest_summary("已确认目标实例停止。".into());
            ui.set_guest_hint("再次检查会启动实例。可直接进入卸载管理。".into());
        }
        Ok(None) if op == "abandon" => {
            recovery::clear(ui);
            ui.set_recovery_blocked(false);
            ui.set_guest_id(id.into());
            ui.set_guest_name(name.into());
            ui.invoke_manage("removals".into());
        }
        Ok(None) if op == "skip" => {
            recovery::clear(ui);
            ui.set_recovery_blocked(false);
            ui.set_install_draft(false);
            ui.set_configuring(false);
            ui.set_setup(0);
            ui.set_page(9);
            ui.set_recovery_title("已保留发行版".into());
            ui.set_recovery_detail(
                "已结束本次安装。跳过日常账号和选装软件，保留已有用户和文件。".into(),
            );
            ui.set_recovery_info(
                "请在「我的实例」中核对发行版。首次启动时 Debian 仍可能要求创建用户。".into(),
            );
        }
        Ok(None) => recovery::show(ui),
    }
}
fn action(ui: &Wizard, op: &str, name: String) {
    if ui.get_busy() || ui.get_scanning() || ui.get_exporting() {
        return;
    }
    if matches!(ui.get_page(), 3 | 8) && op == "stop" {
        return stop(ui, name);
    }
    if name != ui.get_guest_name().as_str()
        || ui.get_guest_id().is_empty()
        || ui.get_recovery_token().is_empty()
    {
        return;
    }
    match (ui.get_page(), op) {
        (9, "open") => {
            reset(ui);
            ui.set_page(15);
            ui.set_guest_summary("已核对当前 Windows 账号、注册 ID 和实例目录。\n请关闭正在等待开户的终端，再点击「启动并检查实例」。".into());
            ui.set_guest_hint(
                "检查不会修改软件源或创建用户。若实例内有未保存的工作，请先保存再停止。".into(),
            );
            return;
        }
        (15, "removals") => {
            ui.set_pending_remove(true);
            ui.invoke_manage("removals".into());
            return;
        }
        (8, "abandon") if ui.get_pending_remove() && ui.get_checked_count() == 1 => (),
        (15, "stop" | "inspect" | "skip" | "rename" | "release" | "dpkg" | "dependencies") => (),
        _ => return,
    }
    let id = ui.get_guest_id().to_string();
    let token = ui.get_recovery_token().to_string();
    let user = ui.get_new_user().to_string();
    ui.set_scanning(true);
    ui.invoke_reset_clock();
    let weak = ui.as_weak();
    let op = op.to_string();
    thread::spawn(move || {
        let result = run(&op, &token, &id, &name, &user);
        let _ = weak.upgrade_in_event_loop(move |ui| complete(&ui, result, &op, id, name));
    });
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_support(move |op, name| {
        if let Some(ui) = weak.upgrade() {
            action(&ui, &op, name.to_string());
        }
    });
}
