//! No password or passphrase is ever a command-line argument or JSON result.
use super::*;
use wslctl_windows::accounts::{self, Action as Change};

#[derive(clap::Args)]
pub(super) struct Target {
    #[arg(long,value_parser=clap::builder::NonEmptyStringValueParser::new())]
    distro: String,
    #[arg(long, conflicts_with = "dry_run")]
    yes: bool,
    #[arg(long)]
    dry_run: bool,
}
#[derive(clap::Args)]
pub(super) struct User {
    #[command(flatten)]
    target: Target,
    #[arg(long)]
    uid: u32,
}
#[derive(Subcommand)]
pub(super) enum Command {
    #[command(about=i18n::text("列出本地用户、可用登录 Shell、密钥及 SSH 服务状态"))]
    List {
        #[arg(long)]
        distro: String,
    },
    #[command(about=i18n::text("创建日常用户和主目录，初始密码锁定"))]
    Create {
        #[command(flatten)]
        target: Target,
        #[arg(long)]
        user: String,
        #[arg(long, default_value = "/bin/sh")]
        shell: String,
    },
    #[command(about=i18n::text("更改日常用户的登录 Shell"))]
    Shell {
        #[command(flatten)]
        user: User,
        #[arg(long)]
        shell: String,
    },
    #[command(about=i18n::text("更换默认用户和受管主账号，重启目标实例后生效"))]
    Default(User),
    #[command(about=i18n::text("通过标准输入的单行密码重置账号密码"))]
    Password {
        #[command(flatten)]
        user: User,
        #[arg(long, required = true)]
        password_stdin: bool,
    },
    #[command(about=i18n::text("清除并禁用账号密码，保留密钥授权"))]
    DisablePassword(User),
    #[command(about=i18n::text("删除指定日常用户，保留主目录。需核对用户名"))]
    Delete {
        #[command(flatten)]
        user: User,
        #[arg(long)]
        confirm_user: String,
    },
    #[command(about=i18n::text("启用 SSH 快捷登录，允许 root 密钥登录，保持防火墙设置"))]
    Ssh {
        #[command(flatten)]
        target: Target,
        #[arg(long,default_value="22",value_parser=clap::value_parser!(u16).range(1..))]
        port: u16,
    },
}
pub(super) fn execute(cmd: Command) -> Result<Value> {
    let mut secret = None;
    let (target, action, stage, uid) = match &cmd {
        Command::List { distro } => {
            return Ok(
                json!({"mode":"accounts","stage":"list","management":accounts::list(distro,None)?}),
            );
        }
        Command::Create {
            target,
            user,
            shell,
        } => {
            wslctl_engine::validate_new_user(user).map_err(bad)?;
            (target, Change::Create { user, shell }, "create", None)
        }
        Command::Shell { user, shell } if user.uid >= 1000 => (
            &user.target,
            Change::Shell(user.uid, shell),
            "shell",
            Some(user.uid),
        ),
        Command::Default(user) if user.uid >= 1000 => (
            &user.target,
            Change::Default(user.uid),
            "default",
            Some(user.uid),
        ),
        Command::Password { user, .. } => {
            if user.target.yes {
                secret = Some(keys::secret()?);
            }
            (
                &user.target,
                Change::Password(user.uid, secret.as_ref().map_or("", |p| p.as_str())),
                "password",
                Some(user.uid),
            )
        }
        Command::DisablePassword(user) => (
            &user.target,
            Change::DisablePassword(user.uid),
            "disable-password",
            Some(user.uid),
        ),
        Command::Delete { user, .. } if user.uid >= 1000 => (
            &user.target,
            Change::Delete(user.uid),
            "delete",
            Some(user.uid),
        ),
        Command::Ssh { target, port } => (target, Change::EnableSsh(*port), "ssh", None),
        _ => return Err(bad("请检查用户名、登录 Shell、密码及密钥设置。")),
    };
    let before = accounts::list(&target.distro, None)?;
    if let Some(id) = uid {
        let selected = before
            .users
            .iter()
            .find(|u| u.uid == id)
            .ok_or_else(|| bad("请检查用户名、登录 Shell、密码及密钥设置。"))?;
        if let Command::Delete { confirm_user, .. } = &cmd
            && selected.name != *confirm_user
        {
            return Err(bad("请检查用户名、登录 Shell、密码及密钥设置。"));
        }
    }
    let status = if target.yes {
        accounts::apply(&target.distro, None, &before, action)?
    } else {
        before
    };
    Ok(json!({"mode":"accounts","stage":stage,"dryRun":!target.yes,"uid":uid,"management":status}))
}
