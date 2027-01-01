use super::*;

pub(super) use crate::progress::COMPONENTS;
use journal::{Source, stage_source};
fn component(row: &Row) -> Option<&'static str> {
    let idx = usize::try_from(row.value?).ok()?.checked_sub(1)?;
    COMPONENTS.get(idx).copied()
}
fn stage(row: &Row) -> String {
    match row.step.as_str() {
        "component" | "verify" => format!(
            "{} {}",
            if row.step == "verify" {
                "开始核验"
            } else {
                "开始配置"
            },
            component(row).unwrap_or("未知组件")
        ),
        "done" | "verified" | "detail" => {
            let action = match row.step.as_str() {
                "done" => "已执行",
                "verified" => "组件报告核验完成",
                _ => "当前步骤",
            };
            let label = crate::progress::detail_label(row.detail_id.as_deref().unwrap_or(""));
            format!("{action} {label}")
        }
        "start" => "任务启动，尚未收到步骤记录".into(),
        _ => row.step.clone(),
    }
}
fn outcome(last: &Row) -> &'static str {
    match (last.step.as_str(), last.value) {
        ("finish", Some(0)) if last.error.is_empty() => "已完成",
        ("finish", Some(3)) => "等待重启 Windows",
        ("finish", Some(4)) if last.error == "base.partial" => "部分完成，存在待补装软件",
        ("finish", Some(4)) => "部分完成，Git 待补装",
        ("finish", Some(130)) if last.error == "windows.paused" => "用户已暂停安装",
        ("finish", Some(130)) => "已取消或中断",
        ("finish", _) => "未完成",
        ("handoff", _) => "已交给管理员窗口",
        ("elevated", _) => "管理员进程返回成功",
        _ => "未收到结束事件，运行状态待核实",
    }
}

fn source_label(source: Source) -> &'static str {
    match source {
        Source::WslRelease => "GitHub API · WSL 稳定版元数据",
        Source::WslLocalMsi => "本地 Microsoft WSL x64 MSI",
        Source::WslMsi => "GitHub Releases · Microsoft WSL x64 MSI",
        Source::DebianRelease => {
            "Debian 旧版元数据 · https://deb.debian.org/debian/dists/stable/Release"
        }
        Source::Distributions => "Microsoft 发行版清单",
        Source::DebianImage => "Microsoft 清单中的 Debian x64 镜像",
        Source::WslNative => "WSL 原生下载通道",
        Source::DebianApt => "实例中的 Debian APT 仓库",
        Source::AptKeep => "APT · 保留实例现有源",
        Source::AptUstc => "APT · 中国科学技术大学镜像源",
        Source::AptOfficial => "APT · Debian 官方源",
        Source::AptTuna => "APT · 清华大学镜像源",
        Source::AptAliyun => "APT · 阿里云镜像源",
        Source::AptTencent => "APT · 腾讯云镜像源",
        Source::AptHuawei => "APT · 华为云镜像源",
        Source::OhMyZsh => "Oh My Zsh",
        Source::Fnm => "fnm · Linux x64",
        Source::Node => "Node.js 发行文件",
        Source::Npm => "pnpm 安装包",
    }
}

// Keep only explicit operations. A missing event in a historical or rotated
// log cannot establish that a source file was absent or a backup was made.
fn source_actions(events: &[&Row], last: &Row) -> Value {
    let mut ring = None;
    let mut present = None;
    let mut actions = Vec::new();
    let mut backup = false;
    let mut removed = false;
    let mut committed = false;
    let mut rollback = None;
    for event in events.iter().filter(|row| row.step == "detail") {
        let Some(id) = event.detail_id.as_deref() else {
            continue;
        };
        match id {
            "apt-keyring-pgp" => ring = Some("pgp"),
            "apt-keyring-gpg" => ring = Some("gpg"),
            "apt-default-found" | "apt-default-absent" => {
                present.get_or_insert(id == "apt-default-found");
            }
            "apt-backed-up" => backup = true,
            "apt-default-removed" => removed = true,
            "apt-committed" => committed = true,
            "apt-rollback" if !actions.is_empty() => rollback = Some("restored"),
            _ => continue,
        }
        actions.push(json!({"step":id, "elapsedMs":event.elapsed_ms}));
    }
    if actions.is_empty() {
        return Value::Null;
    }
    if last.error == "base.apt.rollback" {
        rollback = Some("unresolved");
    }
    json!({
        "keyring":ring,"defaultPresentBefore":present,"backupSaved":backup,
        "defaultRemoved":removed,"committed":committed,"rollback":rollback,
        "actions":actions
    })
}

pub(super) fn report(rows: &[Row], source: &str, created: u64, skipped: usize) -> (Value, String) {
    let mut groups = std::collections::BTreeMap::new();
    for r in rows.iter().filter(|r| {
        matches!(
            r.operation.as_str(),
            "stop"
                | "upgrade-agent"
                | "install"
                | "resume"
                | "configure"
                | "update"
                | "check"
                | "repair-guest"
                | "inspect-guest"
                | "prepare-wsl"
                | "install-native"
                | "link"
                | "autostart"
        )
    }) {
        groups
            .entry((r.started_ms, r.run_id.as_deref(), r.operation.as_str()))
            .or_insert_with(Vec::new)
            .push(r);
    }
    let mut operations = Vec::new();
    let mut summary = String::new();
    for ((start, run_id, op), events) in groups.iter().rev() {
        let last = events.last().unwrap();
        let stage_index = events
            .iter()
            .rposition(|r| {
                !matches!(
                    r.step.as_str(),
                    "component.version"
                        | "component.issue"
                        | "network.route"
                        | "component.defer"
                        | "component.retry"
                        | "component.offline"
                        | "attempt"
                        | "attempt.failed"
                        | "runtime.failed"
                        | "wsl.runtime.exit"
                        | "runtime.github"
                        | "update.required"
                        | "update.verified"
                        | "update.duration"
                        | "update.exit"
                        | "task.bound"
                        | "distro.version"
                        | "apt.source"
                        | "waiting"
                        | "download"
                        | "finish"
                        | "handoff"
                        | "elevated"
                        | "passed"
                        | "os.error"
                        | "wsl.online"
                        | "distribution.selected"
                        | "wsl.exit"
                        | "dism.exit"
                        | "msi.exit"
                )
            })
            .unwrap_or(events.len() - 1);
        let step = events[stage_index];
        // The rollback is the last observed event, not the operation that
        // failed. Retain both, unless the rollback itself was unsuccessful.
        let failed_before_restore = if step.detail_id.as_deref() == Some("apt-rollback")
            && last.error.starts_with("base.apt.")
            && last.error != "base.apt.rollback"
        {
            events[..stage_index]
                .iter()
                .rev()
                .find(|r| r.step == "detail")
                .map(|r| stage(r))
        } else {
            None
        };
        let passed = events
            .iter()
            .filter(|r| r.step == "passed")
            .filter_map(|r| component(r))
            .collect::<Vec<_>>();
        let status = outcome(last);
        let terminal = matches!(last.step.as_str(), "finish" | "handoff" | "elevated");
        let progress = events
            .iter()
            .rev()
            .find(|r| r.step != "waiting")
            .unwrap_or(last);
        let gap = if terminal {
            None
        } else {
            created.checked_sub(start.saturating_add(progress.elapsed_ms))
        };
        let ids = |key: &str| {
            let mut list = Vec::new();
            for id in events
                .iter()
                .filter(|r| r.step == key)
                .filter_map(|r| r.detail_id.as_deref())
            {
                if COMPONENTS.contains(&id) && !list.contains(&id) {
                    list.push(id);
                }
            }
            list
        };
        let done = ids("done");
        let verified = ids("verified");
        let task_id = events.iter().find_map(|e| e.task_id.as_ref());
        let source_id = last.source_id.or_else(|| stage_source(&step.step));
        // Legacy journals have neither resource nor attempt IDs. Limit both
        // byte counters and attempt number to the current stage/attempt.
        let current = events[stage_index..].iter().rev();
        let command = current.clone().find_map(|event| {
            matches!(event.step.as_str(), "wsl.exit" | "dism.exit" | "msi.exit")
                .then_some((event.step.as_str(), u32::try_from(event.value?).ok()?))
        });
        let attempt = last.attempt.map(u64::from).or_else(|| {
            current
                .clone()
                .find(|e| e.step == "attempt")
                .and_then(|e| e.value)
        });
        let bytes = last.bytes_received.or_else(|| {
            current
                .take_while(|e| e.step != "attempt")
                .find(|e| e.step == "download")
                .and_then(|e| e.value)
        });
        let mut transfer = last.transfer.map(|issue| {
            let mut v = json!(issue);
            v["retryable"] = issue.retryable().into();
            v["detail"] = issue.message().into();
            v
        });
        if last.error == "windows.transfer" && transfer.is_none() {
            transfer = Some(json!({"causeCode":"unknown","detail":"旧日志没有记录具体传输原因。"}));
        }
        let command_id = match step.step.as_str() {
            "从微软 WSL 查询可安装发行版" => Some("wsl.list.online"),
            "检查 WSL 原生安装能力" => Some("wsl.help"),
            "使用 WSL 下载并安装 Debian" | "通过 WSL 安装所选发行版" => {
                Some("wsl.install")
            }
            "原地关联 WSL 2 虚拟磁盘" => Some("wsl.import.in.place"),
            "查询本机 WSL 版本" | "核对更新后的 WSL 版本" => Some("wsl.version"),
            "通过微软安装 WSL 运行时（不安装发行版）" => {
                Some("wsl.install.runtime")
            }
            "本机 WSL 低于 2.5.9，正在通过微软更新" | "执行 wsl.exe --update 更新平台" => {
                Some("wsl.update")
            }
            "通过 Web 下载更新 WSL" => Some("wsl.update.web"),
            "等待 Windows Installer 安装 WSL" => Some("msi.install"),
            _ => None,
        };
        let runtime = last.runtime.map(|[a, b, c]| format!("{a}.{b}.{c}"));
        let runtime_sources: Vec<_> = events
            .iter()
            .filter_map(|e| match e.step.as_str() {
                "复用本机 WSL 运行时" => Some("installed"),
                "通过微软安装 WSL 运行时（不安装发行版）" => Some("nativeInstall"),
                "本机 WSL 低于 2.5.9，正在通过微软更新" | "执行 wsl.exe --update 更新平台" => {
                    Some("nativeUpdate")
                }
                "通过 Web 下载更新 WSL" => Some("webUpdate"),
                "runtime.github" => Some("githubMsi"),
                "读取本地 WSL x64 MSI" => Some("localMsi"),
                _ => None,
            })
            .collect();
        let failures: Vec<_> = events
            .iter()
            .filter(|e| e.step == "runtime.failed")
            .map(|e| &e.error)
            .collect();
        let required = events.iter().any(|e| e.step == "update.required");
        let update_source = events.iter().rev().find_map(|e| match e.step.as_str() {
            "执行 wsl.exe --update 更新平台" => Some("native"),
            "通过 Web 下载更新 WSL" => Some("web"),
            _ => None,
        });
        let update_metric = |id: &str| {
            events
                .iter()
                .rev()
                .take_while(|e| {
                    !matches!(
                        e.step.as_str(),
                        "执行 wsl.exe --update 更新平台" | "通过 Web 下载更新 WSL"
                    )
                })
                .find(|e| e.step == id)
                .and_then(|e| e.value)
        };
        let update_verified = required.then(|| events.iter().any(|e| e.step == "update.verified"));
        let mut result = json!({
            "nativeRuntimeExit":events.iter().rev().find(|e|e.step=="wsl.runtime.exit").and_then(|e|e.value),
            "runtimeSource":runtime_sources.last(), "runtimeAttempts":runtime_sources, "runtimeFailures":failures,
            "operation":op,"runId":run_id,"taskId":task_id,"startedUnixMs":start,
            "status":status,"lastStage":stage(step),"lastEvent":last.step,
            "detailId":step.detail_id,"failedBeforeRestore":failed_before_restore,
            "commandId":command_id,
            "guestHealth":last.guest_health,
            "aptResult":last.apt_result,
            "lastCommand":command.map(|(name,code)|json!({"event":name,"exitCode":code,"signedExitCode":code as i32,"hexExitCode":format!("0x{code:08X}")})),
            "runtimeVersion":runtime,"distribution":last.distribution,"online":last.online,
            "stageElapsedMs":last.elapsed_ms.saturating_sub(step.elapsed_ms),
            "lastEventUtc":last.timestamp,"lastEventElapsedMs":last.elapsed_ms,"msSinceLastNonWaitingEvent":gap,
            "exitCode":if terminal{last.value}else{None},"errorCode":last.error,
            "completedComponents":done,"reportedVerified":verified,"passed":passed,"ohmyzsh":last.ohmyzsh,
            "sourceId":source_id,"sourceLabel":source_id.map(source_label),
            "aptSource":last.apt_source,
            "distro":last.distro,"attempt":attempt,"maxAttempts":attempt.map(|_|wslctl_download::MAX_ATTEMPTS),
            "transfer":transfer,"lastDownloadBytes":bytes,"totalDownloadBytes":last.bytes_total,
            "lastWaitSeconds":if last.step=="waiting"{last.value}else{None}});
        result["aptSources"] = source_actions(events, last);
        result["componentResults"] = json!(last.software_results);
        result["packageResults"] = crate::progress::package_results(&result["componentResults"]);
        for (key, states) in [
            ("deferredComponents", &["deferred", "blocked"][..]),
            ("blockedComponents", &["blocked"][..]),
        ] {
            result[key] = json!(
                last.software_results
                    .iter()
                    .filter(|r| states.contains(&r.status.as_str()))
                    .map(|r| &r.id)
                    .collect::<Vec<_>>()
            );
        }
        result["softwareEvents"] = json!(
            events
                .iter()
                .filter_map(|r| r.artifact.as_ref())
                .collect::<Vec<_>>()
        );
        result["softwareDecisions"] = json!(
            events
                .iter()
                .filter(|e| matches!(
                    e.step.as_str(),
                    "component.defer" | "component.offline" | "component.retry"
                ))
                .filter_map(|e| {
                    let option = wslctl_engine::SOFTWARE
                        .get(usize::try_from(e.value?).ok()?.checked_sub(1)?)?;
                    Some(json!({"id":option.id,"decision":e.step,"elapsedMs":e.elapsed_ms}))
                })
                .collect::<Vec<_>>()
        );
        if let Some(download) = events.iter().rev().find(|r| r.step == "download") {
            let samples = events
                .iter()
                .rev()
                .skip_while(|e| e.step != "download")
                .take_while(|e| matches!(e.step.as_str(), "download" | "waiting"))
                .filter(|e| e.step == "download")
                .take(2)
                .collect::<Vec<_>>();
            let speed = samples.get(1).and_then(|prev| {
                let delta = download.value?.checked_sub(prev.value?)?;
                delta
                    .saturating_mul(1000)
                    .checked_div(download.elapsed_ms.checked_sub(prev.elapsed_ms)?)
            });
            result["lastDownloadSample"] = json!({"elapsedMs":download.elapsed_ms,"bytes":download.value,"total":download.bytes_total,"bytesPerSecond":speed,"source":download.source_id});
        }
        result["runtimeUpdateRequired"] = json!(required);
        result["runtimeUpdateSource"] = json!(update_source);
        result["runtimeUpdateExitCode"] = json!(update_metric("update.exit"));
        result["runtimeUpdateElapsedMs"] = json!(update_metric("update.duration"));
        result["runtimeUpdateVerified"] = json!(update_verified);
        if operations.is_empty() {
            summary = format!(
                "## 最近一次安装相关操作\n\n- 操作 {op}，{status}\n- 最后记录的步骤为 {}，末条事件为 {}，距操作开始 {} 秒。\n",
                stage(step),
                last.step,
                last.elapsed_ms / 1000
            );
            if let Some(label) = failed_before_restore {
                summary.push_str(&format!("- 恢复原软件源前的失败步骤为 {label}。\n"));
            }
            if let Some(id) = task_id {
                summary.push_str(&format!("- 任务编号 {id}。\n"));
            }
            if let Some(id) = run_id {
                summary.push_str(&format!("- 执行编号 {id}。\n"));
            }
            if let Some(version) = runtime {
                summary.push_str(&format!("- WSL 运行时版本为 {version}。\n"));
            }
            if let Some(query) = last.online {
                let count = query
                    .candidate_count
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "未知".into());
                summary.push_str(&format!(
                    "- 微软 WSL 在线查询用时 {} 毫秒，Debian 候选数量为 {count}。\n",
                    query.elapsed_ms
                ));
            }
            if let Some(name) = &last.distribution {
                summary.push_str(&format!("- 已选择发行版 {name}。\n"));
            }
            if let Some(distro) = &last.distro {
                summary.push_str(&format!(
                    "- Debian {}（{}）。\n",
                    distro.version_id, distro.codename
                ));
            }
            if let Some(id) = source_id {
                summary.push_str(&format!("- 涉及资源为 {}。\n", source_label(id)));
            }
            if let Some(choice) = last.apt_source {
                summary.push_str(&format!("- 选择的 APT 来源为 {}。\n", choice.label()));
            }
            if let Some(apt) = &last.apt_result {
                summary.push_str(&format!(
                    "- {}。最近进度标签仅说明当时的操作。\n",
                    apt.summary()
                ));
            }
            if let Some((event, code)) = command {
                summary.push_str(&format!(
                    "- 本步骤最近的命令结果为 {event} {code}（0x{code:08X}）。\n"
                ));
            }
            if let Some(n) = attempt {
                summary.push_str(&format!("- 最近一次为第 {n} 次尝试。\n"));
            }
            if let Some(n) = bytes {
                summary.push_str(&format!("- 本次尝试已记录接收 {n} 字节。\n"));
            }
            if let Some(issue) = last.transfer {
                summary.push_str(&format!("- {}\n", issue.message()));
                if let Some(code) = issue.http_status {
                    summary.push_str(&format!("- HTTP 状态码 {code}。\n"));
                }
                if let Some(code) = issue.os_code {
                    summary.push_str(&format!("- 系统错误码 {code}。\n"));
                }
            } else if last.error == "windows.transfer" {
                summary.push_str(
                    "- 此版本未记录具体传输原因。没有下载字节事件不能证明未收到元数据。\n",
                );
            }
            if !done.is_empty() {
                summary.push_str(&format!("- 已执行的组件为 {}。\n", done.join(", ")));
            }
            if let Some(ms) = gap {
                summary.push_str(&format!(
                    "- 距上次非等待事件约 {} 秒。没有新事件无法证明程序已卡死。\n",
                    ms / 1000
                ));
            }
            if !last.error.is_empty() {
                summary.push_str(&format!("- {}  {}\n", last.error, hint(&last.error)));
            }
            if !passed.is_empty() {
                summary.push_str(&format!("- 明确通过核验的组件为 {}。\n", passed.join(", ")));
            }
        }
        operations.push(result);
    }
    if operations.is_empty() {
        summary = "未找到安装相关事件。请检查原 Windows 账号、程序版本及日志是否可读。\n".into();
    }
    summary.push_str("\n## 交给 AI 分析\n\n请结合 installation.json 和 installation.log，按 taskId 关联同一任务，按 runId 区分独立执行。旧版按开始时间区分安装、提权交接、重启和续装。列出已确认结果、最后步骤、等待时长和错误码，说明证据不足之处。done 表示组件已执行，verify 表示开始核验，verified 表示来宾已完成核验，passed 只列出回执明确确认的组件。请优先给出只读排查方法，不要直接重复安装、强制结束进程或删除实例。\n\n");
    (
        json!({"schemaVersion":2,"eventSourceVersion":source,"createdUnixMs":created,"skipped":skipped,"operationsNewestFirst":operations}),
        summary,
    )
}
#[test]
fn disk_link_report_keeps_the_wsl_result_without_a_disk_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut j = Journal::new(dir.path(), "link").unwrap();
    j.push("start", None, "");
    j.record(&Event::Stage("原地关联 WSL 2 虚拟磁盘"));
    j.push("wsl.exit", Some(1), "");
    j.push("finish", Some(1), "library.registration");
    let (rows, skipped) = history(dir.path());
    assert_eq!(skipped, 0);
    let (result, _) = report(&rows, VERSION, now(), 0);
    let op = &result["operationsNewestFirst"][0];
    assert_eq!(op["commandId"], "wsl.import.in.place");
    assert_eq!(op["errorCode"], "library.registration");
    assert_eq!(op["lastCommand"]["exitCode"], 1);
}
#[test]
fn wait_is_not_progress_or_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut j = Journal::new(dir.path(), "resume").unwrap();
    j.push("start", None, "");
    j.push("verify", Some(4), "");
    j.push("waiting", Some(600), "");
    let (rows, _) = history(dir.path());
    let (data, _) = report(&rows, VERSION, j.started_ms + 601000, 0);
    let r = &data["operationsNewestFirst"][0];
    assert_eq!(r["lastStage"], "开始核验 git");
    assert!(r["exitCode"].is_null());
    assert_eq!(r["lastWaitSeconds"], 600);
    assert_eq!(r["passed"], json!([]));
    assert_eq!(r["status"], "未收到结束事件，运行状态待核实");
}
#[test]
fn pause_is_distinct_from_authorization_cancellation() {
    let d = tempfile::tempdir().unwrap();
    let mut j = Journal::new(d.path(), "resume").unwrap();
    j.push("finish", Some(130), "windows.paused");
    let (rows, _) = history(d.path());
    let (_, summary) = report(&rows, VERSION, now(), 0);
    assert!(summary.contains("用户已暂停安装"));
}
#[test]
fn successful_receipt_filters_untrusted_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut j = Journal::new(dir.path(), "install").unwrap();
    j.push("start", None, "");
    let (step, code, reason) = super::outcome(
        &mut j,
        &json!({"passed":["apt","git","secret@example.org"],"user":"private-sample"}),
    );
    j.push(step, Some(code.into()), reason);
    let (rows, _) = history(dir.path());
    let (data, summary) = report(&rows, VERSION, now(), 0);
    let r = &data["operationsNewestFirst"][0];
    assert_eq!(r["passed"], json!(["apt", "git"]));
    assert_eq!(r["status"], "已完成");
    assert!(!summary.contains("secret") && !data.to_string().contains("private-sample"));
}

#[test]
fn operation_context_tracks_only_current_attempt_and_survives_rotation() {
    use wslctl_download::{Cause, Transfer};
    let dir = tempfile::tempdir().unwrap();
    let mut log = Journal::new(dir.path(), "install").unwrap();
    log.push("start", None, "");
    log.bind(42);
    log.record(&Event::Stage("下载 Microsoft WSL 安装包"));
    log.record(&Event::Attempt(1));
    log.record(&Event::Download {
        received: 700,
        total: Some(1000),
    });
    log.failed(Transfer {
        attempt: 1,
        ..Transfer::new(Cause::Reset)
    });
    log.record(&Event::Attempt(2));
    for n in 1..650 {
        log.record(&Event::Waiting { seconds: n });
    }
    log.failed(Transfer {
        attempt: 2,
        ..Transfer::http(403)
    });
    log.push("finish", Some(1), "windows.transfer");
    drop(log);
    let (rows, skipped) = history(dir.path());
    assert_eq!(skipped, 0);
    assert!(dir.path().read_dir().unwrap().count() > 1);
    assert!(
        rows.iter()
            .enumerate()
            .all(|(i, r)| r.sequence == Some(i as u64 + 1))
    );
    assert_eq!(rows[0].timestamp.as_deref().unwrap().len(), 24);
    let (data, summary) = report(&rows, VERSION, now(), 0);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["sourceId"], "wslMsi");
    assert_eq!(op["attempt"], 2);
    assert!(op["lastDownloadBytes"].is_null());
    assert!(op["totalDownloadBytes"].is_null());
    assert_eq!(op["transfer"]["httpStatus"], 403);
    assert!(summary.contains("HTTP 403"));
    let mut resumed = Journal::new(dir.path(), "resume").unwrap();
    resumed.bind(42);
    resumed.distro("trixie", "13");
    resumed.apt_source(wslctl_engine::AptSource::Ustc);
    resumed.record(&Event::Detail {
        id: "apt",
        status: "done",
    });
    resumed.record(&Event::Detail {
        id: "git",
        status: "verified",
    });
    resumed.record(&Event::Detail {
        id: "pkg-zsh",
        status: "detail",
    });
    resumed.push("finish", Some(1), "base.zsh");
    drop(resumed);
    let (rows, skipped) = history(dir.path());
    let (data, _) = report(&rows, VERSION, now(), skipped);
    let continuation = &data["operationsNewestFirst"][0];
    assert_eq!(continuation["taskId"], op["taskId"]);
    assert_ne!(continuation["runId"], op["runId"]);
    assert_eq!(continuation["distro"]["codename"], "trixie");
    assert_eq!(continuation["aptSource"], "ustc");
    assert_eq!(continuation["sourceId"], "aptUstc");
    assert_eq!(continuation["completedComponents"], json!(["apt"]));
    assert_eq!(continuation["reportedVerified"], json!(["git"]));
    assert_eq!(continuation["passed"], json!([]));
    assert!(continuation["lastStage"].as_str().unwrap().contains("zsh"));
}
#[test]
fn health_snapshot_uses_only_bounded_fields() {
    let d = tempfile::tempdir().unwrap();
    let mut log = Journal::new(d.path(), "inspect-guest").unwrap();
    log.guest_health = Some(crate::health::Health {
        locked: Some(true),
        audit_clean: false,
        audit_exit: 0,
        check_exit: 100,
        ca_installed: true,
        ca_package_state: Some(crate::health::PackageState::Installed),
        ca_installed_version: Some(
            crate::health::CaVersion::try_from("20250419".to_string()).unwrap(),
        ),
        ca_candidate_version: None,
        ca_bundle_present: Some(true),
        repair_exit: None,
        recheck_passed: None,
        source_matches: Some(true),
        free_kib: Some(4100),
        free_inodes: Some(50),
        host_free_bytes: 500,
        account_bound: false,
        account_conflict: true,
        simulation_exit: None,
    });
    log.push("finish", Some(0), "");
    let (rows, _) = history(d.path());
    let (status, _) = report(&rows, VERSION, now(), 0);
    let mut info = status["operationsNewestFirst"][0]["guestHealth"].clone();
    assert_eq!(info["freeKiB"], 4100);
    assert_eq!(info["caInstalledVersion"], "20250419");
    assert_eq!(info["caPackageState"], "installed");
    let mut legacy = info.clone();
    legacy.as_object_mut().unwrap().remove("caPackageState");
    assert!(
        serde_json::from_value::<crate::health::Health>(legacy)
            .unwrap()
            .ca_package_state
            .is_none()
    );
    let mut unknown = info.clone();
    unknown["caPackageState"] = json!("untrusted text");
    assert!(serde_json::from_value::<crate::health::Health>(unknown).is_err());
    assert_eq!(info["caBundlePresent"], true);
    let mut hostile = info.clone();
    hostile["caCandidateVersion"] = json!("secret.example");
    assert!(serde_json::from_value::<crate::health::Health>(hostile).is_err());
    assert_eq!(info["locked"], true);
    assert_eq!(info["accountConflict"], true);
    info["raw"] = json!("must not be accepted");
    assert!(serde_json::from_value::<crate::health::Health>(info).is_err());
}
#[test]
fn apt_result_is_distinct_from_last_progress_and_wsl_exit() {
    use wslctl_protocol::{AptOperation, AptResult, AptStage};
    let d = tempfile::tempdir().unwrap();
    let mut log = Journal::new(d.path(), "resume").unwrap();
    log.record(&Event::Detail {
        id: "pkg-ca-certificates",
        status: "detail",
    });
    log.push("wsl.exit", Some(1), "");
    log.apt_result = Some(AptResult {
        frontend: wslctl_protocol::AptFrontend::Apt,
        phase: Some(wslctl_protocol::AptPhase::Apply),
        cause: Some(wslctl_protocol::AptCause::PostInstall),
        script_exit_code: Some(2),
        script_failure: None,
        operation: AptOperation::Install,
        stage: AptStage::Configure,
        exit_code: Some(100),
        dpkg_exit_code: Some(1),
        elapsed_ms: 9104,
        failed_package: None,
        retries_allowed: 2,
        output_truncated: false,
    });
    log.push("finish", Some(1), "base.apt.configure");
    let (rows, _) = history(d.path());
    let (status, summary) = report(&rows, VERSION, now(), 0);
    let op = &status["operationsNewestFirst"][0];
    assert_eq!(op["aptResult"]["exitCode"], 100);
    assert_eq!(op["aptResult"]["dpkgExitCode"], 1);
    assert_eq!(op["detailId"], "pkg-ca-certificates");
    assert!(op["aptResult"]["failedPackage"].is_null());
    assert_eq!(op["aptResult"]["cause"], "post-install");
    assert_eq!(op["aptResult"]["scriptExitCode"], 2);
    assert!(op["aptResult"]["scriptFailure"].is_null());
    assert!(summary.contains("失败包 未确认"));
    assert!(summary.contains("安装后脚本"));
}
#[test]
fn ca_upgrade_failure_reports_only_the_confirmed_symptom() {
    let d = tempfile::tempdir().unwrap();
    let mut log = Journal::new(d.path(), "install").unwrap();
    log.apt_result = Some(
        serde_json::from_value(json!({
            "frontend":"apt", "operation":"dist-upgrade", "phase":"apply",
            "stage":"package-error", "failedPackage":"ca-certificates",
            "exitCode":100, "dpkgExitCode":1, "scriptExitCode":1,
            "cause":"post-install", "scriptFailure":"stdout",
            "elapsedMs":18012, "retriesAllowed":0, "outputTruncated":false
        }))
        .unwrap(),
    );
    log.push("finish", Some(1), "base.apt.configure");
    let (rows, _) = history(d.path());
    let (status, summary) = report(&rows, VERSION, now(), 0);
    let result = &status["operationsNewestFirst"][0]["aptResult"];
    assert_eq!(result["scriptFailure"], "stdout");
    assert_eq!(result["failedPackage"], "ca-certificates");
    assert!(summary.contains("标准输出写入失败"));
}
#[test]
fn selected_apt_source_is_separate_from_current_resource() {
    use wslctl_engine::AptSource;
    for (source, id) in [
        (AptSource::Keep, "aptKeep"),
        (AptSource::Ustc, "aptUstc"),
        (AptSource::Official, "aptOfficial"),
    ] {
        let d = tempfile::tempdir().unwrap();
        let mut log = Journal::new(d.path(), "resume").unwrap();
        log.apt_source(source);
        log.record(&Event::Detail {
            id: "apt-security",
            status: "detail",
        });
        log.record(&Event::Waiting { seconds: 30 });
        let (rows, _) = history(d.path());
        let (status, _) = report(&rows, VERSION, now(), 0);
        let op = &status["operationsNewestFirst"][0];
        assert_eq!(op["sourceId"], id);
        assert_eq!(op["detailId"], "apt-security");
        log.record(&Event::Detail {
            id: "omz-github",
            status: "detail",
        });
        log.push("wsl.exit", Some(71), "");
        log.push("finish", Some(1), "base.zsh");
        let (rows, _) = history(d.path());
        let (status, summary) = report(&rows, VERSION, now(), 0);
        let op = &status["operationsNewestFirst"][0];
        assert_eq!(op["sourceId"], "ohMyZsh");
        assert_eq!(op["aptSource"], source.id());
        assert_eq!(op["lastCommand"]["exitCode"], 71);
        assert!(summary.contains("wsl.exit 71"));
    }
}
#[test]
fn legacy_debian_release_does_not_inherit_msi_bytes() {
    let rows=[
        ("下载 Microsoft WSL 安装包",0,None,""),
        ("attempt",1,Some(1),""),
        ("download",2000,Some(500000),""),
        ("查询 Debian 稳定版代号",6000,None,""),
        ("attempt",6001,Some(1),""),
        ("attempt",22010,Some(2),""),
        ("attempt",39010,Some(3),""),
        ("finish",55023,Some(1),"windows.transfer")
    ].map(|(step,elapsed,value,error)|serde_json::from_value::<Row>(json!({"started_ms":100,"elapsed_ms":elapsed,"operation":"install","step":step,"value":value,"error":error})).unwrap());
    let (data, summary) = report(&rows, "3.0.0-alpha.17", 60000, 0);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["lastStage"], "查询 Debian 稳定版代号");
    assert_eq!(op["stageElapsedMs"], 49023);
    assert_eq!(op["attempt"], 3);
    assert!(op["lastDownloadBytes"].is_null());
    assert_eq!(op["sourceId"], "debianRelease");
    assert_eq!(op["transfer"]["causeCode"], "unknown");
    assert!(summary.contains("stable/Release") && summary.contains("未记录具体传输原因"));
}
#[test]
fn reject_untrusted_new_fields_even_for_a_known_step() {
    let d = tempfile::tempdir().unwrap();
    let mut log = Journal::new(d.path(), "install").unwrap();
    log.distro("private", "private");
    log.record(&Event::Detail {
        id: "private",
        status: "detail",
    });
    drop(log);
    let mut rows = Vec::new();
    for field in [
        "distribution",
        "online",
        "runtime",
        "timestamp",
        "run_id",
        "task_id",
        "detail_id",
        "source_id",
        "apt_source",
        "transfer",
        "level",
        "distro",
    ] {
        let mut r = json!({"started_ms":10,"elapsed_ms":0,"operation":"install","step":"detail","value":null,"error":""});
        r[field] = "private".into();
        rows.push(r.to_string());
    }
    fs::write(d.path().join("untrusted.jsonl"), rows.join("\n")).unwrap();
    let (checked, skipped) = history(d.path());
    assert_eq!(skipped, rows.len());
    assert_eq!(checked.len(), 1);
    assert!(!serde_json::to_string(&checked).unwrap().contains("private"));
}

#[test]
fn restored_sources_do_not_hide_original_repository_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = Journal::new(dir.path(), "install").unwrap();
    for id in ["apt-main", "apt-security", "apt-rollback"] {
        log.record(&Event::Detail {
            id,
            status: "detail",
        });
    }
    log.push("finish", Some(1), "base.apt.network");
    let (rows, skipped) = history(dir.path());
    let (data, summary) = report(&rows, VERSION, now(), skipped);
    let op = &data["operationsNewestFirst"][0];
    assert!(op["aptSources"].is_null());
    assert_eq!(op["detailId"], "apt-rollback");
    assert!(
        op["failedBeforeRestore"]
            .as_str()
            .unwrap()
            .contains("安全仓库")
    );
    assert!(summary.contains("安全仓库"));
}

#[test]
fn source_transaction_receipts_distinguish_removal_rollback_and_success() {
    for (end, reason, expected) in [
        ("apt-committed", "", Value::Null),
        ("apt-rollback", "base.apt.network", json!("restored")),
        ("apt-security", "base.apt.rollback", json!("unresolved")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Journal::new(dir.path(), "resume").unwrap();
        for id in [
            "apt-keyring-pgp",
            "apt-default-found",
            "apt-backed-up",
            "apt-default-removed",
            "apt-security",
            end,
        ] {
            log.record(&Event::Detail {
                id,
                status: "detail",
            });
        }
        if reason.is_empty() {
            // Resume after a successful switch must not erase its original state.
            log.record(&Event::Detail {
                id: "apt-default-absent",
                status: "detail",
            });
        }
        log.push("finish", Some(u64::from(!reason.is_empty())), reason);
        let (rows, skipped) = history(dir.path());
        assert_eq!(skipped, 0);
        let (data, _) = report(&rows, VERSION, now(), skipped);
        let op = &data["operationsNewestFirst"][0];
        let state = &op["aptSources"];
        assert_eq!(state["keyring"], "pgp");
        assert_eq!(state["defaultPresentBefore"], true);
        assert_eq!(state["backupSaved"], true);
        assert_eq!(state["defaultRemoved"], true);
        assert_eq!(state["committed"], reason.is_empty());
        assert_eq!(state["rollback"], expected);
        assert_eq!(state["actions"][3]["step"], "apt-default-removed");
        if end == "apt-rollback" {
            assert!(
                op["failedBeforeRestore"]
                    .as_str()
                    .unwrap()
                    .contains("安全仓库")
            );
        }
    }
}

#[test]
fn post_boot_update_attempt_is_visible_after_online_lookup() {
    let d = tempfile::tempdir().unwrap();
    let mut j = Journal::new(d.path(), "prepare-wsl").unwrap();
    j.push("update.required", None, "");
    j.record(&Event::Stage("执行 wsl.exe --update 更新平台"));
    j.push("update.duration", Some(1800), "");
    j.push("update.exit", Some(1), "");
    j.push("runtime.failed", None, "windows.wsl-update");
    j.record(&Event::Stage("通过 Web 下载更新 WSL"));
    j.push("update.duration", Some(8000), "");
    j.push("update.exit", Some(0), "");
    j.record(&Event::Stage("核对更新后的 WSL 版本"));
    j.runtime = Some([3, 0, 5]);
    j.push("update.verified", None, "");
    j.record(&Event::Stage("从微软 WSL 查询可安装发行版"));
    j.push("finish", Some(0), "");
    let (rows, skipped) = history(d.path());
    assert_eq!(skipped, 0);
    let (data, _) = report(&rows, VERSION, now(), skipped);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["runtimeUpdateRequired"], true);
    assert_eq!(op["runtimeUpdateVerified"], true);
    assert_eq!(op["runtimeUpdateSource"], "web");
    assert_eq!(op["runtimeUpdateElapsedMs"], 8000);
    assert_eq!(op["runtimeUpdateExitCode"], 0);
    assert_eq!(op["runtimeFailures"], json!(["windows.wsl-update"]));
    assert_eq!(op["runtimeAttempts"], json!(["nativeUpdate", "webUpdate"]));
    assert_eq!(op["commandId"], "wsl.list.online");
}

#[test]
fn runtime_fallback_remains_visible_after_success() {
    let d = tempfile::tempdir().unwrap();
    let mut j = Journal::new(d.path(), "install").unwrap();
    j.record(&Event::Stage("通过微软安装 WSL 运行时（不安装发行版）"));
    j.push("wsl.exit", Some(1), "");
    j.push("wsl.runtime.exit", Some(1), "");
    j.push("runtime.failed", None, "windows.wsl-native");
    j.record(&Event::Stage("等待选择 WSL 安装方式"));
    j.record(&Event::Stage("读取本地 WSL x64 MSI"));
    j.record(&Event::Stage("核对 WSL x64 MSI 大小与 SHA-256"));
    j.record(&Event::Stage("等待 Windows Installer 安装 WSL"));
    j.push("msi.exit", Some(0), "");
    j.push("finish", Some(0), "");
    let (rows, skipped) = history(d.path());
    assert_eq!(skipped, 0);
    let (data, _) = report(&rows, VERSION, now(), skipped);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["nativeRuntimeExit"], 1);
    assert_eq!(op["runtimeSource"], "localMsi");
    assert_eq!(op["runtimeAttempts"], json!(["nativeInstall", "localMsi"]));
    assert_eq!(op["runtimeFailures"], json!(["windows.wsl-native"]));
    assert_eq!(op["commandId"], "msi.install");
    assert_eq!(op["status"], "已完成");
}

#[test]
fn online_lookup_is_distinct_from_install_and_legacy_help() {
    let d = tempfile::tempdir().unwrap();
    let mut j = Journal::new(d.path(), "resume").unwrap();
    j.runtime = Some([3, 0, 5]);
    j.record(&Event::Stage("从微软 WSL 查询可安装发行版"));
    j.push("wsl.exit", Some(0), "");
    j.online = Some(journal::Online {
        elapsed_ms: 244,
        candidate_count: Some(2),
    });
    j.push("wsl.online", None, "");
    j.distribution = Some("Debian-13".into());
    j.push("distribution.selected", None, "");
    j.record(&Event::Stage("使用 WSL 下载并安装 Debian"));
    j.push("wsl.exit", Some(u32::MAX.into()), "");
    j.push("finish", Some(1), "windows.install-debian");
    let (rows, skipped) = history(d.path());
    assert_eq!(skipped, 0);
    let (data, summary) = report(&rows, VERSION, now(), 0);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["runtimeVersion"], "3.0.5");
    assert_eq!(op["online"]["candidateCount"], 2);
    assert_eq!(op["distribution"], "Debian-13");
    assert_eq!(op["commandId"], "wsl.install");
    assert_eq!(op["lastCommand"]["signedExitCode"], -1);
    assert!(summary.contains("Debian-13"));
    let mut old = Journal::new(d.path(), "install").unwrap();
    old.record(&Event::Stage("检查 WSL 原生安装能力"));
    old.push("wsl.exit", Some(u32::MAX.into()), "");
    old.push("finish", Some(1), "windows.wsl-capability");
    let (rows, _) = history(d.path());
    let (data, _) = report(&rows, "3.0.0-alpha.18", now(), 0);
    assert!(
        data["operationsNewestFirst"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["commandId"] == "wsl.help" && op["lastCommand"]["exitCode"] == u32::MAX)
    );
}

#[test]
fn refresh_clears_stale_candidates_even_if_it_times_out() {
    let d = tempfile::tempdir().unwrap();
    let mut j = Journal::new(d.path(), "install").unwrap();
    j.online = Some(journal::Online {
        elapsed_ms: 51,
        candidate_count: Some(1),
    });
    j.record(&Event::Stage("从微软 WSL 查询可安装发行版"));
    j.online = Some(journal::Online {
        elapsed_ms: 30000,
        candidate_count: None,
    });
    j.push("wsl.online", None, "");
    j.push("finish", Some(1), "windows.wsl-online-timeout");
    let (rows, _) = history(d.path());
    let (data, _) = report(&rows, VERSION, now(), 0);
    let op = &data["operationsNewestFirst"][0];
    assert_eq!(op["commandId"], "wsl.list.online");
    assert_eq!(op["online"]["elapsedMs"], 30000);
    assert!(op["online"]["candidateCount"].is_null() && op["lastCommand"].is_null());
    assert_eq!(op["errorCode"], "windows.wsl-online-timeout");
}

#[test]
fn partial_receipt_keeps_versions_choices_and_blockers_without_raw_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut j = Journal::new(dir.path(), "install").unwrap();
    j.push("start", None, "");
    j.record(&Event::Version {
        id: "fnm",
        version: "1.39.0".into(),
    });
    j.record(&Event::Version {
        id: "fnm",
        version: "private-sample".into(),
    });
    let idx = wslctl_engine::SOFTWARE
        .iter()
        .position(|s| s.id == "fnm")
        .unwrap() as u64
        + 1;
    j.push("component.offline", Some(idx), "");
    j.push("component.defer", Some(idx), "");
    let (step, code, reason) = super::outcome(
        &mut j,
        &json!({"deferredComponents":["fnm","node"],"componentResults":[
        {"id":"fnm","status":"deferred","offline":false,"blockedBy":[],"reason":"stalled"},
        {"id":"node","status":"blocked","offline":false,"blockedBy":["fnm"],"reason":null}]}),
    );
    j.push(step, Some(code.into()), reason);
    let (rows, bad) = history(dir.path());
    assert_eq!(bad, 0);
    let (report, _) = report(&rows, VERSION, now(), 0);
    let r = &report["operationsNewestFirst"][0];
    assert_eq!(r["errorCode"], "base.partial");
    assert_eq!(r["deferredComponents"], json!(["fnm", "node"]));
    assert_eq!(r["blockedComponents"], json!(["node"]));
    assert_eq!(r["componentResults"][1]["blockedBy"], json!(["fnm"]));
    assert_eq!(r["softwareDecisions"][0]["id"], "fnm");
    assert_eq!(r["softwareEvents"][0]["version"], "1.39.0");
    assert!(!report.to_string().contains("private-sample"));
}
