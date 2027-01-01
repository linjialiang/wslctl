use super::*;
use wslctl_windows::management::{self, Request};

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
}
#[derive(Subcommand)]
pub(super) enum Command {
    #[command(about = wslctl_windows::i18n::text("列出当前账号的 WSL 实例"))]
    Instances,
    #[command(about = wslctl_windows::i18n::text("将指定实例设为当前账号的 WSL 默认实例"))]
    SetDefault {
        #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
        distro: String,
        #[command(flatten)]
        options: Options,
    },
    #[command(about = wslctl_windows::i18n::text("停止一个发行版，会中断该实例内的进程"))]
    Stop {
        #[arg(long)]
        distro: String,
        #[command(flatten)]
        options: Options,
    },
    #[command(about = wslctl_windows::i18n::text("串行导出选中实例，可重复指定 --distro"))]
    Backup {
        #[arg(long, required = true)]
        distro: Vec<String>,
        #[arg(long)]
        output: String,
        #[command(flatten)]
        options: Options,
    },
    #[command(about = wslctl_windows::i18n::text("扫描备份根目录"))]
    Backups {
        #[arg(long)]
        root: String,
    },
    #[command(about = wslctl_windows::i18n::text("校验单个备份目录"))]
    VerifyBackup {
        #[arg(long)]
        source: String,
    },
    #[command(about = wslctl_windows::i18n::text("恢复为独立实例"))]
    Restore {
        #[arg(long)]
        source: String,
        #[arg(long)]
        distro: String,
        #[arg(long)]
        install_location: String,
        #[command(flatten)]
        options: Options,
    },
    #[command(about = wslctl_windows::i18n::text("清理一个安装目录已丢失的 WSL 注册。先用 --dry-run 核对目标"))]
    CleanupStale {
        #[arg(long)]
        distro: String,
        #[arg(long, help = wslctl_windows::i18n::text("执行时提供预览中的完整注册 GUID，保留花括号"))]
        registration_id: Option<String>,
        #[arg(long, help = wslctl_windows::i18n::text("执行时重复输入完整实例名称"))]
        confirm_name: Option<String>,
        #[arg(long, help = wslctl_windows::i18n::text("永久删除且不生成备份"))]
        no_backup: bool,
        #[arg(long, help = wslctl_windows::i18n::text("确认允许永久注销普通外部发行版"))]
        allow_external: bool,
        #[arg(long, help = wslctl_windows::i18n::text("清理默认实例时指定保留的普通实例作为新默认项"))]
        new_default: Option<String>,
        #[command(flatten)]
        options: Options,
    },
    #[command(about = wslctl_windows::i18n::text("卸载一个或多个发行版。默认需指定备份目录"))]
    Uninstall {
        #[arg(help = wslctl_windows::i18n::text("可重复指定"))]
        #[arg(long, required_unless_present_any = ["all","purge"], conflicts_with_all = ["all","purge"])]
        distro: Vec<String>,
        #[arg(help = wslctl_windows::i18n::text("选中当前账号全部可卸载发行版，保留受保护和身份异常项"))]
        #[arg(long)]
        all: bool,
        #[arg(help = wslctl_windows::i18n::text("全部注销当前用户实例（含应用内部实例），卸载 WSL 并禁用两项系统功能"))]
        #[arg(long, conflicts_with_all=["all","new_default","allow_external"])]
        purge: bool,
        #[arg(help = wslctl_windows::i18n::text("确认删除应用内部实例并影响所有 Windows 用户"))]
        #[arg(long, requires = "purge", conflicts_with_all=["distro","all"])]
        confirm_platform: bool,
        #[arg(
            long,
            required_unless_present = "no_backup",
            conflicts_with = "no_backup"
        )]
        backup_dir: Option<String>,
        #[arg(help = wslctl_windows::i18n::text("永久删除且不生成备份"))]
        #[arg(long)]
        no_backup: bool,
        #[arg(help = wslctl_windows::i18n::text("逐一重复实际目标名称，使用 --all 时也必须逐一指定"))]
        #[arg(long)]
        confirm_name: Vec<String>,
        #[arg(help = wslctl_windows::i18n::text("确认允许永久注销普通外部发行版"))]
        #[arg(long)]
        allow_external: bool,
        #[arg(long)]
        new_default: Option<String>,
        #[command(flatten)]
        options: Options,
    },
}

fn warn_removal(no_backup: bool, allow_external: bool) {
    if no_backup {
        eprintln!(
            "{}",
            wslctl_windows::i18n::text("警告：本次不生成备份，注销后数据将永久丢失。")
        )
    }
    if allow_external {
        eprintln!(
            "{}",
            wslctl_windows::i18n::text("已允许注销外部实例。请确认这些发行版不属于其他应用。")
        )
    }
}

pub(super) fn default_summary(data: &Value, lang: i18n::Language) -> String {
    let target = &data["newDefault"];
    if data["wouldChange"] == false {
        return format!("{}  {target}", lang.render("已是默认实例"));
    }
    let label = if data["changed"] == true {
        "已切换默认实例"
    } else {
        "将切换默认实例"
    };
    format!(
        "{}  {} → {target}",
        lang.render(label),
        data["previousDefault"]
    )
}

pub(super) fn execute(cmd: Command, machine: bool) -> Result<Value> {
    use Command::*;
    let interactive = !machine && io::stdin().is_terminal() && io::stderr().is_terminal();
    let (mode, req, options) = match cmd {
        Stop { distro, options } => ("stop", Request::Stop { name: distro }, Some(options)),
        Instances => ("instances", Request::Instances, None),
        SetDefault { distro, options } => (
            "set-default",
            Request::SetDefault { name: distro },
            Some(options),
        ),
        Backups { root } => ("backups", Request::Backups { root }, None),
        VerifyBackup { source } => ("verify-backup", Request::Verify { source }, None),
        Backup {
            distro,
            output,
            options,
        } => (
            "backup",
            Request::Backup {
                preview: None,
                names: distro,
                root: output,
            },
            Some(options),
        ),
        Restore {
            source,
            distro,
            install_location,
            options,
        } => (
            "restore",
            Request::Restore {
                source,
                name: distro,
                location: install_location,
            },
            Some(options),
        ),
        CleanupStale {
            distro,
            registration_id,
            confirm_name,
            no_backup,
            allow_external,
            new_default,
            options,
        } => {
            if !options.dry_run {
                if !no_backup
                    || registration_id
                        .as_deref()
                        .is_none_or(|id| id.trim().is_empty())
                    || distro.trim().is_empty()
                    || confirm_name.as_deref() != Some(&distro)
                {
                    return Err(bad(
                        "请先用 --dry-run 预览，执行时提供 --registration-id、与实例名一致的 --confirm-name 和 --no-backup",
                    ));
                }
                if !machine {
                    warn_removal(no_backup, allow_external);
                }
            }
            (
                "cleanup-stale",
                Request::CleanupStale {
                    name: distro,
                    registration: registration_id,
                    confirm: confirm_name,
                    no_backup,
                    allow_external,
                    replacement: new_default,
                    expected_origin: None,
                },
                Some(options),
            )
        }
        Uninstall {
            distro,
            all,
            purge,
            confirm_platform,
            backup_dir,
            no_backup,
            mut confirm_name,
            allow_external,
            new_default,
            options,
        } => {
            if confirm_platform && !purge {
                return Err(bad("--confirm-platform 只能配合 --purge 使用"));
            }
            if !options.dry_run {
                if !machine {
                    warn_removal(no_backup, allow_external);
                }
                if confirm_name.is_empty() && interactive && !options.yes && !all && !purge {
                    for n in &distro {
                        eprint!(
                            "{}",
                            wslctl_windows::i18n::cli()
                                .render(&format!("输入完整实例名称 {n} 确认永久删除 "))
                        );
                        let _ = io::stderr().flush();
                        let mut answer = String::new();
                        io::stdin()
                            .read_line(&mut answer)
                            .map_err(|_| bad("未确认"))?;
                        confirm_name.push(answer.trim_end_matches(['\r', '\n']).into());
                    }
                }
                if purge && !confirm_platform {
                    return Err(bad(
                        "彻底卸载会删除所有已注册实例并影响整机，需指定 --confirm-platform",
                    ));
                }
                if !purge
                    && (confirm_name.is_empty()
                        || (!all
                            && (confirm_name.len() != distro.len()
                                || distro.iter().any(|n| !confirm_name.contains(n)))))
                {
                    return Err(bad("请先预览，再用 --confirm-name 逐一指定要注销的实例名"));
                }
            }
            (
                "uninstall",
                if purge {
                    Request::Purge {
                        root: backup_dir,
                        confirm: confirm_name,
                        platform_ack: confirm_platform,
                    }
                } else {
                    Request::Uninstall {
                        names: distro,
                        all,
                        root: backup_dir,
                        confirm: confirm_name,
                        allow_external,
                        replacement: new_default,
                    }
                },
                Some(options),
            )
        }
    };
    let dry = options.as_ref().is_some_and(|o| o.dry_run);
    let mut bound = None;
    if let Some(o) = options
        && !dry
        && !o.yes
    {
        if !interactive {
            return Err(bad("非交互操作需要 --yes"));
        }
        match &req {
            Request::SetDefault { .. } => {
                // Keep the verified registration and previous default bound across the prompt.
                let mut current = management::execute(Request::Instances, false, None)?;
                bound = Some(serde_json::from_value(current["instances"].take())
                    .map_err(|_| bad("无法核实实例清单"))?);
                let plan = management::execute(req.clone(), true, bound.clone())?;
                eprintln!("{}", default_summary(&plan, i18n::cli()));
            }
            Request::Stop { name } => eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("将停止 {name} 的所有进程，请先保存工作。"))),
            Request::Restore { name, location, .. } => {
                eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("仅导入可信备份。将创建 {name} 到 {location}，首次启动前请隔离重复服务。")))
            }
            Request::Backup { names, root, .. } => {
                eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("将停止 {names:?} 并导出至 {root}，请先停止业务写入。备份包含密钥。")))
            }
            Request::Purge { confirm, root, .. } => eprintln!("{}", wslctl_windows::i18n::cli().render(&format!(
                "全部注销 {confirm:?}，包括应用内部实例。备份目录 {root:?}。卸载运行时并禁用 WSL 和虚拟机平台，影响所有用户。"
            ))),
            Request::CleanupStale { name, replacement, .. } => {
                eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("不备份，永久注销 {name:?}。")));
                if let Some(n) = replacement {
                    eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("新默认实例 {n}")))
                }
            }
            Request::Uninstall {
                confirm,
                root,
                replacement,
                ..
            } => {
                if let Some(dir) = root {
                    eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("先备份至 {dir}，再注销 {confirm:?}。")))
                } else {
                    eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("不备份，永久注销 {confirm:?}。")))
                }
                if let Some(n) = replacement {
                    eprintln!("{}", wslctl_windows::i18n::cli().render(&format!("新默认实例 {n}")))
                }
            }
            _ => unreachable!(),
        }
        eprint!("{}", wslctl_windows::i18n::text("确认 [y/N] "));
        answer()?;
    }
    let result = management::execute(req, dry, bound)?;
    Ok(
        json!({"mode":mode,"stage":if dry{"plan"}else{"management"},"dryRun":dry,"management":result}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use i18n::Language::{Chinese, English};

    #[test]
    fn default_summary_distinguishes_preview_and_result_without_translating_names() {
        let mut data = json!({
            "previousDefault":"已完成", "newDefault":"默认", "wouldChange":true, "changed":false
        });
        assert_eq!(
            default_summary(&data, English),
            r#"Will change the default instance  "已完成" → "默认""#
        );
        data["changed"] = json!(true);
        assert_eq!(
            default_summary(&data, Chinese),
            r#"已切换默认实例  "已完成" → "默认""#
        );
        data["previousDefault"] = json!("默认");
        data["wouldChange"] = json!(false);
        data["changed"] = json!(false);
        assert_eq!(
            default_summary(&data, English),
            r#"Already the default instance  "默认""#
        );
    }
}
