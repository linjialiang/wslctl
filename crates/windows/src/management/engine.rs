use super::*;
use crate::progress::{Event, send, work};

fn targets(items: &[&Instance]) {
    send(Event::Targets(
        items.iter().map(|i| i.name.clone()).collect(),
    ));
}
fn item_status(index: usize, status: &'static str) {
    send(Event::Item { index, status });
}
fn preparation_count(count: usize, backup: bool) -> usize {
    count * if backup { 2 } else { 1 }
}

use serde_json::json;
use std::{fs, path::Path};
pub(crate) fn denied() -> Failure {
    Failure::new(
        "instances",
        "instance.protected",
        "目标受保护或身份无法核实，请刷新实例列表",
    )
}
fn default_err() -> Failure {
    Failure::new(
        "uninstall",
        "instance.default",
        "请指定另一可用实例作为新的默认发行版",
    )
}
pub(crate) use wslctl_engine::protected_instance as protected;
#[derive(Default)]
pub(crate) struct Inventory {
    pub items: Vec<Instance>,
    pub issues: std::collections::BTreeMap<String, InstanceIssue>,
}

impl Inventory {
    // WSL automatically picks another default on unregister. Never let that
    // silently promote an unidentified registration.
    fn check_cleanup_order(&mut self) {
        if !self.items.iter().any(Instance::backup)
            && self
                .items
                .iter()
                .any(|i| !i.default && i.kind == Kind::Unknown)
            && let Some(default) = self.items.iter().find(|i| i.default)
            && let Some(issue) = self.issues.get_mut(&default.id)
            && issue.can_cleanup
        {
            issue.reason = IssueReason::DefaultBlocked;
            issue.can_cleanup = false;
        }
    }

    // Use only a live inspection. Never grant normal instance permissions to this row.
    fn stale_origin(&self, item: &Instance) -> Result<Kind> {
        if let Some(issue) = self.issues.get(&item.id)
            && !issue.can_cleanup
        {
            return Err(if issue.reason == IssueReason::DefaultBlocked {
                Failure::new(
                    "uninstall",
                    "instance.default",
                    "请先处理其他异常实例，再清理失效的默认实例",
                )
            } else {
                Failure::new("instances", "instance.protected", issue.reason.label())
            });
        }
        let Some(InstanceIssue {
            reason: IssueReason::MissingDirectory,
            origin: Some(origin @ (Kind::Managed | Kind::Restored | Kind::External)),
            can_cleanup: true,
        }) = self.issues.get(&item.id).copied()
        else {
            return Err(denied());
        };
        if item.kind != Kind::Unknown
            || item.running
            || inspection::protected_item(item)
            || !crate::deployment::debian::registration_id(&item.id)
            || !crate::deployment::validate_location(&item.location)
        {
            return Err(denied());
        }
        Ok(origin)
    }
}

fn identity<'a>(all: &'a [Instance], name: &str) -> Result<&'a Instance> {
    let mut iter = all
        .iter()
        .filter(|i| i.name.to_lowercase() == name.to_lowercase());
    let item = iter.next().ok_or_else(denied)?;
    if iter.next().is_some() || item.name != name || item.kind == Kind::Unknown {
        return Err(denied());
    }
    Ok(item)
}
fn find<'a>(all: &'a [Instance], name: &str) -> Result<&'a Instance> {
    let i = identity(all, name)?;
    if !i.backup() || protected(name) {
        return Err(denied());
    }
    Ok(i)
}
pub(crate) fn validate_snapshot(items: &[Instance]) -> Result<()> {
    if !items.is_empty() && items.iter().filter(|i| i.default).count() != 1 {
        return Err(denied());
    }
    for (n, i) in items.iter().enumerate() {
        if i.id.is_empty()
            || i.location.is_empty()
            || items[..n].iter().any(|other| {
                other.id.eq_ignore_ascii_case(&i.id)
                    || other.name.to_lowercase() == i.name.to_lowercase()
            })
        {
            return Err(denied());
        }
    }
    Ok(())
}
fn same(a: &Instance, b: &Instance) -> bool {
    a.id == b.id
        && a.name == b.name
        && a.location == b.location
        && a.version == b.version
        && a.kind == b.kind
}
fn ensure_current(item: &Instance, all: &[Instance], stopped: bool) -> Result<()> {
    validate_snapshot(all)?;
    let live = identity(all, &item.name)?;
    if !same(live, item) || live.default != item.default || (stopped && live.running) {
        return Err(denied());
    }
    Ok(())
}
fn others(before: &[Instance], after: &[Instance], skip: &str) -> Result<()> {
    if before
        .iter()
        .any(|a| a.id != skip && !after.iter().any(|b| same(a, b)))
    {
        return Err(Failure::new(
            "verify",
            "instance.changed",
            "其他实例登记信息已变化，请检查实际状态，禁止自动重试",
        ));
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) enum PlatformStep {
    Runtime,
    LinuxSubsystem,
    VirtualMachinePlatform,
}
impl PlatformStep {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Runtime => "WSL 运行时",
            Self::LinuxSubsystem => "Microsoft-Windows-Subsystem-Linux",
            Self::VirtualMachinePlatform => "VirtualMachinePlatform",
        }
    }
}
pub(crate) trait Backend {
    fn platform_plan(&self) -> Result<Vec<PlatformStep>>;
    fn remove_component(&self, step: PlatformStep) -> Result<bool>;
    fn inventory(&self) -> Result<Inventory>;
    fn snapshot(&self) -> Result<Vec<Instance>> {
        Ok(self.inventory()?.items)
    }
    fn directory(&self, dir: &Path, all: &[Instance], space: u64) -> Result<()>;
    fn autostart(&self, _item: &Instance) -> Option<bool> {
        None
    }
    fn estimate(&self, item: &Instance) -> Result<u64>;
    fn command(&self, args: &[&str]) -> Result<()>;
    fn start_session(&self, item: &Instance) -> Result<()>;
    fn restored(&self, item: &Instance, digest: &str) -> Result<()>;
    fn clear_startup(&self, _item: &Instance) -> Result<()> {
        Ok(())
    }
    fn retired(&self, item: &Instance, backup: Option<&Path>) -> Result<()>;
}
fn path(p: &Path) -> Result<&str> {
    p.to_str().ok_or_else(denied)
}
fn save(
    host: &impl Backend,
    item: &Instance,
    root: &Path,
    preview: Option<u64>,
) -> Result<(std::path::PathBuf, archive::Metadata)> {
    let all = host.snapshot()?;
    ensure_current(item, &all, false)?;
    host.directory(root, &all, host.estimate(item)?)?;
    fs::create_dir_all(root).map_err(|_| archive::BAD)?;
    host.directory(root, &all, 0)?;
    archive::create(root, item, host.autostart(item), preview, |file| {
        stop(host, item)?;
        stage("导出 Linux 文件系统");
        host.command(&["--export", &item.name, path(file)?])?;
        ensure_current(item, &host.snapshot()?, true)
    })
}
struct Saved {
    dir: std::path::PathBuf,
    expected: archive::Metadata,
    _guard: [fs::File; 3],
}

fn intact(before: &[Instance], now: &[Instance]) -> Result<()> {
    validate_snapshot(now)?;
    others(before, now, "")?;
    if now.len() != before.len()
        || before
            .iter()
            .any(|i| i.default && !now.iter().any(|j| j.default && same(i, j)))
    {
        return Err(denied());
    }
    Ok(())
}

// Only the default flag may change. Callers re-read the inventory and check
// this expectation before reporting success or continuing an uninstall.
fn switch_default(host: &impl Backend, expected: &mut [Instance], target: &Instance) -> Result<()> {
    stage("切换默认发行版");
    host.command(&["--set-default", &target.name])?;
    for item in expected {
        item.default = item.id == target.id;
    }
    Ok(())
}

fn set_default(host: &impl Backend, all: &[Instance], name: &str, dry: bool) -> Result<Value> {
    let target = find(all, name)?;
    let previous = all.iter().find(|item| item.default).ok_or_else(denied)?;
    let change = !target.default;
    if change && !dry {
        let mut expected = host.snapshot()?;
        intact(all, &expected)?;
        let uncertain = Failure::new(
            "verify",
            "instance.set-default",
            "无法确认默认实例是否已切换，请刷新实例列表或运行 wsl -l -v 核对默认项。",
        );
        let after_attempt = |e: Failure| if e.code == 130 { e } else { uncertain };
        switch_default(host, &mut expected, target).map_err(after_attempt)?;
        stage("核实默认发行版");
        let live = host.snapshot().map_err(after_attempt)?;
        intact(&expected, &live).map_err(|_| uncertain)?;
    }
    Ok(json!({
        "previousDefault": previous.name,
        "newDefault": target.name,
        "wouldChange": change,
        "changed": change && !dry,
    }))
}

pub(crate) fn management_timeout(args: &[&str]) -> u64 {
    // Only termination is bounded. Never interrupt exports or imports mid-write.
    if matches!(args, ["--terminate", _]) {
        90
    } else {
        0
    }
}

// Keep the session alive only after a successful identity and running-state
// check. A failed snapshot must also release the child created by this attempt.
pub(crate) fn confirm_session<C>(
    host: &impl Backend,
    item: &Instance,
    child: &mut C,
    mut alive: impl FnMut(&mut C) -> Result<bool>,
    cleanup: impl FnOnce(&mut C),
) -> Result<()> {
    let result = (|| {
        for _ in 0..20 {
            #[cfg(not(test))]
            std::thread::sleep(std::time::Duration::from_millis(150));
            if !alive(child)? {
                break;
            }
            let current = host.snapshot()?;
            ensure_current(item, &current, false)?;
            if identity(&current, &item.name)?.running {
                return Ok(());
            }
        }
        Err(crate::library::policy::STARTUP)
    })();
    result.inspect_err(|_| cleanup(child))
}

fn stop(host: &impl Backend, item: &Instance) -> Result<bool> {
    stage("检查并停止选中实例");
    let now = host.snapshot()?;
    ensure_current(item, &now, false)?;
    let was_running = identity(&now, &item.name)?.running;
    if was_running && !item.running {
        return Err(denied());
    }
    if was_running {
        host.command(&["--terminate", &item.name])?
    }
    stage("确认目标实例已停止");
    let mut stopped = false;
    for _ in 0..20 {
        #[cfg(not(test))]
        std::thread::sleep(std::time::Duration::from_millis(250));
        let now = host.snapshot()?;
        ensure_current(item, &now, false)?;
        let running = identity(&now, &item.name)?.running;
        if stopped {
            if running {
                return Err(Failure::new(
                    "management",
                    "instance.restarted",
                    "实例停止后又被启动，请先退出相关终端、编辑器和后台服务。",
                ));
            }
            return Ok(was_running);
        }
        stopped = !running;
    }
    Err(Failure::new(
        "management",
        "instance.stop",
        "未确认实例已停止，请关闭使用它的应用后刷新列表。",
    ))
}

fn restart_one(host: &impl Backend, bound: &[Instance], item: &Instance) -> Result<()> {
    // Do not restart a guest stopped by someone else during confirmation.
    intact(bound, &host.snapshot()?)?;
    if !stop(host, item)? {
        return Err(denied());
    }
    let stopped = host.snapshot()?;
    ensure_current(item, &stopped, true)?;
    // Use the original registration's GUID, never a default distribution.
    host.start_session(find(&stopped, &item.name)?)?;
    let live = host.snapshot()?;
    intact(bound, &live)?;
    if !find(&live, &item.name)?.running {
        return Err(crate::library::policy::STARTUP);
    }
    Ok(())
}

fn restart_instances(host: &impl Backend, bound: &[Instance], dry: bool) -> Result<Value> {
    validate_snapshot(bound)?;
    let selected = bound.iter().filter(|i| i.restartable()).collect::<Vec<_>>();
    if selected.is_empty() {
        return Err(denied());
    }
    // Review every confirmed target before the first termination. A later
    // target may have stopped while the user was reviewing the dialog.
    let current = host.snapshot()?;
    intact(bound, &current)?;
    for item in &selected {
        if !find(&current, &item.name)?.running {
            return Err(Failure::new(
                "verify",
                "instance.changed",
                "实例已更改，请刷新列表。",
            ));
        }
    }
    if dry {
        return Ok(json!({"targets": selected}));
    }

    targets(&selected);
    let mut results = Vec::new();
    let mut failed = false;
    let mut interrupted = false;
    for (index, item) in selected.iter().enumerate() {
        if failed {
            item_status(index, "未执行");
            results.push(json!({"name": item.name, "skipped": true}));
            continue;
        }
        work(index, selected.len(), Some(index), "重启运行中的实例");
        match restart_one(host, bound, item) {
            Ok(()) => {
                item_status(index, "已重启");
                results.push(json!({"name": item.name, "restarted": true}));
            }
            Err(e) => {
                item_status(index, "重启失败");
                failed = true;
                interrupted = e.code == 130;
                results.push(json!({"name": item.name, "error": e.message, "errorCode": e.reason}));
            }
        }
    }
    Ok(
        json!({"operation":"restart-instances", "failed":failed, "interrupted":interrupted, "results":results}),
    )
}

enum Removal<'a> {
    Ordinary(Option<&'a Saved>),
    Stale(Kind),
}

impl Removal<'_> {
    fn check(&self, live: &Inventory, expected: &[Instance], id: &str) -> Result<()> {
        intact(expected, &live.items)?;
        let item = expected.iter().find(|i| i.id == id).ok_or_else(denied)?;
        match self {
            Self::Ordinary(_) => ensure_current(item, &live.items, true),
            Self::Stale(origin) => {
                let current = live.items.iter().find(|i| i.id == id).ok_or_else(denied)?;
                if live.stale_origin(current)? != *origin {
                    return Err(denied());
                }
                Ok(())
            }
        }
    }
}

fn remove_one(
    host: &impl Backend,
    before: &[Instance],
    item: &Instance,
    new: Option<&Instance>,
    removal: Removal<'_>,
) -> Result<()> {
    let current = host.inventory()?;
    removal.check(&current, before, &item.id)?;
    let saved = match removal {
        Removal::Ordinary(saved) => saved,
        Removal::Stale(_) => None,
    };
    if let Some(b) = saved {
        host.directory(&b.dir, &current.items, 0)?;
        if archive::read(&b.dir)? != b.expected {
            return Err(archive::BAD);
        }
    }
    let mut expected = before.to_vec();
    if let Some(other) = new {
        switch_default(host, &mut expected, other)?;
    }
    let live = host.inventory()?;
    removal.check(&live, &expected, &item.id)?;
    let last = live.items;
    stage(if saved.is_some() {
        "注销已备份的实例"
    } else {
        "无备份注销实例"
    });
    let uncertain = Failure::new(
        "uninstall",
        "uninstall.verify",
        "已尝试注销，无法核实最终状态。请刷新实例列表并核对默认项，勿直接重试",
    );
    host.command(&["--unregister", &item.name])
        .map_err(|e| if e.code == 130 { e } else { uncertain })?;
    stage("核实注销结果");
    let after = host.snapshot().map_err(|_| uncertain)?;
    if after.len() + 1 != last.len()
        || after
            .iter()
            .any(|i| i.id == item.id || i.name.eq_ignore_ascii_case(&item.name))
        || last.iter().any(|i| {
            i.default && i.id != item.id && !after.iter().any(|j| j.default && i.id == j.id)
        })
    {
        return Err(uncertain);
    }
    others(&last, &after, &item.id).map_err(|_| uncertain)?;
    // A missing directory stayed Unknown throughout. Use the verified owner only
    // now, so retirement can re-read the correct receipt after unregistration.
    let mut original;
    let item = if let Removal::Stale(origin) = removal {
        validate_snapshot(&after).map_err(|_| uncertain)?;
        original = item.clone();
        original.kind = origin;
        &original
    } else {
        item
    };
    let startup = host.clear_startup(item);
    if matches!(item.kind, Kind::Managed | Kind::Restored) {
        host.retired(item, saved.map(|b| b.dir.as_path()))?;
    }
    startup
}

fn uninstall(
    host: &impl Backend,
    all: &[Instance],
    mut items: Vec<&Instance>,
    root: Option<&Path>,
    replacement: Option<&str>,
    dry: bool,
    platform_steps: usize,
) -> Result<Value> {
    // Keep the current default until the last operation, even on partial failure.
    items.sort_by_key(|i| i.default);
    let remaining = all
        .iter()
        .filter(|i| i.backup() && !items.contains(i))
        .collect::<Vec<_>>();
    let new = if items.iter().any(|i| i.default) && !remaining.is_empty() {
        Some(
            *remaining
                .iter()
                .find(|i| Some(i.name.as_str()) == replacement)
                .ok_or_else(default_err)?,
        )
    } else if replacement.is_some() {
        return Err(default_err());
    } else {
        None
    };
    if let Some(dir) = root.filter(|_| !items.is_empty()) {
        let total = items
            .iter()
            .try_fold(0u64, |n, i| host.estimate(i).map(|b| n.saturating_add(b)))?;
        host.directory(dir, all, total)?;
    }
    if dry {
        let mut v = json!({"targets":items,"backupRoot":root,"skipBackup":root.is_none(),"newDefault":new,
            "requiresExternalConsent":items.iter().any(|i|i.kind==Kind::External),
            "preserved":all.iter().filter(|i|!items.contains(i)).map(|i|&i.name).collect::<Vec<_>>()});
        if items.len() == 1 {
            v["uninstall"] = json!(items[0])
        }
        return Ok(v);
    }
    // Stage and verify the entire batch before the first irreversible operation.
    let mut saved = vec![];
    targets(&items);
    let prep = preparation_count(items.len(), root.is_some());
    let total = prep + items.len() + platform_steps;
    for (index, item) in items.iter().enumerate() {
        let done = preparation_count(index, root.is_some());
        work(
            done,
            total,
            Some(index),
            if root.is_some() {
                "备份实例"
            } else {
                "停止实例"
            },
        );
        intact(all, &host.snapshot()?)?;
        saved.push(if let Some(dir) = root {
            let (dir, expected) = save(host, item, dir, None)?;
            work(done + 1, total, Some(index), "复核备份");
            host.directory(&dir, all, 0)?;
            let guard = archive::seal(&dir, &expected)?;
            Some(Saved {
                dir,
                expected,
                _guard: guard,
            })
        } else {
            stop(host, item)?;
            None
        });
        item_status(
            index,
            if root.is_some() {
                "已备份"
            } else {
                "已停止"
            },
        );
    }
    let ready = host.snapshot()?;
    intact(all, &ready)?;
    for i in &items {
        ensure_current(i, &ready, true)?
    }
    let mut current = all.to_vec();
    let mut results = vec![];
    let mut failure = None;
    for (index, (i, b)) in items.iter().zip(&saved).enumerate() {
        let mut row = json!({"name":i.name,"backup":b.as_ref().map(|s|&s.dir)});
        if failure.is_some() {
            row["errorCode"] = json!("uninstall.skipped");
            row["error"] = json!("前一项失败，未执行");
        } else {
            work(prep + index, total, Some(index), "注销实例");
            match remove_one(
                host,
                &current,
                i,
                if i.default { new } else { None },
                Removal::Ordinary(b.as_ref()),
            ) {
                Ok(()) => {
                    current.retain(|x| x.id != i.id);
                    row["removed"] = json!(i.name);
                    item_status(index, "已注销");
                }
                Err(e) => {
                    if items.len() == 1 {
                        return Err(e);
                    }
                    row["errorCode"] = json!(e.reason);
                    row["error"] = json!(e.message);
                    failure = Some(e);
                }
            }
        }
        results.push(row)
    }
    if results.len() == 1 {
        return Ok(results.remove(0));
    }
    Ok(
        json!({"operation":"uninstall","results":results,"failed":failure.is_some(),"interrupted":failure.is_some_and(|e|e.code==130)}),
    )
}
fn purge(
    host: &impl Backend,
    inventory: &Inventory,
    root: Option<&Path>,
    confirm: &[String],
    ack: bool,
    dry: bool,
) -> Result<Value> {
    let all = inventory.items.as_slice();
    if !dry
        && (!ack || confirm.len() != all.len() || all.iter().any(|i| !confirm.contains(&i.name)))
    {
        return Err(Failure::new(
            "uninstall",
            "uninstall.confirm",
            "彻底卸载需要确认系统级影响并逐一核对全部实例，包括应用内部实例",
        ));
    }
    if inventory.issues.values().any(|issue| issue.can_cleanup) {
        return Err(Failure::new(
            "uninstall",
            "uninstall.stale",
            "请先逐个清理失效注册，再重新确认彻底卸载 WSL",
        ));
    }
    if all
        .iter()
        .any(|i| matches!(i.kind, Kind::Unknown | Kind::Linked))
    {
        return Err(denied());
    }
    let steps = host.platform_plan()?;
    let mut data = uninstall(
        host,
        all,
        all.iter().collect(),
        root,
        None,
        dry,
        steps.len(),
    )?;
    data["platformPlan"] = json!(steps);
    data["scope"] = json!("currentUserAndSystemFeatures");
    if dry || data["failed"] == true {
        return Ok(data);
    }
    if data["removed"].is_string() {
        data = json!({"operation":"uninstall","results":[data],"platformPlan":steps,"scope":"currentUserAndSystemFeatures","failed":false,"interrupted":false});
    }
    data["restartRequired"] = json!(false);
    data["platformCompleted"] = json!([]);
    let finished = preparation_count(all.len(), root.is_some()) + all.len();
    for (index, step) in steps.iter().enumerate() {
        work(
            finished + index,
            finished + steps.len(),
            None,
            "卸载系统组件",
        );
        stage(step.label());
        let result = host.snapshot().and_then(|live| {
            if !live.is_empty() {
                return Err(denied());
            }
            host.remove_component(*step)
        });
        match result {
            Ok(restart) => {
                if restart {
                    data["restartRequired"] = json!(true)
                }
                data["platformCompleted"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(step));
            }
            Err(e) => {
                data["failed"] = json!(true);
                data["interrupted"] = json!(e.code == 130);
                data["platformError"] = json!(format!("{}  {}", step.label(), e.message));
                return Ok(data);
            }
        }
    }
    data["platformRemoved"] = json!(true);
    Ok(data)
}
pub(crate) fn perform(
    host: &impl Backend,
    req: Request,
    dry: bool,
    bound: Option<Vec<Instance>>,
) -> Result<Value> {
    match &req {
        Request::Verify { source } => {
            let dir = Path::new(source);
            host.directory(dir, &[], 0)?;
            return Ok(json!({"verified":archive::verify(dir)?.0}));
        }
        Request::Backups { root } => {
            let dir = Path::new(root);
            host.directory(dir, &[], 0)?;
            if !dir.try_exists().map_err(|_| archive::BAD)? {
                return Ok(json!({"backups":[]}));
            }
            let mut records = vec![];
            for entry in fs::read_dir(dir).map_err(|_| archive::BAD)? {
                let p = entry.map_err(|_| archive::BAD)?.path();
                if !p
                    .file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("backup-"))
                {
                    continue;
                }
                let m = host.directory(&p, &[], 0).and_then(|_| archive::read(&p));
                records.push(json!({"source":p,"metadata":m.ok()}))
            }
            records.sort_by(|a, b| b["source"].as_str().cmp(&a["source"].as_str()));
            return Ok(json!({"backups":records}));
        }
        _ => (),
    }
    let mut inventory = host.inventory()?;
    inventory.check_cleanup_order();
    let all = inventory.items.as_slice();
    if !matches!(req, Request::Instances) {
        validate_snapshot(all)?;
    }
    if let Some(old) = bound.as_deref() {
        others(old, all, "")?;
        if old.len() != all.len()
            || old.iter().find(|x| x.default).map(|i| &i.id)
                != all.iter().find(|x| x.default).map(|i| &i.id)
        {
            return Err(denied());
        }
    }
    match req {
        Request::RestartInstances => {
            restart_instances(host, bound.as_deref().ok_or_else(denied)?, dry)
        }
        Request::SetDefault { name } => set_default(host, all, &name, dry),
        Request::Stop { name } => {
            let item = find(all, &name)?;
            if !dry {
                stop(host, item)?;
            }
            Ok(json!({"name":name,"wasRunning":item.running,"stopped":!dry || !item.running}))
        }
        Request::Instances => Ok(json!({"instances":all,"issues":inventory.issues})),
        Request::CleanupStale {
            name,
            registration,
            confirm,
            no_backup,
            allow_external,
            replacement,
            expected_origin,
        } => {
            let item = all.iter().find(|i| i.name == name).ok_or_else(denied)?;
            let origin = inventory.stale_origin(item)?;
            if expected_origin.is_some_and(|kind| kind != origin)
                || registration.as_ref().is_some_and(|id| id != &item.id)
            {
                return Err(denied());
            }
            let requires_new = item.default && all.iter().any(Instance::backup);
            let new = match replacement.as_deref() {
                Some(n) if requires_new => Some(find(all, n).map_err(|_| default_err())?),
                None if dry || !requires_new => None,
                _ => return Err(default_err()),
            };
            if dry {
                return Ok(json!({"target":item, "origin":origin, "skipBackup":true,
                    "requiresExternalConsent":origin==Kind::External, "requiresNewDefault":requires_new,
                    "newDefault":new, "staleRegistration":true}));
            }
            if registration.is_none() || confirm.as_ref() != Some(&item.name) || !no_backup {
                return Err(Failure::new(
                    "uninstall",
                    "uninstall.confirm",
                    "清理失效注册需要核对注册 ID、完整实例名并确认不备份",
                ));
            }
            if origin == Kind::External && !allow_external {
                return Err(Failure::new(
                    "uninstall",
                    "uninstall.external",
                    "请核对外部发行版归属，命令行需额外指定 --allow-external",
                ));
            }
            targets(&[item]);
            work(0, 1, Some(0), "注销实例");
            remove_one(host, all, item, new, Removal::Stale(origin))?;
            item_status(0, "已注销");
            Ok(json!({"removed":name,"staleRegistration":true,"backup":null}))
        }
        Request::Backup {
            names,
            root,
            preview,
        } => {
            if preview.is_some() && (names.len() != 1 || bound.is_none()) {
                return Err(denied());
            }
            let dir = Path::new(&root);
            let mut items = vec![];
            let mut space = 0u64;
            if names.is_empty() {
                return Err(denied());
            }
            for name in &names {
                let i = find(all, name)?;
                if let Some(prior) = bound.as_deref()
                    && find(prior, name)?.running != i.running
                {
                    return Err(denied());
                }
                if items.contains(&i) {
                    return Err(denied());
                }
                space = space.saturating_add(host.estimate(i)?);
                items.push(i)
            }
            host.directory(dir, all, space)?;
            if dry {
                return Ok(json!({"backup":names,"root":root,"estimatedBytes":space}));
            }
            let mut results = vec![];
            let mut failed = false;
            let mut interrupted = false;
            let count = items.len();
            targets(&items);
            for (index, item) in items.into_iter().enumerate() {
                if interrupted {
                    results.push(json!({"name":item.name,"error":"用户中断，未执行","errorCode":"backup.skipped"}));
                    continue;
                }
                work(index, count, Some(index), "备份实例");
                crate::progress::send(crate::progress::Event::Batch {
                    index: index + 1,
                    count,
                });
                match save(host, item, dir, preview) {
                    Ok((p, _)) => {
                        item_status(index, "已备份");
                        results.push(json!({"name":item.name,"backup":p}))
                    }
                    Err(e) => {
                        item_status(index, "备份失败");
                        failed = true;
                        results
                            .push(json!({"name":item.name,"error":e.message,"errorCode":e.reason}));
                        interrupted = e.code == 130;
                    }
                }
            }
            Ok(json!({"results":results,"failed":failed,"interrupted":interrupted}))
        }
        Request::Purge {
            root,
            confirm,
            platform_ack,
        } => purge(
            host,
            &inventory,
            root.as_deref().map(Path::new),
            &confirm,
            platform_ack,
            dry,
        ),
        Request::Uninstall {
            mut names,
            all: every,
            root,
            confirm,
            allow_external,
            replacement,
        } => {
            if every {
                if !names.is_empty() {
                    return Err(denied());
                }
                names = all
                    .iter()
                    .filter(|i| i.backup() && i.kind != Kind::Linked)
                    .map(|i| i.name.clone())
                    .collect();
            }
            if names.is_empty() {
                return Err(denied());
            }
            let mut items = vec![];
            for name in &names {
                let i = find(all, name)?;
                if items.contains(&i) {
                    return Err(denied());
                }
                items.push(i)
            }
            if !dry && (confirm.len() != names.len() || names.iter().any(|n| !confirm.contains(n)))
            {
                return Err(Failure::new(
                    "uninstall",
                    "uninstall.confirm",
                    "请逐一确认全部实例的完整名称",
                ));
            }
            if items.iter().any(|i| i.kind == Kind::Linked) {
                return Err(Failure::new(
                    "uninstall",
                    "instance.linked",
                    "已关联的原始虚拟磁盘受保护，不能通过卸载删除。请另行备份。",
                ));
            }
            if !dry && !allow_external && items.iter().any(|i| i.kind == Kind::External) {
                return Err(Failure::new(
                    "uninstall",
                    "uninstall.external",
                    "请核对外部发行版归属，命令行需额外指定 --allow-external",
                ));
            }
            uninstall(
                host,
                all,
                items,
                root.as_deref().map(Path::new),
                replacement.as_deref(),
                dry,
                0,
            )
        }
        Request::Restore {
            source,
            name,
            location,
        } => {
            let src = Path::new(&source);
            let dst = Path::new(&location);
            host.directory(dst, all, 0)?;
            host.directory(src, all, 0)?;
            if dst.starts_with(src)
                || wslctl_engine::validate_new_instance(&name).is_err()
                || all.iter().any(|i| i.name.eq_ignore_ascii_case(&name))
                || dst.try_exists().map_err(|_| denied())?
            {
                return Err(denied());
            }
            wslctl_engine::plan(
                &wslctl_catalog::Catalog::embedded().map_err(|_| denied())?,
                Some(&name),
                None,
            )
            .map_err(|_| denied())?;
            if !dry {
                send(Event::Targets(vec![name.clone()]));
                work(0, 3, Some(0), "校验备份");
            }
            let (m, _guard) = archive::verify(src)?;
            host.directory(dst, all, m.bytes)?;
            if dry {
                return Ok(json!({"restore":name,"location":dst,"metadata":m}));
            }
            let now = host.snapshot()?;
            others(all, &now, "")?;
            if now.len() != all.len() {
                return Err(denied());
            }
            fs::create_dir_all(dst.parent().ok_or_else(denied)?)
                .and_then(|_| fs::create_dir(dst))
                .map_err(|_| denied())?;
            host.directory(dst, &now, m.bytes)?;
            let last = host.snapshot()?;
            others(&now, &last, "")?;
            if last.len() != now.len() || fs::read_dir(dst).map_err(|_| denied())?.next().is_some()
            {
                return Err(denied());
            }
            work(1, 3, Some(0), "导入独立发行版");
            stage("导入独立发行版");
            host.command(&[
                "--import",
                &name,
                &location,
                path(&src.join("filesystem.tar"))?,
                "--version",
                &m.version.to_string(),
            ])?;
            work(2, 3, Some(0), "核对实例注册信息");
            let after = host.snapshot()?;
            others(all, &after, "")?;
            validate_snapshot(&after)?;
            if after.len() != all.len() + 1
                || all
                    .iter()
                    .any(|a| a.default && !after.iter().any(|b| b.default && same(a, b)))
            {
                return Err(denied());
            }
            let item = find(&after, &name)?;
            if item.kind != Kind::External
                || item.location.to_lowercase() != location.to_lowercase()
                || item.version != m.version
                || all.iter().any(|a| a.id == item.id)
            {
                return Err(denied());
            }
            host.restored(item, &m.sha256)?;
            Ok(json!({"restored":name,"location":location,"registration":item.id}))
        }
        _ => unreachable!(),
    }
}
