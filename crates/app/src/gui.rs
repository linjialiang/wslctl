mod catalog;
mod distribution;
mod gitea;
mod keys;
mod library;
mod manager;
mod nat;
mod paths;
mod pause;
mod preferences;
mod recovery;
mod repair;
mod report;
mod restart;
mod runtime;
mod software;
mod support;
use slint::Model;
use slint::{CloseRequestResponse, ComponentHandle};
use std::{process::ExitCode, sync::mpsc, thread, time::Duration};
use wslctl_catalog::Catalog;
use wslctl_engine::GitIdentity;
use wslctl_storage::{Software, Target};
use wslctl_windows::{
    Result,
    i18n::{self, Language},
    progress::{self, Event},
    wizard::{self, Job, Outcome},
};
slint::slint! {export {Wizard,OptionRow,InstanceRow,ArchiveRow,TaskRow,PlatformState,AccountRow} from "src/wizard.slint";}

fn language(chinese: bool) -> Language {
    if chinese {
        Language::Chinese
    } else {
        Language::English
    }
}

fn setup_language(ui: &Wizard) {
    ui.set_chinese(wslctl_windows::preferences::chinese());
    ui.on_localize(|value, chinese| language(chinese).render(&value).into());
    let weak = ui.as_weak();
    ui.on_language_changed(move |chinese| {
        let Some(ui) = weak.upgrade() else { return };
        let lang = language(chinese);
        if ui.get_distribution_placeholder() {
            ui.get_distribution_options()
                .set_row_data(0, lang.render("请选择发行版…").into());
        }
        if ui.get_choices().row_count() > 0 {
            ui.get_choices()
                .set_row_data(0, lang.render("请选择保留的发行版").into());
        }
        if ui.get_page() == 5 && (ui.get_purge() || ui.get_checked_count() > 1) {
            // The confirmation token must always match the text shown to the user.
            ui.set_selected(manager::removal_title(&ui).into());
        }
        if wslctl_windows::preferences::save_language(lang).is_err() {
            message(&ui, "本次语言已切换，无法保存语言偏好。", true);
        }
    });
}

fn tone(status: &str) -> i32 {
    if matches!(status, "待补装" | "等待依赖" | "已暂缓") {
        return 4;
    }
    if matches!(status, "正在下载" | "正在安装" | "正在解包") {
        return 1;
    }
    match i18n::id(status) {
        "gui.processing" | "more.in-progress" | "more.verifying" | "more.configuring" => 1,
        "gui.waiting" | "more.pending" => 2,
        "gui.failed" | "sys.backup-failed" => 3,
        _ => 0,
    }
}
fn message(ui: &Wizard, text: &str, problem: bool) {
    ui.set_problem(problem);
    ui.set_notice(text.into());
}
fn read_target(ui: &Wizard) -> Result<Target> {
    let probe = ui.get_page() == 6;
    let name = if probe {
        ui.get_probe_name()
    } else {
        ui.get_distro()
    }
    .to_string();
    let catalog = Catalog::embedded().map_err(|_| super::bad("组件清单错误"))?;
    wslctl_engine::plan(&catalog, Some(&name), None).map_err(super::bad)?;
    let mut location = if probe {
        ui.get_probe_path()
    } else {
        ui.get_location()
    }
    .to_string();
    if location.is_empty() {
        location = wslctl_windows::location(&name)?
    }
    if !wslctl_windows::validate_location(&location) {
        return Err(super::bad(
            "请填写本地磁盘的完整目录，例如 D:\\WSL\\Debian-wslctl",
        ));
    }
    Ok(Target {
        distro: name,
        location,
    })
}
fn inspect(t: Target, detailed: bool) -> Result<(String, bool)> {
    let c = Catalog::embedded().map_err(|_| super::bad("组件清单错误"))?;
    let r = wslctl_windows::execute(&c, "doctor", Some(t), None, None, Software::default())?;
    let gb = r["freeBytes"].as_u64().unwrap_or(0) as f64 / 1073741824.;
    let problem = if r["prerequisitesMet"] != true {
        "请检查系统版本、虚拟化和磁盘可用空间（至少 4 GiB）。"
    } else if r["runtimeAction"] == "restart" {
        "WSL 平台正在等待 Windows 重启。请保存工作后重启，再打开「安装实例」。"
    } else if r["runtimeAction"] == "update-required" {
        "请先继续原安装任务或在「安装实例」更新和核验 WSL，当前已暂停查询发行版。"
    } else if r["runtimeAction"] == "install" {
        "未检测到可用的运行时。请到「安装实例」安装 WSL 平台。"
    } else if r["runtimeAction"] == "update" {
        "当前 WSL 版本低于 2.5.9。请到「安装实例」更新 WSL 平台。"
    } else if r["registered"] == true {
        "实例名已被占用，请更换名称。"
    } else if r["targetEmpty"] != true {
        "请选择空目录。"
    } else if r["runtimeAction"] == "unknown" {
        "无法确认 WSL 版本，请先核实运行时。"
    } else {
        ""
    };
    let summary = format!("Windows {}    ·    可用空间 {gb:.1} GiB", r["build"]);
    if detailed {
        let feature = |key: &str| match r["features"][key].as_str() {
            Some("Enabled") => "已启用",
            Some("Disabled") => "未启用",
            Some("Enable Pending") => "等待重启",
            _ if r["administrator"] != true => "需管理员检测",
            _ => "未知",
        };
        let runtime = match r["runtime"].as_str() {
            Some("bootstrap") => "待安装",
            Some("unknown") | None => "未知",
            Some(v) => v,
        };
        let yes = |key: &str| if r[key] == true { "是" } else { "否" };
        let note = if problem.is_empty() {
            "当前目标符合基础安装条件。"
        } else {
            problem
        };
        let result = format!(
            "{summary}\n64 位系统  {}    ·    虚拟化可用  {}\nWSL 版本  {runtime}\nLinux 子系统  {}    ·    虚拟机平台  {}\n实例名已占用  {}    ·    目录可用  {}\n\n{note}",
            yes("x64"),
            yes("virtualization"),
            feature("Microsoft-Windows-Subsystem-Linux"),
            feature("VirtualMachinePlatform"),
            yes("registered"),
            yes("targetEmpty")
        );
        return Ok((result, !problem.is_empty()));
    }
    if problem.is_empty() {
        Ok((
            format!("{summary}\n已通过基础条件检查，目标实例与目录可用。"),
            false,
        ))
    } else {
        Ok((format!("{summary}\n{problem}"), true))
    }
}
fn log(ui: &Wizard, text: &str) {
    let history = ui.get_history();
    let mut lines: Vec<_> = history.lines().collect();
    if lines.last().copied() != Some(text) {
        lines.push(text)
    }
    ui.set_history(lines[lines.len().saturating_sub(4)..].join("\n").into());
}
fn update(ui: &Wizard, event: Event, speed: Option<String>) {
    let minimal = ui.get_minimal();
    let (label, fraction) = match event {
        Event::AptPlan(_) => return,
        Event::AptPackages { stage, names } => {
            ui.set_stage_id(stage.into());
            let action = progress::apt_stage(stage);
            let label = format!("{action}  ·  {}", names.join(", "));
            (label, ui.get_fraction())
        }
        Event::AptFailure(r) => {
            if r.valid() {
                ui.set_apt_failure(r.summary().into());
            }
            return;
        }
        Event::Targets(_) | Event::Work { .. } | Event::Item { .. } | Event::Batch { .. } => return,
        Event::Version { id, version } => {
            log(ui, &format!("{id} v{version}"));
            let stage = ui.get_headline();
            let label = stage.split("  ·  v").next().unwrap_or(&stage);
            ui.set_headline(format!("{label}  ·  v{version}").into());
            return;
        }
        Event::Waiting { seconds } => {
            if ui.get_download() >= 0. || ui.get_software_question() {
                return;
            }
            ui.set_status(
                if ui.get_stage_id() == "gui.download-and-install-debian-via-wsl" {
                    format!("已等待 WSL {seconds} 秒，系统未提供下载字节数").into()
                } else {
                    format!("已等待子进程 {seconds} 秒，尚未返回结果").into()
                },
            );
            return;
        }
        Event::Attempt(n) => {
            ui.set_download(-1.);
            ui.set_status(format!("正在连接下载源，第 {n} / 3 次尝试").into());
            return;
        }
        Event::Download { received, total } => {
            ui.set_download(
                total
                    .filter(|n| *n > 0)
                    .map_or(-1., |n| (received as f32 / n as f32).min(1.)),
            );
            let mb = received as f64 / 1048576.;
            let text = match total {
                Some(n) if n > 0 => format!(
                    "已下载 {mb:.1} / {:.1} MiB    ·    {:.0}%",
                    n as f64 / 1048576.,
                    received as f64 * 100. / n as f64
                ),
                _ => format!("已下载 {mb:.1} MiB"),
            };
            ui.set_status({
                speed.map_or_else(
                    || text.as_str().into(),
                    |rate| format!("{text}    ·    {rate}").into(),
                )
            });
            return;
        }
        Event::Stage(label) => {
            let id = i18n::id(label);
            ui.set_stage_id(id.into());
            let step = match id {
                "gui.enable-windows-features" => 1,
                "gui.check-the-wsl-runtime" | "gui.query-local-wsl-version" => 2,
                "gui.install-the-wsl-runtime-through-microsoft-without"
                | "gui.update-wsl-with-wsl-exe-update"
                | "gui.update-wsl-via-web-download"
                | "gui.verify-updated-wsl-version"
                | "gui.updating-wsl-older-than-2-5-9"
                | "gui.read-local-wsl-x64-msi"
                | "gui.download-microsoft-wsl-x64-msi-from-github"
                | "gui.verify-wsl-x64-msi-size-and-sha" => 3,
                "gui.verify-microsoft-package-signature"
                | "gui.waiting-for-windows-installer-to-install-wsl"
                | "gui.download-microsoft-wsl-installer" => 3,
                "gui.prepare-debian-installation-via-wsl"
                | "gui.check-native-wsl-installation-support"
                | "gui.check-wsl-distribution-source"
                | "gui.query-available-distributions-from-microsoft-wsl"
                | "gui.waiting-for-debian-selection" => 4,
                "gui.verify-debian-installation-target"
                | "gui.download-and-install-debian-via-wsl" => 5,
                "gui.read-debian-system-information"
                | "gui.save-debian-registration"
                | "gui.verify-debian-registration" => 6,
                "gui.verify-instance-and-distribution" => 6,
                "gui.deploy-native-linux-agent" => 7,
                "gui.initialize-regular-debian-account" => 8,
                "gui.restart-target-debian-instance" => 10,
                _ => 0,
            };
            ui.set_status(
                match id {
                    "gui.waiting-for-administrator-approval-check-uac-277"
                    | "gui.waiting-for-git-installation-choice"
                    | "gui.waiting-for-apt-repair-approval" => "请检查是否有其他窗口等待操作",
                    "gui.query-available-distributions-from-microsoft-wsl" => {
                        "正在查询微软在线列表，尚未安装 Debian"
                    }
                    "gui.waiting-for-debian-selection" => "请核对下方的 Debian 发行版",
                    "gui.download-and-install-debian-via-wsl" => {
                        "由 WSL 下载并注册，系统未提供下载字节数"
                    }
                    "gui.install-the-wsl-runtime-through-microsoft-without" => {
                        "wsl --install --no-distribution  ·  正在等待系统完成"
                    }
                    "gui.updating-wsl-older-than-2-5-9" => "wsl --update  ·  正在等待系统完成",
                    "gui.waiting-for-windows-installer-to-install-wsl" => {
                        "系统操作可能需要数分钟，请勿中断"
                    }
                    _ => "正在执行此步骤",
                }
                .into(),
            );
            (
                label.to_string(),
                step as f32 / if minimal { 7.0 } else { 24.0 },
            )
        }
        Event::Detail { id, status } => {
            ui.set_stage_id(id.into());
            let name = progress::detail_label(id);
            let action = match status {
                "verified" => "已核验",
                "done" => "已完成",
                _ => "正在执行",
            };
            ui.set_status(if id.starts_with("apt-") {
                format!(
                    "{}    ·    {}",
                    action,
                    repair::source(ui.get_source_choice(), true)
                        .unwrap_or_default()
                        .label()
                )
                .into()
            } else {
                action.into()
            });
            (name.to_owned(), ui.get_fraction())
        }
        Event::Plan(ids) => {
            ui.set_stages(slint::ModelRc::from(ids.as_slice()));
            return;
        }
        Event::Component { index, check } => {
            ui.set_stage_id("component".into());
            let stages = ui.get_stages();
            let count = stages.row_count();
            let Some(pos) = stages.iter().position(|n| n == index as i32) else {
                return;
            };
            let names = [
                "APT 与基础软件包",
                "日常账号与项目目录",
                "默认用户与 systemd",
                "双账号 Git 配置",
                "Zsh 与所选插件",
                "OpenSSH 服务",
                "Docker 与所选扩展",
                "fnm 与所选运行时",
            ];
            let action = if check { "核验" } else { "配置" };
            ui.set_status(format!("组件    {} / {count}", pos + 1).into());
            (
                format!("{action}  {}", names[index]),
                (8 + if check { count } else { 0 } + pos) as f32 / (8 + count * 2) as f32,
            )
        }
    };
    ui.set_download(-1.);
    ui.set_fraction(ui.get_fraction().max(fraction));
    ui.set_headline(label.as_str().into());
    log(ui, &label);
}

fn result_rows(ui: &Wizard, data: &serde_json::Value) {
    let label = |id: &str| {
        wslctl_engine::SOFTWARE
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.name)
    };
    let mut rows = data["componentResults"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let mut name = label(v["id"].as_str()?)?.to_string();
            let apt = super::packages::describe(&v["apt"]);
            if let Some(description) = &apt {
                name.push_str(&format!("  ·  {description}"));
            }
            let state = match v["status"].as_str()? {
                "verified" if apt.is_some() => "已恢复",
                "verified" if v["offline"] == true => "离线已核验",
                "verified" => "已核验",
                "deferred" => "待补装",
                "blocked" => {
                    let causes = v["blockedBy"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|id| label(id.as_str()?))
                        .collect::<Vec<_>>();
                    if !causes.is_empty() {
                        name.push_str(&format!("  ·  需要 {}", causes.join("、")));
                    }
                    "等待依赖"
                }
                _ => return None,
            };
            Some(TaskRow {
                tone: tone(state),
                name: name.into(),
                state: state.into(),
            })
        })
        .collect::<Vec<_>>();
    if !rows.is_empty() {
        rows.sort_by_key(|row| row.tone == 0);
        ui.set_install_rows(slint::ModelRc::from(rows.as_slice()));
    }
}
fn finish(ui: &Wizard, out: Result<Outcome>, auto: bool) {
    if !ui.get_workspace_view().is_empty() {
        ui.invoke_preferences("close".into());
    }
    distribution::clear(ui);
    runtime::clear(ui);
    if matches!(&out, Ok(Outcome::Done(_))) {
        ui.invoke_nat_action("detect".into());
    }
    ui.set_online_failure(matches!(&out, Err(e) if e.reason.starts_with("windows.wsl-online-")));
    ui.invoke_poll();
    ui.invoke_end_steps(
        match &out {
            Ok(Outcome::Reboot(_)) => "restart",
            Ok(_) => "complete",
            Err(e) if e.code == 130 => "pause",
            Err(e)
                if e.reason.starts_with("base.apt.")
                    && e.reason != "base.apt.rollback"
                    && ui.get_stage_id() == "apt-rollback" =>
            {
                "restored"
            }
            Err(_) => "failed",
        }
        .into(),
    );
    ui.set_download(-1.);
    ui.set_software_question(false);
    ui.set_panel("".into());
    ui.set_allow_switch(false);
    ui.set_page(2);
    if !matches!(&out, Ok(Outcome::HandedOff)) {
        report::export(ui, false);
    }
    let (title, detail, status) = match out {
        Ok(Outcome::HandedOff) => {
            let _ = ui.hide();
            return;
        }
        Ok(Outcome::Done(data)) => {
            ui.set_ssh_deferred(
                data["deferredComponents"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == "ssh")),
            );
            result_rows(ui, &data);
            let missing = data["deferredComponents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let id = v.as_str()?;
                    wslctl_engine::SOFTWARE
                        .iter()
                        .find(|o| o.id == id)
                        .map(|o| o.name)
                })
                .collect::<Vec<_>>()
                .join("、");
            let pending = data["gitPending"] == true || !missing.is_empty();
            if pending {
                ui.set_pending_list(if missing.is_empty() {
                    "Git".into()
                } else {
                    missing.into()
                });
            }
            ui.set_completed(!pending);
            ui.set_problem(pending);
            if let Some(source) = data["ohmyzsh"].as_str() {
                log(ui, &format!("Oh My Zsh  {source}"))
            }
            ui.set_fraction(1.);
            let name = data["distro"].as_str().unwrap_or_default();
            let version = match (data["versionId"].as_str(), data["debian"].as_str()) {
                (Some(v), Some(name)) => {
                    format!("Debian {v}（{name}） · WSL 2 · {}\n", ui.get_elapsed())
                }
                _ => String::new(),
            };
            let count = |state: &str| {
                data["componentResults"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["status"] == state)
                    .count()
            };
            let summary = format!(
                "已核验 {} 项  ·  待补装 {} 项  ·  等待依赖 {} 项",
                count("verified"),
                count("deferred"),
                count("blocked")
            );
            let result = if pending {
                summary.as_str()
            } else if data["profile"] == "base" {
                "所选组件均已通过检查。"
            } else {
                "已核对 WSL 2、发行版与实例身份。"
            };
            (
                if pending {
                    "部分完成 · 存在待补装软件"
                } else {
                    "安装完成"
                },
                format!("{version}{result}\n在终端运行以下命令进入 Debian。"),
                format!("wsl -d {name} --cd ~"),
            )
        }
        Ok(Outcome::Reboot(registered)) => return restart::install(ui, registered, auto, true),
        Err(e) if e.code == 130 && ui.get_pausing() && !ui.get_saved_token().is_empty() => {
            ui.set_problem(false);
            (
                "安装已暂停",
                format!(
                    "已保存步骤 · {}。可在此继续，也可关闭窗口，稍后用原账号打开同一程序。",
                    ui.get_saved_step()
                ),
                "未完成的文件将在继续时重新下载".into(),
            )
        }
        Err(e) => {
            if e.reason == "elevation.identity" {
                ui.set_blocked(true);
            }
            ui.set_problem(true);
            ui.set_review_required(
                matches!(
                    e.reason,
                    "windows.install-residual"
                        | "account.bound"
                        | "account.probe"
                        | "account.taken"
                        | "account.uid"
                        | "account.group"
                        | "account.home"
                        | "account.reserved"
                        | "windows.release-confirm"
                ) || e.reason.starts_with("base.apt."),
            );
            (
                if ui.get_pausing() && e.code == 130 {
                    "安装已停止"
                } else if e.code == 130 {
                    "授权已取消"
                } else if ui.get_online_failure() {
                    "尚未安装 Debian"
                } else if ui.get_saved_token().is_empty()
                    && matches!(
                        e.reason,
                        "state.pending"
                            | "state.locked"
                            | "state.version"
                            | "state.owner"
                            | "elevation.request"
                            | "elevation.identity"
                            | "software.selection"
                    )
                {
                    "安装未能开始"
                } else {
                    "安装未完成"
                },
                if ui.get_blocked() {
                    e.message.to_owned()
                } else {
                    let step =
                        if e.reason.starts_with("base.apt.") && !ui.get_apt_failure().is_empty() {
                            ui.get_apt_failure()
                        } else {
                            ui.get_headline()
                        };
                    let note = if ui.get_configuring() && e.reason.starts_with("base.apt.") {
                        " 可在软件管理重新选择源。"
                    } else {
                        ""
                    };
                    format!("{}    ·    {}\n{}{note}", step, ui.get_elapsed(), e.message)
                },
                format!("{} · {} · {}", e.stage, e.reason, env!("CARGO_PKG_VERSION")),
            )
        }
    };
    ui.set_headline(title.into());
    ui.set_detail(detail.into());
    ui.set_status(status.into());
    log(ui, title);
}
fn launch(ui: &Wizard, job: Job, owner: Option<String>) {
    wizard::reset_pause();
    distribution::clear(ui);
    runtime::clear(ui);
    ui.set_apt_failure("".into());
    ui.set_ssh_deferred(false);
    ui.set_online_failure(false);
    repair::clear(ui);
    ui.set_plan_path(job.target.location.as_str().into());
    ui.set_source_choice(repair::choice(job.software.apt_source));
    ui.set_install_rows(slint::ModelRc::default());
    ui.set_install_draft(false);
    ui.set_review_required(false);
    ui.set_can_pause(ui.get_administrator() && !job.configure);
    ui.set_pending_list("".into());
    ui.set_allow_switch(false);
    ui.set_pausing(false);
    ui.set_completed(false);
    ui.invoke_reset_clock();
    ui.set_fraction(0.);
    ui.set_reboot(false);
    ui.set_page(1);
    if job.user.is_some()
        && !job.configure
        && let Ok(c) = Catalog::embedded()
    {
        let items = job.software.effective().items(&c, job.software.pending);
        let ids = c
            .base
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| items.iter().any(|v| v.id == i.id))
            .map(|(n, _)| n as i32)
            .collect::<Vec<_>>();
        ui.set_stages(slint::ModelRc::from(ids.as_slice()));
    } else {
        ui.set_stages(slint::ModelRc::default());
    }
    ui.set_history("".into());
    ui.set_archive_path("".into());
    ui.set_report_status("".into());
    ui.set_install_archive("".into());
    ui.set_report_info("点击右侧生成最新快照".into());
    ui.set_quiet(false);
    ui.set_problem(false);
    ui.set_headline(
        if job.resume.is_some() {
            "正在读取续装任务"
        } else {
            "正在部署 Debian"
        }
        .into(),
    );
    ui.set_detail("核对目标实例与管理员权限…".into());
    ui.set_status(job.target.distro.clone().into());
    log(
        ui,
        if job.resume.is_some() {
            "恢复安装 · 检查保存的任务"
        } else {
            "检查安装条件"
        },
    );
    let weak = ui.as_weak();
    let auto = job.auto;
    thread::spawn(move || {
        let target = job.target.clone();
        let install = !job.configure && !job.update;
        let picker = weak.clone();
        let recovery = weak.clone();
        let chooser = weak.clone();
        let out = wizard::with_distribution_picker(
            move |names, previous, runtime| distribution::choose(&picker, names, previous, runtime),
            || {
                wslctl_windows::runtime::with_options(
                    wslctl_windows::runtime::Source::Native,
                    Some(Box::new(move |error| runtime::choose(&recovery, error))),
                    || {
                        wslctl_windows::with_software_picker(
                            Box::new(move |issue, reason, can_skip| {
                                preferences::choose(&chooser, issue, reason, can_skip)
                            }),
                            || wizard::run(job, owner),
                        )
                    },
                )
            },
        );
        let completed_task = match &out {
            Ok(Outcome::Done(v))
                if install
                    || v["verified"] == false
                    || v["gitea"].is_object()
                    || v["passed"].as_array().is_some_and(|items| {
                        items.iter().any(|id| id == "ssh" || id == "gitea")
                    }) =>
            {
                wizard::settings(&target.distro)
                    .ok()
                    .filter(|(t, old)| t.target == target && old.is_none())
                    .map(|(t, _)| t)
            }
            _ => None,
        };
        let cause = wslctl_windows::network::last_failure();
        let saved = if install && matches!(&out, Err(_) | Ok(Outcome::Reboot(_))) {
            wizard::pending(None)
        } else {
            Ok(None)
        };
        let changes = saved
            .as_ref()
            .ok()
            .and_then(|v| v.as_ref())
            .and_then(|j| j.resume.as_deref())
            .and_then(|t| wizard::pending_changes(t).ok())
            .unwrap_or_default();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            // Pause can still be requested while the worker reloads the
            // saved task. Clear the stop flag when leaving the progress UI
            // so a later read-only network check cannot inherit that pause.
            ui.set_can_pause(false);
            wizard::reset_pause();
            if let Err(e) = &out
                && e.reason == "windows.cancelled"
                && !ui.get_administrator()
                && !ui.get_pausing()
            {
                ui.invoke_poll();
                ui.set_page(0);
                if ui.get_needs_git() && ui.get_setup() == 3 && !ui.get_minimal() {
                    ui.set_setup(2);
                }
                ui.set_history("".into());
                message(&ui, e.message, true);
                return;
            }
            ui.set_gitea_installed(false);
            if let Some(t) = completed_task.as_ref()
                && t.software.effective().has("gitea")
            {
                software::load(&ui, &t.software);
                ui.set_gitea_installed(true);
                ui.set_gitea_unreachable(
                    matches!(&out, Ok(Outcome::Done(v)) if v["giteaReachable"] == false),
                );
            }
            ui.set_selected_registration(
                completed_task
                    .and_then(|t| t.registration)
                    .unwrap_or_default()
                    .into(),
            );
            ui.set_recovery_blocked(!matches!(saved, Ok(None)));
            ui.set_saved_token("".into());
            ui.set_resuming(false);
            match saved {
                Ok(Some(job)) if job.target == target => {
                    if let Some(token) = job.resume {
                        pause::remember(&ui, &token);
                        if let Err(e) = &out {
                            ui.set_can_rename(
                                changes.1
                                    && matches!(
                                        e.reason,
                                        "account.taken"
                                            | "account.group"
                                            | "account.home"
                                            | "account.reserved"
                                    ),
                            );
                            ui.set_can_switch_source(
                                changes.0
                                    && matches!(
                                        e.reason,
                                        "base.apt.network"
                                            | "base.apt.mirror"
                                            | "base.apt.timeout"
                                            | "base.apt.missing"
                                            | "base.apt.suite"
                                            | "base.git"
                                    ),
                            );
                        }
                    }
                }
                Err(e) => log(&ui, e.message),
                _ => (),
            }
            let installed = install && matches!(&out, Ok(Outcome::Done(_)));
            finish(&ui, out, auto);
            if installed {
                keys::finish(
                    &ui,
                    &target.distro,
                    &ui.get_selected_registration(),
                    &target.location,
                    false,
                );
            }
            if let Some(c) = cause
                && ui.get_problem()
            {
                ui.set_status(
                    format!(
                        "{} · {} · {}/{}",
                        ui.get_status(),
                        c["causeCode"].as_str().unwrap_or_default(),
                        c["attempt"],
                        c["maxAttempts"]
                    )
                    .into(),
                );
            }
        });
    });
}

fn initial(flag: Option<&str>, arg: Option<String>) -> Result<(Option<Job>, Option<String>)> {
    match (flag, arg) {
        (None, None) => Ok((wizard::pending(None)?, None)),
        (Some("--wizard-login"), Some(s)) => Ok((wizard::pending(Some(&s))?, None)),
        (Some("--wizard-admin"), Some(s)) => {
            let (owner, job) = wizard::decode_request(&s)?;
            Ok((Some(job), Some(owner)))
        }
        _ => Err(super::bad("启动参数无效")),
    }
}
fn start_route(ui: &Wizard, flag: Option<&str>, arg: Option<String>) -> bool {
    if matches!(flag, None | Some("--wizard-manager")) && wizard::purge_waiting() {
        restart::show(ui, restart::PURGE, false);
    }

    if matches!(flag, Some("--wizard-platform" | "--wizard-update")) {
        // Only a bound platform token may request UAC on the next boot.
        if flag == Some("--wizard-update") && !ui.get_administrator() {
            return false;
        }
        let Some(saved) = arg
            .as_deref()
            .filter(|_| matches!(wizard::pending(None), Ok(None)))
            .and_then(|token| wizard::restore_platform(Some(token)))
        else {
            return false;
        };
        library::restore(ui, saved, arg);
    } else if flag == Some("--wizard-manager") {
        use wizard::ManagerPage;
        let request = wizard::manager_page(arg.as_deref().unwrap_or_default());
        match request {
            Ok(_) if !matches!(wizard::pending(None), Ok(None)) => recovery::show(ui),
            Ok(page) => {
                ui.set_page(3);
                ui.invoke_manage(
                    match page {
                        ManagerPage::Home => "refresh",
                        ManagerPage::Software => "apps",
                        ManagerPage::Backups => "backups",
                        ManagerPage::Archives => "archives",
                        ManagerPage::Install => "install",
                        ManagerPage::Doctor => "doctor",
                        ManagerPage::Reports => "reports",
                        ManagerPage::Removals => "removals",
                        ManagerPage::Review => "refresh-review",
                        ManagerPage::Recovery => "recovery",
                    }
                    .into(),
                )
            }
            Err(e) => {
                ui.set_blocked(true);
                ui.set_page(2);
                ui.set_problem(true);
                ui.set_headline("未切换到管理员模式".into());
                ui.set_detail(e.message.into());
                ui.set_status(e.reason.into());
            }
        }
    } else {
        match initial(flag, arg) {
            Err(_) if flag.is_none() || flag == Some("--wizard-login") => recovery::show(ui),
            Err(e) => finish(ui, Err(e), false),
            Ok((None, _)) => {
                if let Some(saved) = wizard::restore_platform(None) {
                    library::restore(ui, saved, None);
                } else {
                    ui.invoke_manage("refresh".into());
                }
            }
            Ok((Some(job), owner)) => {
                ui.set_source_choice(repair::choice(job.software.apt_source));
                ui.set_resuming(job.resume.is_some());
                ui.set_distro(job.target.distro.clone().into());
                ui.set_user(job.user.clone().unwrap_or_default().into());
                ui.set_location(job.target.location.clone().into());
                ui.set_minimal(job.user.is_none());
                ui.set_auto(job.auto);

                if flag.is_some() {
                    launch(ui, job, owner)
                } else if let Some(token) = job.resume.as_deref() {
                    pause::remember(ui, token);
                    match wizard::waiting_install(token) {
                        Ok(Some(registered)) => restart::install(ui, registered, false, false),
                        Ok(None) => (),
                        Err(_) if flag.is_none() || flag == Some("--wizard-login") => {
                            recovery::show(ui)
                        }
                        Err(e) => finish(ui, Err(e), false),
                    }
                }
            }
        }
    }
    true
}

pub fn open(flag: Option<&str>, arg: Option<String>) -> ExitCode {
    wizard::prepare_window();
    let Ok(ui) = Wizard::new() else {
        return ExitCode::FAILURE;
    };
    setup_language(&ui);
    ui.set_administrator(wizard::is_administrator());
    paths::connect(&ui);
    preferences::connect(&ui);
    let selected = software::connect(&ui);
    keys::connect(&ui);
    gitea::connect(&ui);
    let weak = ui.as_weak();
    ui.on_browse_location(move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(owner) = runtime::window_handle(&ui) else {
            return;
        };
        if ui.get_resuming() || ui.get_scanning() {
            return;
        }
        match wizard::select_directory(owner) {
            Ok(Some(path)) if wslctl_windows::validate_location(&path) => {
                ui.set_location(path.into());
                ui.set_custom_location(true);
                message(&ui, "", false);
            }
            Ok(None) => (),
            _ => message(&ui, "请选择本地磁盘上的有效子目录。", true),
        }
    });
    let weak = ui.as_weak();
    ui.on_validate_name(move || {
        let Some(ui) = weak.upgrade() else { return };
        let name = ui.get_distro();
        let result = wizard::check_instance_name(&name);
        if !ui.get_custom_location() {
            let location =
                if !ui.get_install_root().is_empty() && !ui.get_resuming() && !ui.get_configuring()
                {
                    wslctl_windows::library::target(&ui.get_install_root(), &name)
                        .map(|t| t.location)
                        .unwrap_or_default()
                } else {
                    wslctl_engine::validate_new_instance(&name)
                        .ok()
                        .and_then(|_| wslctl_windows::location(&name).ok())
                        .unwrap_or_default()
                };
            ui.set_location(location.into());
        }
        let message = match result {
            Ok(()) => "",
            Err(e) if e.reason == "windows.conflict" => {
                "该实例名已有注册、安装记录或待办，请更换名称。"
            }
            Err(e) => e.message,
        };
        ui.set_distro_error(message.into());
    });
    let weak = ui.as_weak();
    ui.on_refresh_name(move || {
        let Some(ui) = weak.upgrade() else { return };
        match super::names::generate(false) {
            Ok(name) => {
                ui.set_distro(name.into());
                ui.invoke_target_edited();
                ui.invoke_validate_name();
            }
            Err(e) => {
                ui.set_distro("".into());
                ui.set_distro_error(e.message.into());
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_update_tool(move |update_fnm| {
        let Some(ui) = weak.upgrade() else { return };
        let allowed = if update_fnm {
            ui.get_can_update_fnm()
        } else {
            ui.get_can_update()
        };
        if !allowed || !ui.get_configuring() || ui.get_page() != 0 {
            return;
        }
        if let Ok(target) = read_target(&ui) {
            launch(
                &ui,
                Job {
                    preferred: None,
                    target,
                    user: Some(ui.get_user().to_string()),
                    software: Software::default(),
                    registration: Some(ui.get_selected_registration().to_string()),
                    configure: true,
                    update: true,
                    update_fnm,
                    resume: None,
                    auto: false,
                },
                None,
            )
        }
    });

    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_full_edition(wslctl_windows::offline::available());
    let weak = ui.as_weak();
    ui.on_export_notices(move || {
        let Some(ui) = weak.upgrade() else { return };
        let Some(owner) = runtime::window_handle(&ui) else {
            return;
        };
        match wizard::select_directory(owner) {
            Ok(Some(dir)) => ui.set_notices_result(
                if wslctl_windows::offline::export(std::path::Path::new(&dir)).is_ok() {
                    1
                } else {
                    -1
                },
            ),
            Err(_) => ui.set_notices_result(-1),
            _ => (),
        }
    });
    let (tx, rx) = mpsc::channel();
    progress::connect(tx);
    // Workers are serialized. Drain the final events before switching pages,
    // and discard anything pending before starting the next worker.
    let state = std::rc::Rc::new(std::cell::RefCell::new((
        std::time::Instant::now(),
        super::task::Task::default(),
    )));
    let steps = std::rc::Rc::new(std::cell::RefCell::new(super::task::InstallSteps::default()));
    let clock = std::rc::Rc::new(std::cell::RefCell::new(super::task::InstallClock::default()));
    let render = |ui: &Wizard, steps: &super::task::InstallSteps| {
        let rows = steps
            .rows
            .iter()
            .map(|(name, state)| TaskRow {
                tone: tone(state),
                name: (*name).into(),
                state: (*state).into(),
            })
            .collect::<Vec<_>>();
        ui.set_install_rows(slint::ModelRc::from(rows.as_slice()));
    };
    let weak = ui.as_weak();
    ui.on_end_steps({
        let steps = steps.clone();
        move |status| {
            let Some(ui) = weak.upgrade() else { return };
            let mut steps = steps.borrow_mut();
            if status == "restored" {
                steps.restored();
            }
            steps.finish(match status.as_str() {
                "complete" => "已完成",
                "restart" => "等待重启",
                "pause" => "已暂停",
                _ => "失败",
            });
            if status == "restored"
                && let Some((label, outcome)) = steps.rows.first()
                && i18n::id(outcome) == "gui.failed"
            {
                ui.set_headline(format!("{label}（已恢复原源）").into());
            }
            render(&ui, &steps);
        }
    });
    let rx = std::rc::Rc::new(rx);
    let weak = ui.as_weak();
    ui.on_reset_clock({
        let state = state.clone();
        let steps = steps.clone();
        let clock = clock.clone();
        let rx = rx.clone();
        move || {
            for _ in rx.try_iter() {}
            *clock.borrow_mut() = Default::default();
            *steps.borrow_mut() = Default::default();
            *state.borrow_mut() = (std::time::Instant::now(), super::task::Task::default());
            if let Some(ui) = weak.upgrade() {
                ui.set_download(-1.);
                ui.set_elapsed("00:00:00".into());
                ui.set_units("".into());
                ui.set_current("".into());
                ui.set_tasks(slint::ModelRc::default());
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_poll(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_page() != 1 && !ui.get_busy() && !ui.get_scanning() && !ui.get_key_busy() {
            return;
        }
        let mut state = state.borrow_mut();
        let secs = state.0.elapsed().as_secs();
        ui.set_elapsed(format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60).into());
        let ms = state.0.elapsed().as_millis() as u64;
        let task = &mut state.1;
        let mut steps = steps.borrow_mut();
        let mut install_clock = clock.borrow_mut();
        let mut dirty = false;
        if ui.get_page() == 1 && steps.rows.is_empty() && ui.get_stages().row_count() > 0 {
            steps.observe(&Event::Plan(ui.get_stages().iter().collect()), ms);
            dirty = true;
        }
        let mut changed = false;
        for event in rx.try_iter() {
            if ui.get_key_busy() {
                if let Event::AptPackages { stage, names } = event {
                    ui.set_key_message(format!("{}  ·  {}", progress::apt_stage(stage), names.join(", ")).into());
                }
                continue;
            }
            if ui.get_page()==14 && matches!(event,Event::Download{..}|Event::Attempt(_)){
                let speed=steps.observe(&event,ms);
                update(&ui,event,speed);
            } else if ui.get_page() == 1 {
                install_clock.observe(&event, secs);
                let speed = steps.observe(&event, ms);
                dirty |= matches!(event, Event::Detail { .. } | Event::Component { .. } | Event::Stage(_) | Event::Plan(_) | Event::AptPackages { .. } | Event::AptFailure(_) | Event::AptPlan(_));
                if matches!(event, Event::AptPackages {..}) && let Some(count) = steps.package_count() {
                    ui.set_status(count.into());
                }
                update(&ui, event, speed)
            } else {
                if ui.get_page()==14 && matches!(event,Event::Stage(_)){steps.observe(&event,ms);ui.set_download(-1.);}
                task.apply(event);
                changed = true;
            }
        }
        if matches!(ui.get_page(),1|14) && let Some(e)=steps.stalled(ms) && !ui.get_software_question(){
            update(&ui,e,Some("0 KiB/s".into()));
        }
        if ui.get_page() == 1 {
            if dirty { render(&ui, &steps); }
            ui.set_allow_switch(wslctl_windows::offline::available() && steps.can_switch(ms) && !ui.get_software_question() && !ui.get_pausing());
            let (text, quiet) = install_clock.display(secs);
            ui.set_detail(if ui.get_pausing(){
                format!("正在暂停，已用时 {secs} 秒。等待当前系统操作安全结束，期间可打开报告目录。请勿强制结束进程。").into()
            }else{text.into()});
            ui.set_quiet(quiet);
        }
        if changed {
            ui.set_fraction(task.fraction);
            ui.set_current(task.current.as_str().into());
            ui.set_units(task.units.as_str().into());
            if !task.stage.is_empty() {
                if ui.get_scanning() {
                    ui.set_notice(task.stage.into())
                } else {
                    ui.set_report(task.stage.into())
                }
            }
            let rows = task
                .rows
                .iter()
                .map(|(name, status)| TaskRow {
                    tone:tone(status),
                    name: name.as_str().into(),
                    state: (*status).into(),
                })
                .collect::<Vec<_>>();
            ui.set_tasks(slint::ModelRc::from(rows.as_slice()));
        }
    });
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    // The native window may first exist after Slint's event loop starts.
    let mut current = None;
    let mut attempts = 0;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            if let Some(ui) = weak.upgrade() {
                let hwnd = runtime::window_handle(&ui);
                if hwnd != current {
                    current = hwnd;
                    attempts = 0;
                }
                if attempts < 30 {
                    attempts += 1;
                    if wizard::set_window_icons(hwnd) {
                        attempts = 30;
                    }
                }
                ui.invoke_poll()
            }
        },
    );
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            if !ui.get_workspace_view().is_empty() {
                ui.invoke_preferences("close".into());
                return CloseRequestResponse::KeepWindowShown;
            }
            if matches!(ui.get_panel().as_str(), "nat" | "instance") {
                ui.set_panel("".into());
                return CloseRequestResponse::KeepWindowShown;
            }
            if ui.get_panel() == "gitea" {
                ui.invoke_gitea_action("close".into());
                return CloseRequestResponse::KeepWindowShown;
            }
            if ui.get_panel() == "credentials" {
                return CloseRequestResponse::KeepWindowShown;
            }
            if matches!(ui.get_panel().as_str(), "keys" | "account-plan") {
                ui.invoke_ssh_action("close".into());
                return CloseRequestResponse::KeepWindowShown;
            }
            if ui.get_elevation_modal() {
                ui.set_elevation_modal(false);
                return CloseRequestResponse::KeepWindowShown;
            }
            if ui.get_discard_modal() {
                ui.set_discard_modal(false);
                return CloseRequestResponse::KeepWindowShown;
            }
            if ui.get_page() == 1 {
                pause::request(&ui);
                return CloseRequestResponse::KeepWindowShown;
            }
        }
        if let Some(ui) = weak.upgrade()
            && ui.get_restart_modal()
        {
            if !ui.get_restarting() {
                ui.set_restart_modal(false);
            }
            return CloseRequestResponse::KeepWindowShown;
        }
        if weak
            .upgrade()
            .is_some_and(|w| w.get_page() == 1 || w.get_busy() || w.get_scanning())
        {
            CloseRequestResponse::KeepWindowShown
        } else {
            CloseRequestResponse::HideWindow
        }
    });
    let weak = ui.as_weak();
    ui.on_leave(move || {
        if let Some(ui) = weak.upgrade() {
            let _ = ui.hide();
        }
    });
    let weak = ui.as_weak();
    ui.on_reset_notice(move || {
        if let Some(ui) = weak.upgrade() {
            message(&ui, "", false)
        }
    });
    let weak = ui.as_weak();
    ui.on_detect(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_restart_modal()
            || ui.get_discard_modal()
            || ui.get_restarting()
            || ui.get_busy()
            || ui.get_scanning()
            || !matches!(ui.get_page(), 0 | 6)
        {
            return;
        }
        let detailed = ui.get_page() == 6;
        let target = match read_target(&ui) {
            Ok(t) => t,
            Err(e) => return message(&ui, e.message, true),
        };
        ui.invoke_reset_clock();
        ui.set_fraction(0.);
        let guard = repair::begin(&ui);
        message(&ui, "检测系统、虚拟化、磁盘和 WSL 运行时…", false);
        let weak = ui.as_weak();
        thread::spawn(move || {
            let r = guard.run(|| inspect(target, detailed));
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if guard.cancelled() {
                    return;
                }
                ui.invoke_poll();
                repair::finish(&ui);
                match r {
                    Ok((s, err)) => message(&ui, &s, err),
                    Err(e) => message(&ui, e.message, true),
                }
            });
        });
    });
    let weak = ui.as_weak();
    ui.on_open_report(move || {
        if let Some(ui) = weak.upgrade()
            && !ui.get_restart_modal()
        {
            report::export(&ui, true);
        }
    });
    support::connect(&ui);
    repair::connect(&ui, selected.clone());
    pause::connect(&ui);
    restart::connect(&ui);
    library::connect(&ui);
    manager::connect(&ui, selected.clone());
    nat::connect(&ui);
    ui.set_nat_state("checking".into());
    ui.set_page(0);
    let weak = ui.as_weak();
    ui.on_start(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_restart_modal()
            || ui.get_discard_modal()
            || ui.get_restarting()
            || ui.get_busy()
            || ui.get_scanning()
            || (ui.get_recovery_blocked() && !ui.get_resuming())
            || ui.get_page() != 0
        {
            return;
        }
        let target = match read_target(&ui) {
            Ok(t) => t,
            Err(e) => return message(&ui, e.message, true),
        };
        let user = (!ui.get_minimal()).then(|| ui.get_user().to_string());
        let Ok(c) = Catalog::embedded() else {
            return message(&ui, "清单不可用", true);
        };
        if let Err(e) = wslctl_engine::plan(&c, Some(&target.distro), user.as_deref()) {
            return message(&ui, e, true);
        }
        let mut software = Software::default();
        let resume = ui.get_resuming().then(|| ui.get_saved_token().to_string());
        if resume.as_deref() == Some("") {
            return message(&ui, "续装记录已更改，请重新打开程序核对。", true);
        }
        if resume.is_none() {
            if let Some(name) = user.as_deref() {
                if !(ui.get_configuring() && ui.get_user_fixed())
                    && let Err(msg) = wslctl_engine::validate_new_user(name)
                {
                    ui.set_user_error(msg.into());
                    return message(&ui, msg, true);
                }
                software.apt_source =
                    match repair::source(ui.get_source_choice(), ui.get_configuring()) {
                        Ok(v) => v,
                        Err(e) => return message(&ui, e.message, true),
                    };
            }
            let step = ui.get_setup();
            message(&ui, "", false);
            if step == 0 && user.is_some() {
                ui.set_setup(1);
                return;
            }
            if step == 1 && ui.get_has_options() {
                ui.set_setup(2);
                return;
            }
            if step == 0 && ui.get_minimal() {
                software::reset(&ui, &selected, Default::default());
            }
            let git = if user.is_some() && selected.borrow().needs_git() {
                let id = GitIdentity {
                    name: ui.get_git_name().to_string(),
                    email: ui.get_git_email().to_string(),
                };
                if !id.valid() {
                    ui.set_setup(2);
                    return message(&ui, "请填写有效的 Git 用户名和邮箱。", true);
                }
                Some(id)
            } else {
                None
            };
            if user.is_some() && !software::apply(&ui, &selected.borrow(), &mut software) {
                return;
            }
            if step != 3 {
                ui.set_plan_path(target.location.as_str().into());
                ui.set_setup(3);
                return;
            }
            if !ui.get_configuring() && keys::offer(&ui, &target, None) {
                return;
            }
            if !ui.get_configuring() && ui.get_key_ssh() {
                // Configure the selected port before sshd starts.
                software.selection.toggle("ssh", false);
            }
            if let Some(id) = git {
                software.protected = match wslctl_windows::protect(&id) {
                    Ok(v) => v,
                    Err(e) => {
                        ui.set_setup(2);
                        return message(&ui, e.message, true);
                    }
                };
                ui.set_git_name("".into());
                ui.set_git_email("".into());
            }
        }
        if let Some(token) = resume.as_deref() {
            match wizard::pending(None) {
                Ok(Some(mut job))
                    if job.target == target
                        && job.user == user
                        && job.resume.as_deref() == Some(token) =>
                {
                    job.auto = ui.get_auto();
                    return launch(&ui, job, None);
                }
                _ => return message(&ui, "进度已更改，请到修复与续装重新检测。", true),
            }
        }
        let job = Job {
            preferred: (!ui.get_configuring()
                && resume.is_none()
                && !ui.get_preferred().is_empty())
            .then(|| ui.get_preferred().to_string()),
            target,
            software,
            registration: ui
                .get_configuring()
                .then(|| ui.get_selected_registration().to_string()),
            configure: ui.get_configuring(),
            update: false,
            update_fnm: false,
            user,
            resume,
            auto: ui.get_auto(),
        };
        launch(&ui, job, None);
    });
    if ui.show().is_err() {
        return ExitCode::FAILURE;
    }
    if !start_route(&ui, flag, arg) {
        let _ = ui.hide();
        return ExitCode::FAILURE;
    }
    // A refresh already schedules the passive check after reading the list.
    if ui.get_page() != 3 || !ui.get_busy() {
        ui.invoke_nat_action("detect".into());
    }
    if slint::run_event_loop().is_err() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
