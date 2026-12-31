//! CLI sign-in keys live outside the Debian software management plan.
use super::*;
use std::io::Read;
use wslctl_windows::accounts::{self, Action as Change};
use zeroize::Zeroizing;
#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("key_action").args(["apply","rotate","clear","bind"]).requires("yes")))]
pub(super) struct Options {
    #[arg(long)]
    distro: String,
    #[arg(long,conflicts_with="root",help=i18n::text("按 Linux UID 选择账号，0 表示 root"))]
    uid: Option<u32>,
    #[arg(help = i18n::text("单独管理 root 身份，默认只处理实例的日常用户"))]
    #[arg(long)]
    root: bool,
    #[arg(long,help = i18n::text("创建或复用本机密钥，并写入目标账号的公钥"))]
    apply: bool,
    #[arg(long,help=i18n::text("生成并授权新密钥，然后撤销旧的受管授权"))]
    rotate: bool,
    #[arg(long,help=i18n::text("绑定已有 OpenSSH 公钥文件，保留外部文件"))]
    bind: Option<String>,
    #[arg(long,help=i18n::text("撤销受管授权并清除 Windows SSH 别名"))]
    clear: bool,
    #[arg(long,requires="clear",help=i18n::text("同时永久删除本工具为该用户保存的密钥对"))]
    delete_files: bool,
    #[arg(long, requires = "key_action")]
    yes: bool,
    #[arg(long,requires="key_action",conflicts_with_all=["clear","bind"],help = i18n::text("仅新建密钥时从管道读取一行口令，不接受命令行口令"))]
    passphrase_stdin: bool,
}
pub(super) fn secret() -> Result<Zeroizing<String>> {
    if io::stdin().is_terminal() {
        return Err(bad("请通过安全管道提供口令，或在图形界面输入。"));
    }
    let mut value = Zeroizing::new(String::new());
    io::stdin()
        .take(1027)
        .read_to_string(&mut value)
        .map_err(|_| bad("无法读取口令"))?;
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    if value.is_empty() {
        return Err(bad("管道口令不能为空"));
    }
    if value.contains(['\r', '\n', '\0']) || value.len() > 1024 {
        return Err(bad("无法读取口令"));
    }
    Ok(value)
}
pub(super) fn execute(o: Options) -> Result<Value> {
    let pass = if o.passphrase_stdin {
        secret()?
    } else {
        Zeroizing::new(String::new())
    };
    if o.uid.is_none() && !o.clear && !o.rotate && o.bind.is_none() {
        let status = wslctl_windows::ssh::run(wslctl_windows::ssh::Request {
            name: &o.distro,
            root: o.root,
            apply: o.apply,
            passphrase: &pass,
            registration: None,
            binding: None,
        })?;
        return Ok(
            json!({"mode":"ssh-keys","stage":if o.apply{"authorize"}else{"inspect"},"management":status}),
        );
    }
    let before = accounts::list(&o.distro, None)?;
    let uid = before
        .users
        .iter()
        .find(|u| {
            o.uid.map_or_else(
                || {
                    if o.root {
                        u.uid == 0
                    } else {
                        u.default && u.uid != 0
                    }
                },
                |id| u.uid == id,
            )
        })
        .ok_or_else(|| bad("请检查用户名、登录 Shell、密码及密钥设置。"))?
        .uid;
    let (stage, change) = if o.clear {
        (
            "clear",
            Change::Clear {
                uid,
                delete_files: o.delete_files,
            },
        )
    } else if o.rotate {
        ("rotate", Change::Rotate(uid, &pass))
    } else if let Some(path) = &o.bind {
        ("bind", Change::Bind(uid, path))
    } else {
        ("authorize", Change::Authorize(uid, &pass))
    };
    let snapshot = if o.yes {
        accounts::apply(&o.distro, None, &before, change)?
    } else {
        before
    };
    let selected = snapshot
        .users
        .iter()
        .find(|u| u.uid == uid)
        .ok_or_else(|| bad("请检查用户名、登录 Shell、密码及密钥设置。"))?;
    Ok(json!({"mode":"ssh-keys","stage":if o.yes{stage}else{"inspect"},"management":selected}))
}
