//! The setup request is sealed before elevation. Only an explicitly confirmed
//! new installation can bind it to a newly verified registration.
use super::*;

pub(in crate::gui) fn offer(ui: &Wizard, target: &Target, native: Option<&str>) -> bool {
    if ui.get_key_approved() {
        ui.set_key_approved(false);
        return false;
    }
    clear(ui);
    ui.set_key_name(target.distro.as_str().into());
    ui.set_key_distribution(native.unwrap_or("Debian").into());
    ui.set_key_id("".into());
    ui.set_key_native(native.is_some());
    ui.set_key_minimal(native.is_none() && ui.get_minimal());
    ui.set_key_user(if native.is_some() {
        "dev".into()
    } else {
        ui.get_user()
    });
    ui.set_key_extra("".into());
    ui.set_key_port("22".into());
    ui.set_key_ssh(true);
    ui.set_key_mode("plan".into());
    ui.set_key_file(target.location.as_str().into());
    ui.set_panel("account-plan".into());
    true
}

pub(super) fn submit(ui: &Wizard) -> Result<()> {
    let native = ui.get_key_native();
    let mut plan = Setup {
        instance: ui.get_key_name().to_string(),
        location: ui.get_key_file().to_string(),
        distribution: ui.get_key_distribution().to_string(),
        native,
        minimal: ui.get_key_minimal(),
        ..Setup::default()
    };
    if !plan.minimal {
        plan.primary = ui.get_key_user().trim().to_owned();
        if !native && ui.get_user() != plan.primary.as_str() {
            return Err(invalid());
        }
        wslctl_engine::validate_new_user(&plan.primary).map_err(crate::bad)?;
        for user in ui
            .get_key_extra()
            .split([',', '，'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            wslctl_engine::validate_new_user(user).map_err(crate::bad)?;
            if user == plan.primary || plan.extra.iter().any(|x| x == user) {
                return Err(invalid());
            }
            plan.extra.push(user.to_owned());
        }
        plan.root_password = ui.get_key_flag();
        if ui.get_key_ssh() {
            let p = port(ui)?;
            if !native
                && ui.get_gitea_selected()
                && [ui.get_gitea_web(), ui.get_gitea_ssh()]
                    .iter()
                    .any(|x| x.parse() == Ok(p))
            {
                return Err(crate::bad("SSH 端口无效或已被占用，请选择其他可用端口。"));
            }
            plan.port = Some(p);
        }
    }
    // Reservation checks inspect the other registered instances. Keep the UI
    // responsive while WSL answers and retain the draft if the port is busy.
    let weak = ui.as_weak();
    ui.set_key_busy(true);
    ui.set_key_failed(false);
    ui.set_key_message("正在核对账号设置和端口…".into());
    thread::spawn(move || {
        let checked = plan.port.map(accounts::check_port).transpose();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_key_busy(false);
            if ui.get_panel() != "account-plan" || ui.get_distro() != plan.instance.as_str() {
                return;
            }
            if let Err(e) = checked.and_then(|_| credentials::save(&plan)) {
                error(&ui, e);
                return;
            }
            ui.set_key_ssh(plan.port.is_some());
            ui.set_key_approved(true);
            ui.set_panel("".into());
            if native {
                ui.invoke_library("apply".into());
            } else {
                ui.invoke_start();
            }
            ui.set_key_approved(false);
        });
    });
    Ok(())
}

fn install(s: &mut Setup) -> Result<()> {
    if s.minimal {
        s.ready = true;
        return credentials::save(s);
    }
    let name = s.instance.clone();
    let id = s.registration.clone();
    let snap = accounts::list(&name, Some(&id))?;
    credentials::provision(
        s,
        snap,
        |snapshot, op| accounts::apply(&name, Some(&id), snapshot, op),
        credentials::save,
    )
}

fn show(ui: &Wizard, s: &Setup) {
    clear(ui);
    ui.set_key_name(s.instance.as_str().into());
    ui.set_key_id(s.registration.as_str().into());
    ui.set_key_distribution(s.distribution.as_str().into());
    ui.set_key_ssh(s.port.is_some());
    ui.set_key_minimal(s.minimal);
    ui.set_key_ready(s.ready);
    ui.set_key_reachable(s.ssh_ready);
    ui.set_key_port(s.port.map(|n| n.to_string()).unwrap_or_default().into());
    let rows = s
        .rows
        .iter()
        .map(|r| AccountRow {
            name: r.user.as_str().into(),
            uid: r.uid.to_string().into(),
            shell: r.shell.as_str().into(),
            password: r.status.as_str().into(),
            generated: r.shown_password().into(),
            private_path: r.private.as_str().into(),
            public_path: r.public.as_str().into(),
            login: r.login.as_str().into(),
            ..AccountRow::default()
        })
        .collect::<Vec<_>>();
    ui.set_accounts(slint::ModelRc::from(rows.as_slice()));
    if let Some(user) = s.interrupted_user() {
        ui.set_key_failed(true);
        ui.set_key_message(
            format!("{user}  ·  {}", credentials::CREATE_INTERRUPTED.message).into(),
        );
    }
    ui.set_key_mode("summary".into());
    ui.set_panel("credentials".into());
}

fn run(ui: &Wizard, mut plan: Setup) {
    ui.set_key_busy(true);
    show(ui, &plan);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = install(&mut plan);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_key_busy(false);
            show(&ui, &plan);
            if let Err(e) = result
                && plan.interrupted_user().is_none()
            {
                error(&ui, e);
            }
        });
    });
}

pub(in crate::gui) fn finish(ui: &Wizard, name: &str, id: &str, location: &str, native: bool) {
    if id.is_empty() {
        return;
    }
    let Ok(Some(mut plan)) = credentials::load() else {
        return;
    };
    if plan.native != native
        || plan.location != location
        || plan.instance != name
        || !plan.registration.is_empty()
    {
        return;
    }
    if !native && !plan.minimal && plan.primary != ui.get_user().as_str() {
        message(
            ui,
            "账号设置记录不可用或已有待确认凭据，请检查账号和实例。",
            true,
        );
        return;
    }
    // Do not silently reinstall an OpenSSH package the user just deferred.
    // Account creation and the one-time credentials remain available.
    if !native && ui.get_ssh_deferred() {
        plan.port = None;
    }
    plan.registration = id.into();
    if let Err(e) = credentials::save(&plan) {
        message(ui, e.message, true);
        return;
    }
    run(ui, plan);
}

pub(in crate::gui) fn recover(ui: &Wizard, all: &[Instance]) {
    if ui.get_page() != 3 || !ui.get_panel().is_empty() {
        return;
    }
    if let Ok(Some(mut plan)) = credentials::load()
        && !plan.registration.is_empty()
    {
        let valid = all
            .iter()
            .any(|i| i.name == plan.instance && i.id == plan.registration && i.backup());
        if !valid {
            // The old owner is gone. Do not expose its credentials or let a new
            // instance with the same display name reuse the pending operation.
            plan.rows.clear();
            plan.ready = true;
            plan.ssh_ready = false;
        }
        show(ui, &plan);
        if !valid {
            ui.set_key_failed(true);
            ui.set_key_message("原实例身份无法核实，已隐藏凭据。确认后清除此待办。".into());
        }
    }
}

pub(super) fn copy(ui: &Wizard, text: &str) -> Result<()> {
    credentials::copy(runtime::window_handle(ui).ok_or_else(invalid)?, text)?;
    ui.set_key_message("已复制，剪贴板内容将在一分钟后清除。".into());
    Ok(())
}

pub(super) fn command(ui: &Wizard, op: &str) -> Result<()> {
    let name = ui.get_key_name();
    let id = ui.get_key_id();
    if op == "ack" {
        credentials::acknowledge(&name, &id)?;
        clear(ui);
        ui.set_accounts(slint::ModelRc::default());
        ui.set_key_id("".into());
        ui.set_panel("".into());
        return Ok(());
    }
    let s = credentials::load()?
        .filter(|s| s.instance == name.as_str() && s.registration == id.as_str())
        .ok_or_else(invalid)?;
    match op {
        "copy-all" | "export" if ui.get_accounts().row_count() == 0 => return Err(invalid()),
        "copy-all" => copy(ui, &s.text())?,
        "export" => {
            if credentials::export(runtime::window_handle(ui).ok_or_else(invalid)?, &s)? {
                ui.set_key_message("已导出包含明文密码的 CSV，请妥善保管。".into());
            }
        }
        "retry" if !s.ready => run(ui, s),
        _ => (),
    }
    Ok(())
}
