//! Sign-in keys use an explicit second action, bound to the inspected registration.
use super::*;
use wslctl_windows::{
    management::Instance,
    ssh::{self, Request},
};
use zeroize::Zeroizing;

fn clear_secret(ui: &Wizard) {
    ui.set_key_pass("".into());
    ui.set_key_repeat("".into());
}
fn reset(ui: &Wizard) {
    clear_secret(ui);
    ui.set_key_public("".into());
    ui.set_key_path("".into());
    ui.set_key_account("".into());
    ui.set_key_fingerprint("".into());
    ui.set_key_binding("".into());
    ui.set_key_authorized(false);
    ui.set_key_message(
        if ui.get_key_root() {
            "仅在你明确授权时为 root 增加独立登录密钥。工具不会更改 sshd 的 root 登录策略。"
        } else if ui.get_key_initial() {
            "请先在普通终端运行下方命令，按发行版提示完成用户初始化，然后点击「检查账号」。"
        } else {
            "检查会启动这个实例，核对默认日常账号、已有密钥和 SSH 服务。不会安装或启动服务。"
        }
        .into(),
    );
}
pub(super) fn open(ui: &Wizard, name: &str, id: &str, first: bool) {
    if id.is_empty() || ui.get_key_busy() || !ui.get_panel().is_empty() {
        return;
    }
    ui.set_key_name(name.into());
    ui.set_key_id(id.into());
    ui.set_key_root(false);
    ui.set_key_initial(first);
    reset(ui);
    ui.set_panel("keys".into());
}
pub(super) fn connect(ui: &Wizard) {
    let weak = ui.as_weak();
    ui.on_ssh_open(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_page() != 3 || ui.get_recovery_blocked() || ui.get_resuming() {
            return;
        }
        let Ok(all) = serde_json::from_str::<Vec<Instance>>(&ui.get_snapshot()) else {
            return;
        };
        if let Some(i) = all
            .iter()
            .find(|i| i.name == name.as_str() && i.version == 2 && i.backup())
        {
            open(&ui, &i.name, &i.id, false);
        }
    });
    let weak = ui.as_weak();
    ui.on_ssh_action(move |op| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_panel() != "keys" || ui.get_key_busy() {
            return;
        }
        let apply = match op.as_str() {
            "close" => {
                reset(&ui);
                ui.set_panel("".into());
                return;
            }
            "change" => {
                reset(&ui);
                return;
            }
            "inspect" => false,
            "apply" if !ui.get_key_binding().is_empty() && !ui.get_key_authorized() => true,
            _ => return,
        };
        let pass = Zeroizing::new(ui.get_key_pass().to_string());
        if apply && pass.as_str() != ui.get_key_repeat().as_str() {
            ui.set_key_message("两次输入的口令不同，请重新输入。".into());
            clear_secret(&ui);
            return;
        }
        let id = ui.get_key_id().to_string();
        let name = ui.get_key_name().to_string();
        let binding = ui.get_key_binding().to_string();
        let root = ui.get_key_root();
        reset(&ui);
        ui.set_key_busy(true);
        ui.set_key_message(
            if apply {
                "正在复核账号和实例，并写入公钥…"
            } else {
                "正在检查目标账号及 SSH 服务…"
            }
            .into(),
        );
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = ssh::run(Request {
                name: &name,
                registration: Some(&id),
                binding: apply.then_some(binding.as_str()),
                root,
                apply,
                passphrase: if apply { &pass } else { "" },
            });
            drop(pass);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_key_busy(false);
                if ui.get_panel() != "keys"
                    || ui.get_key_id() != id.as_str()
                    || ui.get_key_root() != root
                {
                    return;
                }
                match result {
                    Err(e) => ui.set_key_message(format!("{}  [{}]", e.message, e.reason).into()),
                    Ok(status) => {
                        ui.set_key_binding(status.binding.into());
                        ui.set_key_path(status.identity_file.into());
                        ui.set_key_account(
                            format!("{}  ·  UID {}", status.user, status.uid).into(),
                        );
                        ui.set_key_public(status.public_key.unwrap_or_default().into());
                        ui.set_key_fingerprint(status.fingerprint.unwrap_or_default().into());
                        ui.set_key_authorized(status.authorized);
                        let state = if status.authorized {
                            "公钥已授权"
                        } else if !ui.get_key_public().is_empty() {
                            "本机密钥可复用，公钥待授权"
                        } else {
                            "尚未创建登录密钥"
                        };
                        let protection = if ui.get_key_public().is_empty() {
                            ""
                        } else if status.encrypted {
                            "（有口令）"
                        } else {
                            "（无口令）"
                        };
                        let service = status.listening_port.map_or(
                            "未确认 SSH 服务监听，请在实例内核对服务。".into(),
                            |p| format!("检测到 sshd 监听端口 {p}，尚未验证登录。"),
                        );
                        ui.set_key_message(format!("{state}{protection}。{service}").into());
                    }
                }
            });
        });
    });
}
