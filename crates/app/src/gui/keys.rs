//! Account previews are scoped to one registration. Slint holds only presentation
//! fields. Every write carries the last backend snapshot, never a UI-provided UID.
use super::*;
use std::sync::{Arc, Mutex};
use wslctl_windows::{
    accounts::{self, Action, Snapshot, User},
    credentials::{self, Setup},
    management::Instance,
};
use zeroize::Zeroizing;
mod provision;
pub(super) use provision::{finish, offer, recover};

type Preview = Arc<Mutex<Option<Snapshot>>>;

fn invalid() -> wslctl_windows::Failure {
    crate::bad("请检查用户名、登录 Shell、密码及密钥设置。")
}
fn error(ui: &Wizard, e: wslctl_windows::Failure) {
    ui.set_key_failed(true);
    ui.set_key_message(format!("{}  [{}]", e.message, e.reason).into());
}
fn clear(ui: &Wizard) {
    ui.set_key_pass("".into());
    ui.set_key_repeat("".into());
    ui.set_key_file("".into());
    ui.set_key_flag(false);
    ui.set_key_failed(false);
    ui.set_key_message("".into());
}
fn display(ui: &Wizard, s: &Snapshot) {
    let rows = s
        .users
        .iter()
        .map(|u| AccountRow {
            name: u.name.as_str().into(),
            uid: u.uid.to_string().into(),
            shell: u.shell.as_str().into(),
            password: u.password.as_str().into(),
            is_default: u.default,
            authorized: u.authorized,
            pending_key: u.pending_key,
            pending_action: u.pending_action.unwrap_or_default().into(),
            key_issue: u.key_issue.unwrap_or_default().into(),
            login: login(u).into(),
            private_path: u.private_key.as_str().into(),
            public_path: u.public_key.as_str().into(),
            fingerprint: u.fingerprint.as_str().into(),
            ..AccountRow::default()
        })
        .collect::<Vec<_>>();
    let shells = s
        .shells
        .iter()
        .map(|v| slint::SharedString::from(v.as_str()))
        .collect::<Vec<_>>();
    ui.set_accounts(slint::ModelRc::from(rows.as_slice()));
    ui.set_shells(slint::ModelRc::from(shells.as_slice()));
    ui.set_key_port(s.port.map(|v| v.to_string()).unwrap_or_default().into());
    ui.set_key_reachable(s.reachable);
    ui.set_key_mode("list".into());
    if s.initialization_required {
        ui.set_key_message(init_msg(ui).into());
    }
}
fn init_msg(ui: &Wizard) -> String {
    format!(
        "{}   wsl.exe -d {}",
        "请先在终端完成发行版初始化，然后重新检查。",
        ui.get_key_name()
    )
}
fn login(u: &User) -> String {
    if u.alias.is_empty() {
        String::new()
    } else {
        format!("ssh {}", u.alias)
    }
}

fn selected(ui: &Wizard, s: &Snapshot) -> Result<usize> {
    let index = ui.get_key_selected() as usize;
    s.users.get(index).map(|_| index).ok_or_else(invalid)
}
fn edit(ui: &Wizard, s: &Snapshot, index: usize) {
    let u = &s.users[index];
    ui.set_key_can_mirror(u.mirrors.is_some());
    if let Some(m) = &u.mirrors {
        ui.set_key_node(
            wslctl_engine::MIRRORS
                .iter()
                .position(|s| *s == m.node)
                .map_or(-1, |x| x as i32),
        );
        ui.set_key_pnpm(
            wslctl_engine::PNPM_MIRRORS
                .iter()
                .position(|s| *s == m.pnpm)
                .map_or(-1, |x| x as i32),
        );
    }
    ui.set_key_user(u.name.as_str().into());
    ui.set_key_selected(index as i32);
    ui.set_key_mode("edit".into());
    ui.set_key_shell(
        s.shells
            .iter()
            .position(|x| x == &u.shell)
            .map_or(-1, |i| i as i32),
    );
}

fn random(ui: &Wizard) -> Result<()> {
    let p = Zeroizing::new(accounts::random_password()?);
    ui.set_key_pass(p.as_str().into());
    ui.set_key_repeat(p.as_str().into());
    Ok(())
}
fn port(ui: &Wizard) -> Result<u16> {
    ui.get_key_port()
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|v| *v != 0)
        .ok_or_else(|| crate::bad("SSH 端口无效或已被占用，请选择其他可用端口。"))
}

fn apply(ui: &Wizard, state: &Preview, inspect: bool) -> Result<()> {
    let before = state.lock().map_err(|_| invalid())?.clone();
    let mode = if inspect {
        "inspect".to_owned()
    } else {
        ui.get_key_mode().to_string()
    };
    let instance = ui.get_key_name().to_string();
    let id = ui.get_key_id().to_string();
    let input = ui.get_key_user().to_string();
    let file = ui.get_key_file().to_string();
    let checked = ui.get_key_flag();
    let password = Zeroizing::new(
        if mode == "password" || checked && matches!(mode.as_str(), "rotate" | "authorize") {
            if ui.get_key_pass().is_empty() || ui.get_key_pass() != ui.get_key_repeat() {
                return Err(crate::bad("请填写并确认相同的非空密码或口令。"));
            }
            ui.get_key_pass().to_string()
        } else {
            String::new()
        },
    );
    let service = if mode == "service" {
        Some(port(ui)?)
    } else {
        None
    };
    let shell = ui.get_key_shell() as usize;
    let node = ui.get_key_node() as usize;
    let pnpm = ui.get_key_pnpm() as usize;
    let index = ui.get_key_selected() as usize;
    let weak = ui.as_weak();
    let store = state.clone();
    clear(ui);
    ui.set_key_busy(true);
    ui.set_key_message("正在复核实例与账号…".into());
    thread::spawn(move || {
        let result = (|| {
            if mode == "inspect" {
                return accounts::list(&instance, Some(&id));
            }
            let last = before.as_ref().ok_or_else(invalid)?;
            let get_shell = || {
                last.shells
                    .get(shell)
                    .map(String::as_str)
                    .ok_or_else(invalid)
            };
            let op = if let Some(p) = service {
                Action::EnableSsh(p)
            } else if mode == "create" {
                Action::Create {
                    user: &input,
                    shell: get_shell()?,
                }
            } else {
                let account = last.users.get(index).ok_or_else(invalid)?;
                let uid = account.uid;
                match mode.as_str() {
                    "edit" if uid != 0 => Action::Shell(uid, get_shell()?),
                    "delete" if uid != 0 && input == account.name => Action::Delete(uid),
                    "default" if uid != 0 => Action::Default(uid),
                    "mirrors" if account.mirrors.is_some() => Action::Mirrors(
                        uid,
                        wslctl_engine::MIRRORS.get(node).ok_or_else(invalid)?,
                        wslctl_engine::PNPM_MIRRORS.get(pnpm).ok_or_else(invalid)?,
                    ),
                    "password" => Action::Password(uid, &password),
                    "disable" => Action::DisablePassword(uid),
                    "rotate" => Action::Rotate(uid, &password),
                    "authorize" => Action::Authorize(uid, &password),
                    "bind" => Action::Bind(uid, &file),
                    "retry-key" if account.pending_key => match account.pending_action {
                        Some("authorize") => Action::Authorize(uid, ""),
                        Some("rotate") => Action::Rotate(uid, ""),
                        Some("bind") => Action::Bind(uid, &account.public_key),
                        _ => return Err(invalid()),
                    },
                    "clear" => Action::Clear {
                        uid,
                        delete_files: checked,
                    },
                    _ => return Err(invalid()),
                }
            };
            accounts::apply(&instance, Some(&id), last, op)
        })();
        drop(password);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if ui.get_key_id() != id.as_str() || ui.get_panel() != "keys" {
                return;
            }
            ui.set_key_busy(false);
            clear(&ui);
            match result {
                Err(e) => error(&ui, e),
                Ok(s) => {
                    display(&ui, &s);
                    if !matches!(mode.as_str(), "inspect" | "delete" | "service" | "default") {
                        let target = if mode == "create" {
                            s.users.iter().position(|u| u.name == input)
                        } else {
                            before
                                .as_ref()
                                .and_then(|v| v.users.get(index))
                                .and_then(|old| {
                                    s.users
                                        .iter()
                                        .position(|x| x.uid == old.uid && x.name == old.name)
                                })
                        };
                        if let Some(i) = target {
                            edit(&ui, &s, i);
                        }
                    }
                    if let Ok(mut slot) = store.lock() {
                        *slot = Some(s);
                    }
                }
            }
        });
    });
    Ok(())
}

fn act(ui: &Wizard, op: &str, state: &Preview) -> Result<()> {
    if ui.get_key_busy() {
        return Ok(());
    }
    match ui.get_panel().as_str() {
        "credentials" => return provision::command(ui, op),
        "account-plan" => {
            if op == "submit" {
                provision::submit(ui)?;
            } else if op == "close" {
                clear(ui);
                ui.set_panel("".into());
            }
            return Ok(());
        }
        "keys" => (),
        _ => return Ok(()),
    }
    if op == "apply" || op == "inspect" {
        return apply(ui, state, op == "inspect");
    }
    if op == "random" {
        return random(ui);
    }
    if op == "browse" {
        if let Some(path) =
            credentials::public_file(runtime::window_handle(ui).ok_or_else(invalid)?)?
        {
            ui.set_key_file(path.into());
        }
        return Ok(());
    }
    clear(ui);
    let mut slot = state.lock().map_err(|_| invalid())?;
    let mode = ui.get_key_mode();
    if op == "close" && matches!(mode.as_str(), "list" | "inspect") {
        *slot = None;
        ui.set_accounts(slint::ModelRc::default());
        ui.set_panel("instance".into());
        return Ok(());
    }
    let snapshot = slot.as_ref().ok_or_else(invalid)?;
    match op {
        "close" if matches!(mode.as_str(), "edit" | "create" | "service") => display(ui, snapshot),
        "close" | "edit" => edit(ui, snapshot, selected(ui, snapshot)?),
        "create" => {
            ui.set_key_mode(op.into());
            ui.set_key_user("".into());
            ui.set_key_shell(credentials::default_shell(snapshot).unwrap_or(0) as i32);
        }
        "service" => {
            ui.set_key_mode(op.into());
            if ui.get_key_port().is_empty() {
                ui.set_key_port("22".into());
            }
        }
        "mirrors" | "password" | "delete" | "disable" | "default" | "rotate" | "authorize"
        | "clear" | "bind" | "retry-key" => {
            selected(ui, snapshot)?;
            ui.set_key_mode(op.into());
            if op == "password" {
                random(ui)?;
            }
            if op == "delete" {
                ui.set_key_user("".into());
            }
        }
        _ => return Err(invalid()),
    }
    Ok(())
}

pub(super) fn connect(ui: &Wizard) {
    let state = Preview::default();
    let store = state.clone();
    let weak = ui.as_weak();
    ui.on_ssh_open(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_page() != 3
            || ui.get_key_busy()
            || ui.get_recovery_blocked()
            || ui.get_resuming()
            || !matches!(ui.get_panel().as_str(), "" | "instance")
        {
            return;
        }
        let Ok(rows) = serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot()) else {
            return;
        };
        let Some(i) = rows
            .iter()
            .find(|i| i.name == name.as_str() && i.version == 2 && i.backup())
        else {
            return;
        };
        clear(&ui);
        ui.set_key_name(name);
        ui.set_key_id(i.id.as_str().into());
        ui.set_key_mode("inspect".into());
        ui.set_panel("keys".into());
        if i.running
            && let Err(e) = apply(&ui, &store, true)
        {
            error(&ui, e);
        }
    });
    let weak = ui.as_weak();
    ui.on_ssh_action(move |op| {
        if let Some(ui) = weak.upgrade()
            && let Err(e) = act(&ui, &op, &state)
        {
            error(&ui, e);
        }
    });
    let weak = ui.as_weak();
    ui.on_account_copy(move |value| {
        if let Some(ui) = weak.upgrade()
            && ui.get_panel() == "credentials"
            && let Err(e) = provision::copy(&ui, &value)
        {
            error(&ui, e);
        }
    });
}
