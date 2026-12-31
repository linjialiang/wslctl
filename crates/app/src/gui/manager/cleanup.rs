//! Review one missing registration independently of the checked uninstall rows.
use super::Wizard;
use std::collections::BTreeMap;
use wslctl_windows::{
    i18n::Language,
    management::{Instance, InstanceIssue, IssueReason, Kind, Request},
};

pub(super) type Issues = BTreeMap<String, InstanceIssue>;

pub(super) fn origin(item: &Instance, issues: &Issues) -> Option<Kind> {
    let issue = issues.get(&item.id)?;
    if item.kind != Kind::Unknown
        || item.running
        || issue.reason != IssueReason::MissingDirectory
        || !issue.can_cleanup
    {
        return None;
    }
    issue
        .origin
        .filter(|kind| matches!(kind, Kind::Managed | Kind::Restored | Kind::External))
}

pub(super) fn target<'a>(ui: &Wizard, all: &'a [Instance]) -> Option<(&'a Instance, Kind)> {
    let issues = serde_json::from_str(&ui.get_instance_issues()).ok()?;
    let id = ui.get_cleanup_id();
    let mut matches = all.iter().filter(|i| i.id == id.as_str());
    let item = matches.next()?;
    let kind = origin(item, &issues)?;
    (matches.next().is_none() && !item.id.is_empty()).then_some((item, kind))
}

pub(super) fn request(ui: &Wizard, all: &[Instance]) -> Option<Request> {
    let (item, kind) = target(ui, all)?;
    if ui.get_page() != 5
        || ui.get_purge()
        || !ui.get_skip_backup()
        || ui.get_confirmation().as_str() != item.name
        || ui.get_selected().as_str() != item.name
        || ui.get_cleanup_path().as_str() != item.location
        || kind == Kind::External && !ui.get_external_ack()
        || ui.get_change_default() && ui.get_replacement().is_empty()
    {
        return None;
    }
    Some(Request::CleanupStale {
        name: item.name.clone(),
        registration: Some(item.id.clone()),
        confirm: Some(ui.get_confirmation().to_string()),
        no_backup: true,
        allow_external: kind == Kind::External && ui.get_external_ack(),
        replacement: ui
            .get_change_default()
            .then(|| ui.get_replacement().to_string()),
        expected_origin: Some(kind),
    })
}

// Put the first actionable item next to the shortcut. Leave the default until last.
pub(super) fn blocked(ui: &Wizard, all: &[Instance]) -> bool {
    let mut blocked: Vec<_> = all
        .iter()
        .filter(|item| matches!(item.kind, Kind::Linked | Kind::Unknown))
        .collect();
    if blocked.is_empty() {
        return false;
    }
    let issues: Issues = serde_json::from_str(&ui.get_instance_issues()).unwrap_or_default();
    blocked.sort_by_key(|item| (origin(item, &issues).is_none(), item.default));
    let next = blocked[0];
    if origin(next, &issues).is_some() {
        ui.set_next_cleanup(next.id.as_str().into());
    }
    let render = |lang: Language| {
        let mut lines = vec![lang.render("请先处理以下实例，再重新确认彻底卸载 WSL。")];
        for item in &blocked {
            let reason = if item.kind == Kind::Linked {
                IssueReason::LinkedDisk
            } else {
                issues
                    .get(&item.id)
                    .map_or(IssueReason::Unverified, |i| i.reason)
            };
            lines.push(format!(
                "{}   {}\n{}",
                item.name,
                lang.render(reason.label()),
                item.location
            ));
        }
        lines.join("\n")
    };
    ui.set_summary_en(render(Language::English).into());
    ui.set_summary_zh(render(Language::Chinese).into());
    ui.set_report("".into());
    ui.set_problem(true);
    true
}
