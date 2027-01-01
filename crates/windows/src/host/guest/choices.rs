//! A choice is specific to the last authoritative guest receipt. Never use
//! progress text or package output to authorize offline installation or skips.
use super::*;
use std::io::IsTerminal;
use wslctl_engine::SOFTWARE;

fn label(id: &str) -> &'static str {
    SOFTWARE
        .iter()
        .find(|o| o.id == id)
        .map_or("组件", |o| o.name)
}
fn explain(issue: &ComponentIssue) -> &'static str {
    match issue.reason.as_str() {
        "apt-removal" => {
            "完整升级需要移除已安装的软件包，已在模拟阶段停止。可暂缓升级并继续核验其他组件。工具不会自动删除软件包。"
        }
        "apt-missing" => "当前 APT 软件源缺少兼容版本，已核对包管理器状态。",
        "apt-network" => "APT 连接失败。请检查 Debian 网络和软件源。",
        "apt-timeout" => "APT 软件包下载超时。",
        "apt-mirror" => "APT 软件包下载失败，请检查镜像同步情况。",
        "apt-cache" | "builtin" | "cache" => "离线安装失败。可以重试或改用在线安装。",
        "stalled" => "连续 100 秒没有收到下载数据。",
        "network" => "在线下载失败，请检查代理和下载源。",
        "switch" => "您已请求切换到内置版本。",
        "install" => "安装未完成，已停止本次尝试。",
        "baseline" => "官方版本信息暂不可用。是否使用随包版本？仍需通过所选镜像下载。",
        "no-git" => "Git 已暂缓。是否安装内置 Oh My Zsh 并关闭 Git 插件？",
        _ => "该组件尚未安装。",
    }
}
fn unavailable(issue: &ComponentIssue) -> Failure {
    let code = match (issue.id.as_str(), issue.reason.as_str()) {
        ("git", _) => "base.git",
        ("fnm", "network") => "base.fnm.network",
        ("fnm", "stalled") => "base.fnm.stalled",
        ("fnm", "builtin" | "cache") => "base.fnm.builtin",
        (_, "apt-removal") => "base.apt.removal-required",
        (_, "apt-missing") => "base.apt.missing",
        (_, "apt-network") => "base.apt.network",
        (_, "apt-timeout") => "base.apt.timeout",
        (_, "apt-mirror") => "base.apt.mirror",
        ("node", _) => "base.node.install",
        ("pnpm", _) => "base.pnpm.install",
        _ => "base.component-pending",
    };
    error("guest", code, explain(issue))
}
fn select(issue: &ComponentIssue, sw: &Software, reason: &str, skip: bool) -> Result<&'static str> {
    if issue.reason == "switch" && SWITCH_CONFIRMED.replace(false) {
        return Ok("builtin");
    }
    if sw.fallback && issue.id == "git" && issue.reason == "apt-missing" && skip && !issue.offline {
        return Ok("skip");
    }
    if progress::active() {
        return crate::choose_software(issue, reason, skip);
    }
    if sw.noninteractive || !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(unavailable(issue));
    }
    eprintln!(
        "{}  {}",
        crate::i18n::text(label(&issue.id)),
        crate::i18n::cli().render(reason)
    );
    let line = || -> Result<String> {
        let mut s = String::new();
        io::stdin()
            .read_line(&mut s)
            .map_err(|_| unavailable(issue))?;
        Ok(s.trim().to_ascii_lowercase())
    };
    if issue.offline {
        eprint!(
            "{}",
            crate::i18n::text("是否采用建议的备用来源？[y] 同意 / 其他键查看其他操作  ")
        );
        if line()? == "y" {
            return Ok("builtin");
        }
    }
    eprint!(
        "{}",
        crate::i18n::cli().render(&format!(
            "[r] 重试 / [o] 在线重试 / {}其他键暂停  ",
            if skip { "[s] 跳过并继续 / " } else { "" }
        ))
    );
    match line()?.as_str() {
        "r" => Ok("retry"),
        "o" => Ok("online"),
        "s" if skip => Ok("skip"),
        _ => Err(Failure {
            stage: "guest",
            reason: "windows.cancelled",
            message: "已暂停，保留当前软件配置进度。",
            code: 130,
        }),
    }
}

pub(super) fn apply(
    sw: &mut Software,
    previous: Option<&Software>,
    issue: &ComponentIssue,
    c: &Catalog,
    auto_defer: &mut std::collections::BTreeSet<String>,
) -> Result<bool> {
    // A recoverable APT cache is independent of the Windows executable.
    let mut offered = issue.clone();
    if !crate::offline::available()
        && issue.apt_issue().is_none()
        && matches!(issue.id.as_str(), "fnm" | "ohmyzsh")
    {
        offered.offline = false;
    }
    let issue = &offered;
    let id = issue.id.as_str();
    let apt = issue.apt_issue().is_some();
    let index = SOFTWARE
        .iter()
        .position(|o| o.id == id)
        .ok_or_else(failure)?;
    let mut next = sw.clone();
    next.deferred.insert(id.into());
    next.deferred_reasons
        .insert(id.into(), issue.reason.clone());
    next.pending |= id == "git";
    let missing = next.missing();
    let skip = previous.is_none_or(|old| {
        let prior_missing = old.missing();
        missing
            .iter()
            .all(|i| !old.selection.has(i) || prior_missing.contains(i))
    });
    let mut reason = explain(issue).to_owned();
    if apt && let Some(attempt) = sw.apt_attempts.get(id) {
        let target = if let Some(name) = &attempt.failed_package {
            format!("失败软件包 {name}")
        } else if !attempt.targets.is_empty() {
            format!(
                "目标软件包 {}，具体失败包未确认",
                attempt.targets.join(", ")
            )
        } else {
            "具体失败包未确认".into()
        };
        reason = format!("{target}\n{reason}");
    }
    if issue.offline && issue.reason != "baseline" {
        if apt {
            reason.push_str(" 本地 APT 包及全部依赖已通过校验。");
        } else if matches!(id, "fnm" | "ohmyzsh") {
            let version = c
                .base
                .items
                .iter()
                .find_map(|i| i.versions.get(id))
                .ok_or_else(failure)?;
            let version = if id == "ohmyzsh" {
                version.get(..10).unwrap_or(version)
            } else {
                version
            };
            reason.push_str(&format!(" 可使用内置版 {version}。"));
        } else {
            reason.push_str(" 检测到可用的本地缓存。");
        }
    }
    let others = missing
        .difference(&sw.missing())
        .filter(|i| i.as_str() != id)
        .map(|i| label(i))
        .collect::<Vec<_>>();
    if skip && !others.is_empty() {
        reason.push_str(&format!(" 跳过将一并暂缓 {}。", others.join("、")));
    } else if !skip {
        reason.push_str(" 已登记的组件不可直接跳过。");
    }
    // Only this invocation can reuse an explicit skip for the same class of
    // acquisition failure. Re-evaluate the receipt and dependency guard first.
    let eligible = skip && issue.auto_deferrable();
    let action = if eligible && auto_defer.contains(&issue.reason) {
        "skip"
    } else {
        match select(issue, sw, &reason, skip)? {
            "skip-similar" if eligible => {
                auto_defer.insert(issue.reason.clone());
                "skip"
            }
            choice => choice,
        }
    };
    let restore = apt && (action == "online" || action == "retry" && issue.reason != "apt-cache");
    let step = match action {
        "builtin" if issue.offline => {
            if apt {
                sw.cached_packages.insert(id.into());
            } else if issue.reason == "baseline" {
                sw.baseline.insert(id.into());
            } else {
                sw.offline.insert(id.into());
                if id == "fnm" {
                    sw.sources.fnm = Some("builtin".into())
                }
            }
            "component.offline"
        }
        "skip" if skip => {
            *sw = next;
            if apt
                && let Some(event) = progress::apt_event("apt-deferred", &issue.packages.join(","))
            {
                progress::send(event);
            }
            if id == "git" {
                progress::send(Event::Stage("Git 待补装"))
            }
            "component.defer"
        }
        "online" => {
            sw.offline.remove(id);
            sw.cached_packages.remove(id);
            sw.baseline.remove(id);
            if !apt {
                match id {
                    "fnm" => sw.sources.fnm = Some("github".into()),
                    "ohmyzsh" => sw.sources.ohmyzsh = Some("github".into()),
                    "node" if sw.sources.node.as_deref() == Some("builtin") => {
                        sw.sources.node = Some("official".into())
                    }
                    "pnpm" if sw.sources.pnpm.as_deref() == Some("builtin") => {
                        sw.sources.pnpm = Some("official".into())
                    }
                    _ => {}
                }
            }
            "component.retry"
        }
        "retry" => "component.retry",
        _ => return Err(unavailable(issue)),
    };
    mark(step, Some((index + 1) as u64));
    Ok(restore)
}

pub(super) fn results(sw: &Software) -> Value {
    let missing = sw.missing();
    let mut rows = Vec::new();
    for id in sw.selection.ids() {
        let state = if !missing.contains(id) {
            "verified"
        } else if sw.deferred.contains(id) || id == "git" && sw.pending {
            "deferred"
        } else {
            "blocked"
        };
        let offline = sw.offline.contains(id)
            || sw.cached_packages.contains(id)
            || id == "fnm" && sw.sources.fnm.as_deref() == Some("builtin")
            || id == "node" && sw.sources.node.as_deref() == Some("builtin")
            || id == "pnpm" && sw.sources.pnpm.as_deref() == Some("builtin")
            || id == "ohmyzsh"
                && sw
                    .ohmyzsh
                    .as_deref()
                    .is_some_and(|s| s.starts_with("builtin:"));
        rows.push(
            json!({"id":id,"status":state,"offline":offline && state=="verified",
            "apt":sw.apt_attempts.get(id),
            "reason":sw.deferred_reasons.get(id),"blockedBy":sw.blocked_by(id)}),
        );
    }
    Value::Array(rows)
}
