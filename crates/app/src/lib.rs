mod accounts;
#[cfg(all(windows, target_arch = "x86_64"))]
mod gui;
mod keys;
mod language;
mod library;
mod manage;
mod names;
mod network;
mod packages;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod task;
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Write},
    process::ExitCode,
};
use wslctl_catalog::Catalog;
use wslctl_engine::{AptSource, GitIdentity, OPTIONS, Selection};
use wslctl_storage::{Software, Target};
use wslctl_windows::i18n;
use wslctl_windows::{Failure, Result};

#[derive(Parser)]
#[command(
    name = "wslctl-cli",
    version,
    about = i18n::text("wsl 管家 · Windows x64 / Debian WSL 2")
)]
struct Args {
    #[arg(long, global = true, value_parser = ["en","zh-CN"], help = i18n::text("命令行语言，默认英文"))]
    lang: Option<String>,
    #[arg(long, global = true, help = i18n::text("以 JSON 格式输出"))]
    json: bool,
    #[arg(long, global = true, hide = true)]
    caller_sid: Option<String>,
    #[command(subcommand)]
    action: Action,
}
#[derive(clap::Args)]
struct Choices {
    #[command(flatten)]
    sources: network::SourceArgs,
    #[arg(long, value_parser=["on","off"],help=i18n::text("日常用户的 Git HTTPS 凭据明文保存，新装默认开启"))]
    git_credential_store: Option<String>,
    #[arg(long, value_parser=["local","lan"],help=i18n::text("Gitea 默认仅本机，局域网模式使用自签名 HTTPS"))]
    gitea_access: Option<String>,
    #[arg(long,help=i18n::text("局域网访问的私有 IPv4 地址或主机名"))]
    gitea_host: Option<String>,
    #[arg(long,help=i18n::text("Gitea 网页端口，默认 3000"))]
    gitea_web_port: Option<u16>,
    #[arg(long,help=i18n::text("Gitea SSH 端口，默认 2222"))]
    gitea_ssh_port: Option<u16>,
    #[arg(help = wslctl_windows::i18n::text("Debian 软件源，新建默认 ustc，补装默认保留现有源"))]
    #[arg(long,value_parser=["ustc","official","tuna","aliyun","tencent","huawei"])]
    apt_source: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("逗号分隔组件 ID，none 表示仅配置必装项"))]
    #[arg(long, conflicts_with = "profile")]
    components: Option<String>,
    #[arg(help = wslctl_windows::i18n::text("Git 软件包安装失败时，允许暂缓 Git 并继续其他组件"))]
    #[arg(long)]
    allow_git_fallback: bool,
    #[arg(help = wslctl_windows::i18n::text("从标准输入读取包含 name 和 email 的单行 JSON"))]
    #[arg(long)]
    git_identity_stdin: bool,
    #[arg(
        long,
        hide = true,
        requires = "caller_sid",
        conflicts_with = "git_identity_stdin"
    )]
    sealed: Option<String>,
}
impl Choices {
    fn services(&self, selected: &Selection, fresh: bool) -> Result<Option<wslctl_engine::Gitea>> {
        if self.git_credential_store.is_some() && !selected.has("git") {
            return Err(bad("未选择 Git"));
        }
        if self.sources.docker_source.is_some() && !selected.has("docker") {
            return Err(bad("请先选择 Docker 或依赖它的组件"));
        }
        let explicit = self.gitea_access.is_some()
            || self.gitea_host.is_some()
            || self.gitea_web_port.is_some()
            || self.gitea_ssh_port.is_some();
        if !explicit && (!fresh || !selected.has("gitea")) {
            return Ok(None);
        }
        let cfg = wslctl_engine::Gitea {
            lan_host: self.gitea_host.clone(),
            web_port: self.gitea_web_port.unwrap_or(3000),
            ssh_port: self.gitea_ssh_port.unwrap_or(2222),
        };
        if !selected.has("gitea")
            || (self.gitea_access.as_deref() == Some("lan")) != cfg.lan_host.is_some()
            || !cfg.valid()
        {
            return Err(bad(
                "请选择 Gitea，核对访问模式、局域网主机和两个不同的非零端口",
            ));
        }
        Ok(Some(cfg))
    }
    fn warn(&self, selected: &Selection) {
        if selected.has("git") && self.git_credential_store.as_deref() != Some("off") {
            eprintln!(
                "{}",
                i18n::text(
                    "启用 store 后，Git HTTPS 凭据将以明文保存在日常用户目录，实例备份也会包含它们。"
                )
            );
        }
        if self.gitea_access.as_deref() == Some("lan") {
            eprintln!(
                "{}",
                i18n::text("Gitea 将监听所有接口，请限制防火墙访问并核对证书指纹。")
            );
        }
    }
    fn source(&self, default: AptSource) -> AptSource {
        self.apt_source
            .as_deref()
            .and_then(AptSource::from_id)
            .unwrap_or(default)
    }
    fn software(self, selection: Selection, machine: bool, default: AptSource) -> Result<Software> {
        let mut sw = Software {
            gitea: self.services(&selection, default != AptSource::Keep)?,
            git_credential_store: self.git_credential_store.as_deref().map(|v| v == "on"),
            apt_source: self.source(default),
            sources: self.sources.sources(),
            selection,
            fallback: self.allow_git_fallback,
            ..Default::default()
        };
        if !sw.selection.has("git") {
            if self.git_identity_stdin || self.sealed.is_some() || sw.fallback {
                return Err(bad("未选择 Git"));
            }
            return Ok(sw);
        }
        if default == AptSource::Keep
            && self.git_credential_store.is_some()
            && !self.git_identity_stdin
            && self.sealed.is_none()
        {
            // An existing identity stays in Debian. The host rejects a missing identity for new Git installs.
            return Ok(sw);
        }
        if let Some(data) = self.sealed {
            if !data.is_ascii() || data.len() > 8192 || !data.len().is_multiple_of(2) {
                return Err(bad("无效续装信息"));
            }
            sw.protected = (0..data.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&data[i..i + 2], 16).map_err(|_| bad("无效续装信息")))
                .collect::<Result<_>>()?;
        } else if cfg!(windows) {
            let input = || {
                let mut line = String::new();
                io::stdin()
                    .read_line(&mut line)
                    .map_err(|_| bad("无法读取 Git 信息"))?;
                Ok(line.trim_end_matches(['\r', '\n']).to_owned())
            };
            let id: GitIdentity = if self.git_identity_stdin {
                serde_json::from_str(&input()?).map_err(|_| bad("请从标准输入提供单行 Git JSON"))?
            } else if !machine && io::stdin().is_terminal() {
                eprint!("{}", wslctl_windows::i18n::text("Git 用户名  "));
                let name = input()?;
                eprint!("{}", wslctl_windows::i18n::text("Git 邮箱  "));
                GitIdentity {
                    name,
                    email: input()?,
                }
            } else {
                return Err(bad("请选择 --git-identity-stdin 并提供 Git 用户名和邮箱"));
            };
            sw.protected = wslctl_windows::protect(&id)?;
        }
        Ok(sw)
    }
}
#[derive(Subcommand)]
enum Recovery {
    #[command(about = wslctl_windows::i18n::text("启动并只读检查待续装实例的账号和包管理状态"))]
    InspectGuest {
        #[arg(long)]
        distro: String,
    },
    #[command(about = wslctl_windows::i18n::text("只读检查待续装任务"))]
    Status,
    #[command(about = wslctl_windows::i18n::text("仅隔离待续装记录，保留实例和备份"))]
    Reset {
        #[arg(long, required_unless_present = "dry_run", conflicts_with = "dry_run")]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
    },
}
#[derive(Subcommand)]
enum GiteaCommand {
    #[command(about=i18n::text("仅在交互终端显示一次初始密码"))]
    InitialPassword {
        #[arg(long)]
        distro: String,
    },
}

#[derive(Subcommand)]
enum Action {
    #[command(subcommand,about=i18n::text("管理受管实例中的 Gitea"))]
    Gitea(GiteaCommand),
    #[command(about = wslctl_windows::i18n::text("检查指定实例的 SSH 登录密钥，默认只读。允许启动实例，首次初始化请先在终端完成"))]
    SshKeys(keys::Options),
    #[command(subcommand, about=i18n::text("管理指定 WSL 2 实例的账号和 SSH 服务。检查会启动实例，变更需 --yes"))]
    Accounts(accounts::Command),
    #[command(about = wslctl_windows::i18n::text("WSL 2 网络模式、代理、下载源配置与测速"))]
    #[command(subcommand)]
    Network(network::Network),
    #[command(about = wslctl_windows::i18n::text("修复与续装"))]
    #[command(subcommand)]
    Recovery(Recovery),
    #[command(flatten)]
    Manage(manage::Command),
    #[command(flatten)]
    Library(library::Command),
    #[command(about = wslctl_windows::i18n::text("导出本机脱敏诊断包，保存在用户本地应用数据目录"))]
    Diagnostics {
        #[arg(help = wslctl_windows::i18n::text("仅从本地事件生成报告，不调用 WSL 或 DISM"))]
        #[arg(long)]
        snapshot: bool,
        #[arg(help = wslctl_windows::i18n::text("读取指定旧版本事件，保留当前正在运行的安装程序"))]
        #[arg(
            long,
            requires = "snapshot",
            value_parser = clap::builder::PossibleValuesParser::new(wslctl_windows::snapshot_versions())
        )]
        source_version: Option<String>,
    },
    #[command(about = wslctl_windows::i18n::text("列出组件"))]
    List,
    #[command(about = wslctl_windows::i18n::text("只读检查 Windows 主机"))]
    Doctor {
        #[arg(help = wslctl_windows::i18n::text("主动检测下载源，WSL 就绪时查询在线列表，不启动 Linux 实例"))]
        #[arg(long,conflicts_with_all=["distro","install_location"])]
        network: bool,
        #[arg(long)]
        distro: Option<String>,
        #[arg(long)]
        install_location: Option<String>,
    },
    #[command(about = wslctl_windows::i18n::text("创建实例并按 --components 或 --profile base 安装软件，也可仅 --windows-only"))]
    Install {
        #[arg(help = wslctl_windows::i18n::text("wsl --list --online 返回的 Debian 发行版名称。--distro 另指定本地实例名"))]
        #[arg(long, default_value = "Debian")]
        distribution: String,
        #[command(flatten)]
        choices: Choices,
        #[arg(long)]
        dry_run: bool,
        #[arg(long,conflicts_with_all=["fnm_source","node_source","pnpm_source","docker_source","git_credential_store","gitea_access","gitea_host","gitea_web_port","gitea_ssh_port","profile","user","components","apt_source","allow_git_fallback","git_identity_stdin","sealed"])]
        windows_only: bool,
        #[arg(long, conflicts_with = "dry_run")]
        yes: bool,
        #[arg(long,value_parser=["base"])]
        profile: Option<String>,
        #[arg(long)]
        distro: Option<String>,
        #[arg(long)]
        install_location: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    #[command(about = wslctl_windows::i18n::text("核验并升级兼容的 wslctl 实例管理程序"))]
    UpgradeAgent {
        #[arg(long)]
        distro: String,
        #[arg(long)]
        yes: bool,
    },
    #[command(about = wslctl_windows::i18n::text("从 GitHub 更新指定受管实例的 Oh My Zsh"))]
    Update {
        #[arg(long)]
        distro: String,
        #[arg(long,value_parser=["ohmyzsh"])]
        component: String,
        #[arg(long)]
        yes: bool,
    },
    #[command(about = wslctl_windows::i18n::text("补装指定组件，可能重启该实例。默认完整 base"))]
    Configure {
        #[command(flatten)]
        choices: Choices,
        #[arg(long)]
        distro: Option<String>,
        #[arg(long)]
        user: String,
        #[arg(long,value_parser=["base"])]
        profile: Option<String>,
        #[arg(long)]
        yes: bool,
    },
    #[command(about = wslctl_windows::i18n::text("核对已由 Rust 版安装的实例（会启动该实例）"))]
    Check {
        #[arg(long,conflicts_with_all=["profile","user"])]
        windows_only: bool,
        #[arg(long,value_parser=["base"],requires="user")]
        profile: Option<String>,
        #[arg(long, requires = "profile")]
        user: Option<String>,
        #[arg(long)]
        distro: Option<String>,
    },
    #[command(about = wslctl_windows::i18n::text("同账号继续保存的 Windows 任务"))]
    Resume {
        #[command(flatten)]
        sources: network::SourceArgs,
        #[arg(help = wslctl_windows::i18n::text("重启后原生更新失败时改用 wsl.exe --update --web-download"))]
        #[arg(long, conflicts_with = "wsl_msi")]
        web_download: bool,
        #[arg(help = wslctl_windows::i18n::text("运行时备用安装源，github 或微软签名 x64 MSI 本地完整路径"))]
        #[arg(long)]
        wsl_msi: Option<String>,
        #[arg(help = wslctl_windows::i18n::text("未注册时重新指定微软在线列表中的 Debian 名称"))]
        #[arg(long)]
        distribution: Option<String>,
        #[arg(long)]
        allow_git_fallback: bool,
        #[arg(long)]
        yes: bool,
    },
}

fn bad(message: &'static str) -> Failure {
    Failure {
        code: 2,
        stage: "cli",
        reason: "cli.invalid",
        message,
    }
}
fn confirm(
    machine: bool,
    yes: bool,
    target: Option<&Target>,
    distribution: Option<&str>,
) -> Result<()> {
    if yes {
        return Ok(());
    }
    if machine || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(bad("非交互安装和续装需指定 --yes"));
    }
    if let Some(t) = target {
        eprintln!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!("创建 {} 到 {}", t.distro, t.location))
        )
    } else {
        eprintln!(
            "{}",
            wslctl_windows::i18n::text("继续上次保存的 Windows 安装任务。")
        )
    }
    if let Some(name) = distribution {
        eprintln!(
            "{}",
            wslctl_windows::i18n::cli()
                .render(&format!("在线发行版  {name}（安装前核对微软 WSL 列表）"))
        );
    }
    eprint!(
        "{}",
        wslctl_windows::i18n::text(
            "将按需启用 Windows 功能、更新 WSL 并安装 Debian。可能需重启。确认 [y/N] "
        )
    );
    answer()
}
fn answer() -> Result<()> {
    let _ = io::stderr().flush();
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y") {
        return Ok(());
    }
    Err(Failure {
        code: 130,
        stage: "cli",
        reason: "cli.cancelled",
        message: "已取消",
    })
}

fn request(args: Args) -> Result<Value> {
    let c = Catalog::embedded()
        .map_err(|_| Failure::new("catalog", "catalog.invalid", "组件清单无效"))?;
    let target = |name: Option<String>, path: Option<String>| -> Result<Target> {
        let distro = wslctl_engine::plan(&c, name.as_deref(), None)
            .map_err(bad)?
            .distro
            .to_owned();
        let location = match path {
            Some(p) if wslctl_windows::validate_location(&p) => p,
            Some(_) => {
                return Err(bad(
                    "请指定本地磁盘的绝对目录，不能使用根目录、保留名称或相对路径",
                ));
            }
            None => wslctl_windows::location(&distro)?,
        };
        Ok(Target { distro, location })
    };
    let mut runtime_source = wslctl_windows::runtime::Source::Native;
    let mut software = Software::default();
    let mut base_user = None;
    let mut distribution = None;
    let (mode, t) = match args.action {
        Action::Gitea(GiteaCommand::InitialPassword { distro }) => {
            if args.json
                || !io::stdin().is_terminal()
                || !io::stdout().is_terminal()
                || !io::stderr().is_terminal()
            {
                return Err(bad("仅在交互终端显示一次初始密码"));
            }
            let password =
                zeroize::Zeroizing::new(wslctl_windows::gitea_initial_password(&distro, None)?);
            eprintln!(
                "{}  {}",
                i18n::text("wslctl-admin 初始密码（仅显示一次，首次登录必须修改）"),
                password.as_str()
            );
            return Ok(json!({"mode":"gitea","stage":"initial-password"}));
        }
        Action::SshKeys(opts) => return keys::execute(opts),
        Action::Accounts(cmd) => return accounts::execute(cmd),
        Action::Network(cmd) => return network::execute(cmd),
        Action::Library(cmd) => return library::execute(cmd),
        Action::Manage(cmd) => return manage::execute(cmd, args.json),
        Action::Recovery(op) => {
            let (reset, dry) = match op {
                Recovery::InspectGuest { distro } => {
                    #[cfg(all(windows, target_arch = "x86_64"))]
                    return Ok(
                        json!({"mode":"recovery","stage":"inspect","recovery":wslctl_windows::wizard::inspect_guest(None,&distro)?}),
                    );
                    #[cfg(not(all(windows, target_arch = "x86_64")))]
                    {
                        let _ = distro;
                        return Err(Failure::new(
                            "host",
                            "windows.unsupported",
                            "需要 Windows x64",
                        ));
                    }
                }
                Recovery::Status => (false, false),
                Recovery::Reset { yes, dry_run } => (true, dry_run || !yes),
            };
            return Ok(
                json!({"mode":"recovery","stage":"state","recovery":wslctl_windows::recovery_status(reset,dry)?}),
            );
        }
        Action::Diagnostics {
            snapshot,
            source_version,
        } => {
            return Ok(
                json!({"mode":"diagnostics","stage":"diagnostics","diagnostics":wslctl_windows::report(snapshot,source_version.as_deref())?}),
            );
        }
        Action::List => {
            return Ok(
                json!({"mode":"list","stage":"catalog","catalogs":c,"options":OPTIONS,"software":wslctl_engine::SOFTWARE}),
            );
        }
        Action::Install {
            distribution: requested,
            choices,
            dry_run,
            windows_only,
            yes,
            distro,
            user,
            install_location,
            profile,
        } => {
            if !wslctl_storage::valid_distribution(&requested) {
                return Err(bad("请指定 wsl --list --online 返回的 Debian 发行版名称"));
            }
            distribution = Some(requested);
            if let Some(name) = user.as_deref() {
                wslctl_engine::validate_new_user(name).map_err(bad)?;
            }
            let distro = Some(match distro {
                Some(name) => {
                    wslctl_engine::validate_new_instance(&name).map_err(bad)?;
                    name
                }
                None => names::generate(dry_run)?,
            });
            let p = wslctl_engine::plan(&c, distro.as_deref(), user.as_deref()).map_err(bad)?;
            let selected = if let Some(ids) = &choices.components {
                Selection::parse(ids).map_err(bad)?
            } else if profile.is_some() {
                Selection::base()
            } else {
                Selection::default()
            };
            if !windows_only && dry_run {
                let t = target(distro.clone(), install_location)?;
                let mut plan = json!(p);
                plan["downloadSources"] = json!(wslctl_windows::preferences::resolve(
                    &choices.sources.sources()
                )?);
                let config = choices.services(&selected, true)?;
                if selected.has("docker") && plan["downloadSources"]["docker"].is_null() {
                    plan["downloadSources"]["docker"] = json!("official");
                }
                plan["gitCredentialStore"] = json!(selected.has("git").then(|| {
                    choices
                        .git_credential_store
                        .as_deref()
                        .map_or(c.base.defaults.git_credential_store, |v| v == "on")
                }));
                plan["giteaUrl"] = json!(config.as_ref().map(wslctl_engine::Gitea::url));
                plan["gitea"] = json!(config);
                let items = selected.items(&c, false);
                plan["base"] = json!(items);
                plan["aptSource"] =
                    json!(choices.source(wslctl_windows::preferences::apt_default()));
                plan["debianVersion"] = json!("from-instance");
                plan["distribution"] = json!(distribution);
                plan["components"] = json!(selected);
                plan["gitIdentityRequired"] = json!(selected.has("git"));
                plan["packages"] = json!(
                    items
                        .iter()
                        .flat_map(|i| &i.packages)
                        .collect::<std::collections::BTreeSet<_>>()
                );
                if profile.is_none() {
                    plan["profile"] = json!("custom");
                    plan["notices"] = json!([
                        "仅预览。配置 sudo、systemd 和所选软件。选择 Docker 将赋予等同 root 的权限。"
                    ]);
                }
                plan["installLocation"] = json!(t.location);
                return Ok(json!({"mode":"dry-run","stage":"plan","plan":plan}));
            }
            if !windows_only {
                if (profile.is_none() && choices.components.is_none()) || user.is_none() {
                    return Err(bad("请指定 --windows-only 或 --profile base --user 用户名"));
                }
                if !args.json {
                    choices.warn(&selected);
                }
                software = choices.software(
                    selected,
                    args.json,
                    wslctl_windows::preferences::apt_default(),
                )?;
                base_user = user;
                if !args.json {
                    eprintln!(
                        "{}",
                        wslctl_windows::i18n::cli()
                            .render(&format!("APT 软件源  {}", software.apt_source.label()))
                    );
                    eprintln!("{}", wslctl_windows::i18n::cli().render(&format!(
                        "所选组件 {}。日常账号将加入 sudo，选择 Docker 将授予相当于 root 的权限。",
                        software.selection.csv()))
                    )
                }
            }
            let t = target(distro, install_location)?;
            if dry_run {
                return Ok(
                    json!({"mode":"dry-run","stage":"plan","plan":{"windowsOnly":true,"distribution":distribution,"distro":t.distro,"installLocation":t.location,"windows":&c.windows.items[..3],"notices":["仅安装 Debian WSL 2，不安装基础组件。","实际安装需要管理员授权，可能需重启后运行 resume --yes。"]}}),
                );
            }
            confirm(args.json, yes, Some(&t), distribution.as_deref())?;
            ("install", Some(t))
        }
        Action::Doctor { network: true, .. } => {
            return Ok(
                json!({"mode":"doctor","stage":"network","network":wslctl_windows::network::probe()?}),
            );
        }
        Action::Doctor {
            network: false,
            distro,
            install_location,
        } => ("doctor", Some(target(distro, install_location)?)),
        Action::UpgradeAgent { distro, yes } => {
            if !yes {
                return Err(bad("请核对实例并指定 --yes 升级管理组件"));
            }
            wslctl_engine::plan(&c, Some(&distro), None).map_err(bad)?;
            return Ok(
                json!({"mode":"upgrade-agent","stage":"verify","windows":wslctl_windows::upgrade_agent(&distro,None)?}),
            );
        }
        Action::Update { distro, yes, .. } => {
            if !yes {
                return Err(bad("请指定 --yes 更新所选实例内的 Oh My Zsh"));
            }
            ("update", Some(target(Some(distro), None)?))
        }
        Action::Configure {
            distro,
            user,
            yes,
            choices,
            ..
        } => {
            let t = target(distro, None)?;
            let selected = if let Some(ids) = &choices.components {
                Selection::parse(ids).map_err(bad)?
            } else {
                Selection::base()
            };
            wslctl_engine::plan(&c, Some(&t.distro), Some(&user)).map_err(bad)?;
            choices.services(&selected, false)?;
            if !args.json {
                choices.warn(&selected);
                eprintln!(
                    "{}",
                    wslctl_windows::i18n::cli().render(&format!(
                        "APT 软件源  {}",
                        choices.source(AptSource::Keep).label()
                    ))
                );
                eprintln!("{}", wslctl_windows::i18n::cli().render(&format!(
                    "将配置 {} 的所选组件 {}，可能重启该实例。选择 Docker 将赋予相当于 root 的权限。",
                    t.distro,
                    selected.csv()))
                )
            }
            if !yes {
                if args.json || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
                    return Err(bad("非交互配置需指定 --yes"));
                }
                eprint!("{}", wslctl_windows::i18n::text("确认配置 [y/N] "));
                answer()?;
            }
            software = choices.software(selected, args.json, AptSource::Keep)?;
            base_user = Some(user);
            ("configure", Some(t))
        }
        Action::Check {
            distro,
            windows_only,
            profile,
            user,
        } => {
            if !windows_only && profile.is_none() {
                return Err(bad("请指定 --windows-only 或 --profile base --user 用户名"));
            }
            wslctl_engine::plan(&c, distro.as_deref(), user.as_deref()).map_err(bad)?;
            base_user = user;
            ("check", Some(target(distro, None)?))
        }
        Action::Resume {
            sources,
            web_download,
            wsl_msi,
            distribution: requested,
            yes,
            allow_git_fallback,
        } => {
            if requested
                .as_deref()
                .is_some_and(|n| !wslctl_storage::valid_distribution(n))
            {
                return Err(bad("请指定 wsl --list --online 返回的 Debian 发行版名称"));
            }
            distribution = requested;
            if web_download {
                runtime_source = wslctl_windows::runtime::Source::Web;
            }
            if let Some(value) = wsl_msi {
                runtime_source =
                    wslctl_windows::runtime::Source::parse(&value).map_err(|e| bad(e.message))?;
            }
            software.fallback = allow_git_fallback;
            software.sources = sources.sources();
            confirm(args.json, yes, None, distribution.as_deref())?;
            ("resume", None)
        }
    };
    software.noninteractive = args.json || !io::stdin().is_terminal();
    let windows = wslctl_windows::runtime::with_options(runtime_source, None, || {
        wslctl_windows::execute_with_distribution(
            &c,
            mode,
            t,
            args.caller_sid.as_deref(),
            base_user.as_deref(),
            software,
            distribution.as_deref(),
        )
    })?;
    Ok(json!({"mode":mode,"stage":if mode=="doctor"{"host"}else{"verify"},"windows":windows}))
}

fn display(v: &Value) {
    if v["mode"] == "set-default" {
        println!("{}", manage::default_summary(&v["management"], i18n::cli()));
        return;
    }
    if let Some(text) = v["management"]["summary"].as_str() {
        println!("{text}");
        return;
    }
    if let Some(path) = v["diagnostics"]["archive"].as_str() {
        println!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!("诊断包已保存到 {path}"))
        );
        return;
    }
    if let Some(data) = v
        .get("management")
        .or_else(|| v.get("recovery").filter(|r| r.is_object()))
    {
        println!("{data:#}");
        return;
    }
    if v["ok"] != true {
        eprintln!(
            "{} [{}]",
            v["error"].as_str().unwrap_or_default(),
            v["errorCode"].as_str().unwrap_or_default()
        );
        return;
    }
    if let Some(checks) = v["network"]["checks"].as_array() {
        println!(
            "{}",
            wslctl_windows::i18n::text("Windows 端可达性，不代表实例内 APT 签名和下载已通过")
        );
        for c in checks {
            println!(
                "{}  {}  {}",
                c["status"].as_str().unwrap_or_default(),
                c["label"].as_str().unwrap_or_default(),
                c["detail"].as_str().unwrap_or_default()
            );
        }
        return;
    }
    if let Some(source) = v["plan"]["aptSource"].as_str() {
        println!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!("APT 软件源  {source}"))
        )
    }
    for settings in [&v["plan"], &v["windows"]] {
        if settings["gitCredentialStore"] == true && v["mode"] == "dry-run" {
            println!(
                "{}",
                i18n::text(
                    "启用 store 后，Git HTTPS 凭据将以明文保存在日常用户目录，实例备份也会包含它们。"
                )
            );
        }
        if let Some(source) = settings["dockerSource"]
            .as_str()
            .or_else(|| settings["downloadSources"]["docker"].as_str())
        {
            println!("Docker Hub  {source}");
        }
        if let Some(url) = settings["giteaUrl"].as_str() {
            println!("Gitea  {url}    SSH  {}", settings["gitea"]["sshPort"]);
            if let Some(hash) = settings["giteaFingerprint"].as_str() {
                println!("TLS SHA-256  {hash}");
            }
            if settings["giteaReachable"] == false {
                println!(
                    "{}",
                    i18n::text(
                        "Windows 未能连接 Gitea 的网页或 SSH 端口，请检查 WSL 网络和防火墙。"
                    )
                );
            }
            if let Some(distro) = settings["distro"].as_str() {
                println!("wslctl-cli.exe gitea initial-password --distro {distro}");
            }
        }
    }
    if v["mode"] == "gitea" {
        return;
    }
    if v.get("windows").is_some() {
        if v["mode"] == "doctor" {
            println!(
                "{}",
                wslctl_windows::i18n::cli().render(&format!("Windows 诊断\n{:#}", v["windows"]))
            )
        } else if v["windows"]["profile"] == "base" {
            println!(
                "{}",
                wslctl_windows::i18n::cli().render(&format!(
                    "已通过所选组件检查。{}",
                    v["windows"]["components"]
                ))
            )
        } else {
            println!("{}", wslctl_windows::i18n::text("已完成请求。"))
        }
        if let Some(name) = v["windows"]["distro"].as_str() {
            println!("{}", wslctl_windows::i18n::cli().render(&format!(
                "实例 {name}    ·    核验命令 wslctl-cli.exe check --windows-only --distro {name}"
            )));
        }
        return;
    }
    if let Some(ids) = v["plan"].get("components") {
        println!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!("所选组件 {ids}"))
        )
    }
    if v["mode"] == "list" {
        println!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!("可选组件 {}", Selection::full().csv()))
        )
    }
    let group = if v["mode"] == "list" {
        &v["catalogs"]
    } else {
        &v["plan"]
    };
    if let Some(name) = group["distro"].as_str() {
        println!(
            "{}",
            wslctl_windows::i18n::cli().render(&format!(
                "安装预览 · {name} · WSL 2 · x64（再次使用此名称请指定 --distro {name}）"
            ))
        );
        if let Some(source) = group["distribution"].as_str() {
            println!(
                "{}",
                wslctl_windows::i18n::cli()
                    .render(&format!("发行版  {source}（安装时核对微软在线列表）"))
            );
        }
        if let Some(p) = group["installLocation"].as_str() {
            println!(
                "{}",
                wslctl_windows::i18n::cli().render(&format!("目标目录  {p}"))
            )
        }
        if group.get("base").is_some() {
            println!(
                "{}",
                wslctl_windows::i18n::cli().render(&format!(
                    "日常用户  {}",
                    group["user"].as_str().unwrap_or("待确认")
                ))
            )
        }
    }
    for key in ["windows", "base"] {
        if let Some(items) = group[key]
            .as_array()
            .or_else(|| group[key]["items"].as_array())
        {
            for item in items {
                println!(
                    "{:<12} {}",
                    item["id"].as_str().unwrap_or_default(),
                    item["title"].as_str().unwrap_or_default()
                )
            }
        }
    }
    if let Some(notes) = group["notices"].as_array() {
        for note in notes {
            println!("• {}", note.as_str().unwrap_or_default())
        }
    }
}

pub fn graphical() -> ExitCode {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let mut args = std::env::args_os().skip(1);
        let first = args.next();
        if first.as_deref().is_some_and(|s| s == "--start-instance") {
            return if let Some(t) = args.next().and_then(|s| s.into_string().ok())
                && args.next().is_none()
                && wslctl_windows::library::login(&t).is_ok()
            {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        if first.is_none()
            || first.as_deref().is_some_and(|s| {
                matches!(
                    s.to_str(),
                    Some(
                        "--wizard-login"
                            | "--wizard-admin"
                            | "--wizard-manager"
                            | "--wizard-platform"
                            | "--wizard-update"
                    )
                )
            })
        {
            return gui::open(
                first.as_deref().and_then(|v| v.to_str()),
                args.next().and_then(|v| v.into_string().ok()),
            );
        }
        if !std::env::args_os().any(|arg| arg == "--caller-sid") {
            wslctl_windows::wizard::attach_parent();
        }
    }
    command_line()
}

pub fn command_line() -> ExitCode {
    language::select();
    let machine = std::env::args_os().any(|arg| arg == "--json");
    packages::connect(machine);
    let mut managed_install = false;
    let parsed = match Args::try_parse() {
        Ok(a) => {
            managed_install = matches!(a.action, Action::Install { .. } | Action::Resume { .. });
            request(a)
        }
        Err(e) if e.use_stderr() && machine => Err(bad("参数错误，请查看 wslctl-cli --help")),
        Err(e) => language::exit(e),
    };
    let (code, mut receipt) = match parsed {
        Ok(mut v) if v["mode"] == "uninstall" && v["management"]["failed"] == true => {
            let interrupted = v["management"]["interrupted"] == true;
            v["errorCode"] = json!(if interrupted {
                "uninstall.interrupted"
            } else {
                "uninstall.partial"
            });
            v["error"] = json!("批量卸载已停止，请查看逐项结果并刷新列表");
            (if interrupted { 130 } else { 1 }, v)
        }
        Ok(mut v) if v["management"]["interrupted"] == true => {
            v["errorCode"] = json!("backup.interrupted");
            v["error"] = json!("已中断，请检查各实例备份结果");
            (130, v)
        }
        Ok(mut v) if v["mode"] == "network" && v["management"]["failed"] == true => {
            let error = if v["stage"] == "verify-nat" {
                wslctl_windows::nat::NOT_NAT
            } else {
                wslctl_windows::nat::BLOCKED
            };
            v["errorCode"] = json!(error.reason);
            v["error"] = json!(error.message);
            (error.code, v)
        }
        Ok(mut v) if v["management"]["failed"] == true => {
            v["errorCode"] = json!("backup.partial");
            v["error"] = json!("部分或全部实例备份失败，请检查逐项结果");
            (1, v)
        }
        Ok(mut v)
            if v["windows"]["deferredComponents"]
                .as_array()
                .is_some_and(|l| !l.is_empty()) =>
        {
            v["errorCode"] = json!(if v["windows"]["gitPending"] == true
                && v["windows"]["deferredComponents"]
                    .as_array()
                    .is_some_and(|l| l.len() == 1)
            {
                "base.git"
            } else {
                "base.partial"
            });
            v["error"] = json!(format!(
                "部分完成，待补装 {}。请到软件管理补装。",
                v["windows"]["deferredComponents"]
            ));
            (4, v)
        }
        Ok(mut v) if v["windows"]["gitPending"] == true => {
            v["errorCode"] = json!("base.git");
            v["error"] =
                json!("其他组件检查通过，Git 待补装。请使用 configure --components git 补装");
            (4, v)
        }
        Ok(v) => (0, v),
        Err(e) => {
            let recovery = match e.reason {
                "instance.set-default" => "instances --json",
                "network.mode-required" | "network.nat-required" => "network show --json",
                code if code.starts_with("ssh.") => "ssh-keys",
                code if code.starts_with("accounts.") => "accounts list",
                _ if e.code == 3 => "resume --yes",
                _ if e.code == 2 => "--help",
                "library.runtime-missing" | "library.runtime-update" | "library.prepare" => {
                    "prepare-wsl --dry-run"
                }
                "windows.wsl-update" | "windows.wsl-bootstrap" if managed_install => {
                    "recovery status --json"
                }
                "windows.wsl-update" => "prepare-wsl --update --web-download --dry-run",
                "library.update-required" | "windows.wsl-bootstrap" => {
                    "prepare-wsl --update --dry-run"
                }
                r if r.starts_with("windows.wsl-online-") => "doctor --network",
                r if r.starts_with("state.") => "recovery status --json",
                _ => "doctor",
            };
            (
                e.code,
                json!({"mode":"error","stage":e.stage,"errorCode":e.reason,"error":e.message,"recovery":recovery}),
            )
        }
    };
    if code != 0
        && let Some(cause) = wslctl_windows::network::last_failure()
    {
        receipt["network"] = cause;
    }
    receipt["ok"] = json!(code == 0);
    receipt["code"] = json!(code);
    receipt["rebootRequired"] = json!(
        code == 3
            || receipt["errorCode"] == "library.restart"
            || receipt["management"]["restartRequired"] == true
    );
    language::localize_messages(&mut receipt);
    if machine {
        packages::attach_failure(&mut receipt);
        println!("{receipt}")
    } else {
        packages::report(&receipt["windows"]);
        display(&receipt)
    }
    ExitCode::from(code)
}
