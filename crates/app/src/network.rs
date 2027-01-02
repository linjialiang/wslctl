use super::*;
use wslctl_engine::Sources;
use wslctl_windows::nat;
use wslctl_windows::preferences::{self, Mode, Settings};

fn docker_sources() -> clap::builder::PossibleValuesParser {
    use clap::builder::{PossibleValue, PossibleValuesParser};
    PossibleValuesParser::new(
        wslctl_engine::DOCKER_SOURCES
            .into_iter()
            .map(PossibleValue::new)
            .chain(
                wslctl_engine::LEGACY_DOCKER_SOURCES
                    .into_iter()
                    .map(|id| PossibleValue::new(id).hide(true)),
            ),
    )
}

#[derive(Default, clap::Args)]
pub(super) struct SourceArgs {
    #[arg(help = wslctl_windows::i18n::text("fnm · GitHub"))]
    #[arg(long,value_parser=["github"])]
    pub fnm_source: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("Node.js 发行文件来源"))]
    #[arg(long,value_parser=wslctl_engine::MIRRORS)]
    pub node_source: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("pnpm 注册表"))]
    #[arg(long,value_parser=wslctl_engine::PNPM_MIRRORS)]
    pub pnpm_source: Option<String>,
    #[arg(long, value_parser = docker_sources(), help = wslctl_windows::i18n::text("Docker Hub 默认使用官方源，选择国内镜像可同时配置三个镜像站"))]
    pub docker_source: Option<String>,
}
impl SourceArgs {
    pub fn sources(&self) -> Sources {
        Sources {
            fnm: self.fnm_source.clone(),
            ohmyzsh: None,
            node: self.node_source.clone(),
            pnpm: self.pnpm_source.clone(),
            docker: self.docker_source.clone(),
        }
    }
}
#[derive(clap::Args)]
pub(super) struct ModeConsent {
    #[arg(long, conflicts_with = "yes", required_unless_present = "yes")]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
}

#[derive(Subcommand)]
pub(super) enum Network {
    #[command(about = wslctl_windows::i18n::text("显示当前账号的网络设置摘要（隐藏地址）"))]
    Show,
    #[command(about = wslctl_windows::i18n::text("备份用户网络配置并切换到 NAT，需手动重启 WSL 后复检"))]
    SetNat(ModeConsent),
    #[command(about = i18n::text("切换 WSL 2 网络模式，影响当前账号的所有实例，需手动重启 WSL"))]
    SetMode {
        #[arg(long, value_parser = ["auto", "mirrored", "nat", "virtioproxy", "consomme", "none", "bridged"], help=i18n::text("auto 首选 Mirrored，实际模式以 WSL 生效结果为准。none 禁用网络"))]
        mode: String,
        #[command(flatten)]
        consent: ModeConsent,
    },
    #[command(about = i18n::text("启动指定实例，仅当配置和实际网络模式均为 NAT 时通过"))]
    VerifyNat {
        #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
        distro: String,
    },
    #[command(about = i18n::text("启动指定实例并核验 WSL 2 网络模式"))]
    VerifyMode {
        #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
        distro: String,
    },
    #[command(about = wslctl_windows::i18n::text("设置 wslctl 代理。地址支持 http、https、socks4、socks5，格式为 协议://主机:端口，不含账号密码"))]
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
    #[command(about = wslctl_windows::i18n::text("对比 Node.js 和 pnpm 在线镜像。可指定运行中的实例，默认使用本机"))]
    Test {
        #[arg(long)]
        distro: Option<String>,
    },
}
fn set_mode(stage: &str, mode: &str, consent: ModeConsent) -> Result<Value> {
    let status = if consent.yes {
        nat::switch_mode(mode)?
    } else {
        nat::detect()?
    };
    let target = status.target_mode(mode)?;
    Ok(json!({
        "mode": "network", "stage": stage,
        "management": {
            "networkMode": status, "requestedMode": mode, "targetMode": target,
            "dryRun": consent.dry_run, "manualRestart": consent.yes && status.state != "verified"
        }
    }))
}

fn verification(status: nat::Status, nat_only: bool) -> Value {
    let failed = if nat_only {
        !status.is_nat()
    } else {
        !status.has_runtime_mode()
    };
    json!({
        "mode":"network", "stage": if nat_only { "verify-nat" } else { "verify-mode" },
        "management":{"networkMode":status,"failed":failed}
    })
}

pub(super) fn execute(cmd: Network) -> Result<Value> {
    let s = match cmd {
        Network::Show => preferences::load()?,
        Network::SetNat(consent) => return set_mode("set-nat", "nat", consent),
        Network::SetMode { mode, consent } => return set_mode("set-mode", &mode, consent),
        Network::VerifyNat { distro } => return Ok(verification(nat::verify_nat(&distro)?, true)),
        Network::VerifyMode { distro } => return Ok(verification(nat::verify(&distro)?, false)),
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
                apt_official: false,
                apt_source: None,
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
            let previous = preferences::load().unwrap_or_default();
            s.sources = previous.sources;
            s.apt_official = previous.apt_official;
            s.apt_source = previous.apt_source;
            s.sources.override_with(&sources.sources());
            s.normalize_docker_default();
            preferences::save(&s)?;
            s
        }
    };
    Ok(
        json!({"mode":"network","stage":"preferences","management":{"networkMode":nat::detect().ok(),"proxyMode":s.mode_name(),"separateWslProxy":!s.guest.is_empty(),"sources":s.sources}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_verifier_requires_nat_but_general_verifier_accepts_fallback() {
        let mut status = nat::Status {
            actual: Some("virtioproxy".into()),
            configured: "nat".into(),
            recommended: "mirrored",
            state: "fallback",
            candidate: None,
            candidate_id: None,
        };
        assert_eq!(
            verification(status.clone(), true)["management"]["failed"],
            true
        );
        assert_eq!(
            verification(status.clone(), false)["management"]["failed"],
            false
        );
        status.configured = "unknown".into();
        status.state = "unsupported";
        assert_eq!(
            verification(status.clone(), false)["management"]["failed"],
            false
        );
        assert_eq!(
            verification(status.clone(), true)["management"]["failed"],
            true
        );
        status.configured = "nat".into();
        for mode in [None, Some("unknown".to_string())] {
            status.actual = mode;
            assert_eq!(
                verification(status.clone(), false)["management"]["failed"],
                true
            );
        }
        status.actual = Some("nat".into());
        status.state = "verified";
        assert_eq!(verification(status, true)["management"]["failed"], false);
    }
}
