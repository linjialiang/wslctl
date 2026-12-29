use super::*;
use wslctl_windows::library::{self, Request};

#[derive(clap::Args)]
pub(super) struct Confirm {
    #[arg(long, required_unless_present = "dry_run", conflicts_with = "dry_run")]
    yes: bool,
    #[arg(long)]
    dry_run: bool,
}
#[derive(Subcommand)]
pub(super) enum Command {
    #[command(about = wslctl_windows::i18n::text("查询微软 WSL 清单，按 Debian 和其他发行版分组"))]
    Online,
    #[command(about = wslctl_windows::i18n::text("仅准备 WSL 平台，需管理员授权"))]
    PrepareWsl {
        #[arg(long)]
        wsl_msi: Option<String>,
        #[arg(help = wslctl_windows::i18n::text("强制运行 wsl.exe --update，更新后重新核验版本"))]
        #[arg(long)]
        update: bool,
        #[arg(help = wslctl_windows::i18n::text("改用 wsl.exe --update --web-download"))]
        #[arg(long, requires = "update", conflicts_with = "wsl_msi")]
        web_download: bool,
        #[command(flatten)]
        confirm: Confirm,
    },
    #[command(about = wslctl_windows::i18n::text("通过 WSL 原生安装，使用根目录下的独立实例目录，首次启动时初始化"))]
    InstallNative {
        #[arg(long)]
        distribution: String,
        #[arg(long)]
        distro: String,
        #[arg(long)]
        root: String,
        #[command(flatten)]
        confirm: Confirm,
    },
    #[command(about = wslctl_windows::i18n::text("扫描本地根目录及一级子目录下的 ext4.vhdx"))]
    ScanDisks {
        #[arg(long)]
        root: String,
    },
    #[command(about = wslctl_windows::i18n::text("原地注册可信且已另行备份的 WSL 2 磁盘，注销会删除数据"))]
    Link {
        #[arg(long)]
        distro: String,
        #[arg(long)]
        path: String,
        #[command(flatten)]
        confirm: Confirm,
    },
    #[command(about = wslctl_windows::i18n::text("设置当前用户登录时自动启动指定实例"))]
    Autostart {
        #[arg(long)]
        distro: String,
        #[arg(long, required_unless_present = "disable", conflicts_with = "disable")]
        enable: bool,
        #[arg(long)]
        disable: bool,
        #[command(flatten)]
        confirm: Confirm,
    },
}
pub(super) fn execute(cmd: Command) -> Result<Value> {
    use Command::*;
    use wslctl_windows::runtime::{Source, with_options};
    let mut source = Source::Native;
    let (mode, req, dry) = match cmd {
        Online => ("online", Request::Online, false),
        PrepareWsl {
            wsl_msi,
            confirm,
            update,
            web_download,
        } => {
            if let Some(s) = wsl_msi {
                source = Source::parse(&s)?;
            } else if web_download {
                source = Source::Web;
            }
            (
                "prepare-wsl",
                Request::Prepare {
                    reopen: None,
                    update,
                    continuation: None,
                },
                confirm.dry_run,
            )
        }
        InstallNative {
            distribution,
            distro,
            root,
            confirm,
        } => (
            "install-native",
            Request::Native {
                distribution,
                target: library::target(&root, &distro)?,
            },
            confirm.dry_run,
        ),
        ScanDisks { root } => ("scan-disks", Request::Scan { root }, false),
        Link {
            distro,
            path,
            confirm,
        } => (
            "link",
            Request::Link {
                name: distro,
                path,
                expected: None,
            },
            confirm.dry_run,
        ),
        Autostart {
            distro,
            enable,
            confirm,
            ..
        } => (
            "autostart",
            Request::Startup {
                name: distro,
                enabled: enable,
                expected: None,
            },
            confirm.dry_run,
        ),
    };
    let result = with_options(source, None, || library::execute(req, dry))?;
    Ok(
        json!({"mode":mode,"stage":if dry{"plan"}else{"management"},"dryRun":dry,"management":result}),
    )
}
