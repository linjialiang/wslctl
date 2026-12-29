//! CLI sign-in keys live outside the Debian software management plan.
use super::*;
use std::io::Read;
use zeroize::Zeroizing;
#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    distro: String,
    #[arg(help = wslctl_windows::i18n::text("单独管理 root 身份，默认只处理实例的日常用户"))]
    #[arg(long)]
    root: bool,
    #[arg(help = wslctl_windows::i18n::text("创建或复用本机密钥，并写入目标账号的公钥"))]
    #[arg(long, requires = "yes")]
    apply: bool,
    #[arg(long, requires = "apply")]
    yes: bool,
    #[arg(help = wslctl_windows::i18n::text("仅新建密钥时从管道读取一行口令，不接受命令行口令"))]
    #[arg(long, requires = "apply")]
    passphrase_stdin: bool,
}
pub(super) fn execute(o: Options) -> Result<Value> {
    let mut pass = Zeroizing::new(String::new());
    if o.passphrase_stdin {
        if io::stdin().is_terminal() {
            return Err(bad("请通过安全管道提供口令，或在图形界面输入。"));
        }
        io::stdin()
            .take(1027)
            .read_to_string(&mut pass)
            .map_err(|_| bad("无法读取口令"))?;
        if pass.ends_with('\n') {
            pass.pop();
            if pass.ends_with('\r') {
                pass.pop();
            }
        }
        if pass.is_empty() {
            return Err(bad("管道口令不能为空"));
        }
    }
    let status = wslctl_windows::ssh::run(wslctl_windows::ssh::Request {
        name: &o.distro,
        root: o.root,
        apply: o.apply,
        passphrase: &pass,
        registration: None,
        binding: None,
    })?;
    Ok(
        json!({"mode":"ssh-keys","stage":if o.apply{"authorize"}else{"inspect"},"management":status}),
    )
}
