use super::*;
use wslctl_engine::Sources;
use wslctl_windows::preferences::{self, Mode, Settings};

#[derive(Default, clap::Args)]
pub(super) struct SourceArgs {
    #[arg(help = wslctl_windows::i18n::text("fnm 在线安装或内置离线安装"))]
    #[arg(long,value_parser=["github","builtin"])]
    pub fnm_source: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("Node.js 发行文件来源"))]
    #[arg(long,value_parser=["official","npmmirror","tencent"])]
    pub node_source: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("pnpm 注册表"))]
    #[arg(long,value_parser=["official","npmmirror","tencent"])]
    pub pnpm_source: Option<String>,
    #[arg(long,value_parser=["official","daocloud","1ms"],help=wslctl_windows::i18n::text("Docker Hub 镜像源，默认官方"))]
    pub docker_source: Option<String>,
}
impl SourceArgs {
    pub fn sources(&self) -> Sources {
        Sources {
            fnm: self.fnm_source.clone(),
            node: self.node_source.clone(),
            pnpm: self.pnpm_source.clone(),
            docker: self.docker_source.clone(),
        }
    }
}
#[derive(Subcommand)]
pub(super) enum Network {
    #[command(about = wslctl_windows::i18n::text("显示当前账号的网络设置摘要（隐藏地址）"))]
    Show,
    #[command(about = wslctl_windows::i18n::text("仅设置工具代理。自定义地址仅接受不含凭据的 http://主机:端口"))]
    Set {
        #[arg(long,value_parser=["system","direct","manual"])]
        mode: String,
        #[arg(long)]
        address: Option<String>,
        #[arg(long)]
        wsl_address: Option<String>,
        #[command(flatten)]
        sources: SourceArgs,
        #[arg(long)]
        yes: bool,
    },
    #[command(about = wslctl_windows::i18n::text("对比官方、npmmirror 和腾讯云。指定实例将启动已登记的 Debian"))]
    Test {
        #[arg(long)]
        distro: Option<String>,
    },
}
pub(super) fn execute(cmd: Network) -> Result<Value> {
    let s = match cmd {
        Network::Show => preferences::load()?,
        Network::Test { distro } => {
            let result =
                wslctl_windows::mirrors::compare(&preferences::load()?, distro.as_deref())?;
            return Ok(
                json!({"mode":"network","stage":"compare","management":{"summary":result.summary(),"recommendation":result.recommendation(),"comparison":result}}),
            );
        }
        Network::Set {
            mode,
            address,
            wsl_address,
            sources,
            yes,
        } => {
            let mut s = Settings {
                mode: match mode.as_str() {
                    "manual" => Mode::Manual,
                    "system" => Mode::System,
                    _ => Mode::Direct,
                },
                windows: address.unwrap_or_default(),
                guest: wsl_address.unwrap_or_default(),
                sources: Sources::default(),
            };
            if (s.mode != Mode::Manual && !s.windows.is_empty())
                || (s.mode == Mode::Direct && !s.guest.is_empty())
            {
                return Err(preferences::INVALID);
            }
            s.validate()?;
            if !yes {
                return Err(bad("保存网络设置需指定 --yes"));
            }
            s.sources = preferences::load().unwrap_or_default().sources;
            s.sources.override_with(&sources.sources());
            preferences::save(&s)?;
            s
        }
    };
    Ok(
        json!({"mode":"network","stage":"preferences","management":{"proxyMode":s.mode_name(),"separateWslProxy":!s.guest.is_empty(),"sources":s.sources}}),
    )
}
