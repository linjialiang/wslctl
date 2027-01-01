//! The native CLI reads only classified events. Its observer never activates
//! the GUI prompt channel or mixes progress with stdout JSON.
use serde_json::{Value, json};
use std::sync::Mutex;
use wslctl_windows::{
    i18n,
    progress::{self, Event},
};

static LAST_FAILURE: Mutex<Option<Value>> = Mutex::new(None);

pub(crate) fn connect(machine: bool) {
    progress::observe_cli(if machine { capture } else { print });
}

fn capture(event: &Event) {
    if let Event::AptFailure(info) = event
        && info.valid()
        && let Ok(mut last) = LAST_FAILURE.lock()
    {
        *last = Some(json!(info));
    }
}

pub(crate) fn attach_failure(data: &mut Value) {
    if data["mode"] == "error"
        && let Some(code) = data["errorCode"].as_str()
        && (code.starts_with("base.apt.") || code == "accounts.ssh-apt" || code == "base.git")
        && let Ok(mut last) = LAST_FAILURE.lock()
        && let Some(info) = last.take()
    {
        data["aptResult"] = info;
    }
}

fn print(event: &Event) {
    match event {
        Event::AptPackages { stage, names } => {
            eprintln!(
                "APT · {} · {}",
                i18n::text(progress::apt_stage(stage)),
                names.join(", ")
            );
        }
        Event::AptFailure(info) if info.valid() => {
            eprintln!("{}", i18n::cli().render(&info.summary()))
        }
        _ => (),
    }
}

pub(crate) fn reason(id: &str) -> &'static str {
    match id {
        "apt-missing" => "软件包不可用",
        "apt-network" => "网络连接失败",
        "apt-timeout" => "下载超时",
        "apt-mirror" => "镜像下载失败",
        "apt-cache" => "缓存不可用",
        "apt-removal" => "升级需要移除软件包",
        _ => "失败",
    }
}

pub(crate) fn describe(apt: &Value) -> Option<String> {
    let cause = reason(apt["reason"].as_str()?);
    if let Some(pkg) = apt["failedPackage"].as_str() {
        return Some(format!("{pkg} · {cause}"));
    }
    let targets = apt["targets"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    Some(if targets.is_empty() {
        cause.to_owned()
    } else {
        format!("{} · 具体失败包未确认 · {cause}", targets.join(", "))
    })
}

pub(crate) fn report(data: &Value) {
    for row in data["componentResults"].as_array().into_iter().flatten() {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        let label = if row["status"] == "blocked" {
            let ids = row["blockedBy"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{id} · 等待依赖 · {ids}")
        } else if let Some(apt) = describe(&row["apt"]) {
            let state = if row["status"] == "verified" {
                "已恢复"
            } else {
                "待补装"
            };
            format!("{id} · {state} · {apt}")
        } else {
            continue;
        };
        eprintln!("{}", i18n::cli().render(&label));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_completion_does_not_misattribute_a_previous_retry() {
        *LAST_FAILURE.lock().unwrap() = Some(json!({"failedPackage":"curl"}));
        let mut partial = json!({"mode":"configure","errorCode":"base.git"});
        attach_failure(&mut partial);
        assert!(partial.get("aptResult").is_none());
        let mut failure = json!({"mode":"error","errorCode":"base.apt.network"});
        attach_failure(&mut failure);
        assert_eq!(failure["aptResult"]["failedPackage"], "curl");
        assert!(LAST_FAILURE.lock().unwrap().is_none());
    }

    #[test]
    fn failure_prompt_translates_the_explanation_after_the_package() {
        let msg = i18n::Language::English.render("失败软件包 htop\nAPT 软件包下载超时。");
        assert!(msg.starts_with("Failed package htop\n"));
        assert!(msg.is_ascii(), "{msg}");
    }

    #[test]
    fn ambiguous_archive_is_not_reported_as_a_confirmed_failure() {
        let mut apt = json!({"targets":["docker.io","containerd"],"reason":"apt-timeout"});
        let summary = describe(&apt).unwrap();
        assert!(summary.contains("具体失败包未确认"));
        assert_eq!(
            i18n::Language::English.render(&summary),
            "docker.io, containerd · Failed package unconfirmed · Download timed out"
        );
        apt["failedPackage"] = json!("containerd");
        assert_eq!(describe(&apt).unwrap(), "containerd · 下载超时");
    }
}
