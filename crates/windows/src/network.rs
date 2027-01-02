//! Explicit Windows diagnostics. No guest launch, installation or configuration writes.
use serde_json::Value;
use wslctl_engine::{AptSource, Selection};

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
use {
    serde_json::json,
    wslctl_download::{self as download, Transfer},
};

thread_local! {
    static LAST: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}
/// Additional machine-readable context on the same installation worker.
pub fn last_failure() -> Option<Value> {
    LAST.with(|s| s.borrow().clone())
}
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn reset_failure() {
    LAST.with(|s| s.replace(None));
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) fn remember(source: &'static str, issue: Transfer) {
    let mut data = json!(issue);
    data["sourceId"] = source.into();
    data["maxAttempts"] = download::MAX_ATTEMPTS.into();
    data["retryable"] = issue.retryable().into();
    data["detail"] = issue.message().into();
    LAST.with(|s| s.replace(Some(data)));
}

/// Cancellation belongs only to this read-only worker. Never mutate the
/// installer stop flag or transfer it to a write operation.
#[derive(Clone, Default)]
pub struct ProbeGuard {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    deadline: Option<std::time::Instant>,
}
thread_local! {
    static CHECK: std::cell::RefCell<Option<ProbeGuard>>=const {std::cell::RefCell::new(None)};
}
impl ProbeGuard {
    #[cfg(any(windows, test))]
    pub(crate) fn until(
        stop: &std::sync::Arc<std::sync::atomic::AtomicBool>,
        deadline: std::time::Instant,
    ) -> Self {
        Self {
            stop: stop.clone(),
            deadline: Some(deadline),
        }
    }
    pub fn cancel(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Acquire)
            || self
                .deadline
                .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    }
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Restore(Option<ProbeGuard>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CHECK.replace(self.0.take());
            }
        }
        let _restore = Restore(CHECK.replace(Some(self.clone())));
        f()
    }
}
#[cfg(any(windows, test))]
pub(crate) fn cancelled() -> bool {
    CHECK.with_borrow(|v| v.as_ref().is_some_and(ProbeGuard::cancelled))
}

#[test]
fn probe_deadline_and_row_cancellation_are_scoped_to_the_worker() {
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let stop = Arc::default();
    let expired = ProbeGuard::until(&stop, Instant::now());
    let active = ProbeGuard::until(&stop, Instant::now() + Duration::from_secs(30));
    active.run(|| {
        assert!(!cancelled());
        expired.run(|| assert!(cancelled()));
        assert!(!cancelled());
        active.cancel();
        assert!(cancelled());
    });
    assert!(!cancelled());
}
pub fn probe() -> crate::Result<Value> {
    run(None)
}

/// A submitted GUI choice carries no identity, paths, keys or credentials.
/// A verified resumable task, when present, takes precedence over the draft.
pub fn probe_for(
    source: Option<AptSource>,
    selected: Selection,
    configure: bool,
) -> crate::Result<Value> {
    run(Some((source, selected, configure)))
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn run(_: Option<(Option<AptSource>, Selection, bool)>) -> crate::Result<Value> {
    Err(crate::Failure::new(
        "host",
        "windows.unsupported",
        "网络源检测仅适用于 Windows x64",
    ))
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run(choice: Option<(Option<AptSource>, Selection, bool)>) -> crate::Result<Value> {
    let catalog = wslctl_catalog::Catalog::embedded()
        .map_err(|_| crate::Failure::new("catalog", "catalog.invalid", "网络检测清单无效"))?;
    let context = checks::context(&catalog, choice);
    let runtime = crate::host::runtime().unwrap_or(crate::Runtime::Unknown);
    let settings = crate::preferences::load()?;
    let guard = CHECK.with_borrow(|v| v.clone()).unwrap_or_default();
    let start = std::time::Instant::now();
    Ok(checks::inspect(
        &catalog,
        &settings.sources,
        context.as_ref(),
        runtime,
        crate::host::online_distributions,
        |url, kind| {
            download::https::probe_until(&settings, url, kind, || {
                guard.cancelled() || start.elapsed().as_secs() >= 45
            })
        },
    ))
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod checks {
    use super::*;
    use crate::Runtime;
    use std::time::Instant;
    use wslctl_catalog::Catalog;
    use wslctl_download::Probe;
    use wslctl_storage::{GuestStep, Task};

    #[derive(Clone, Copy, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    enum Need {
        Required,
        Conditional,
        Alternative,
        Optional,
        NotRequired,
    }
    use Need::*;

    impl Need {
        fn label(self) -> &'static str {
            match self {
                Required => "当前需要",
                Conditional => "按条件需要",
                Alternative => "备用源",
                Optional => "可选组件",
                NotRequired => "当前无需",
            }
        }
    }

    pub(super) struct Context {
        origin: &'static str,
        registered: bool,
        distribution: Option<String>,
        apt: Option<AptSource>,
        sources: wslctl_engine::Sources,
        selection: Selection,
        git_pending: bool,
        codename: Option<String>,
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn context(
        catalog: &Catalog,
        choice: Option<(Option<AptSource>, Selection, bool)>,
    ) -> Option<Context> {
        let dir = crate::native::local().ok()?.join("state-v3");
        for path in ["task.lock", "pending.json"] {
            crate::host::path_check(&dir.join(path)).ok()?;
        }
        let state = crate::recovery::inspect(&dir, &crate::native::sid().ok()?, true).ok()?;
        match state.code {
            "state.pending" => Context::pending(catalog, state.task?),
            "state.idle" => {
                let (source, selected, configure) = choice?;
                Context::choice(source, selected, configure)
            }
            _ => None,
        }
    }

    impl Context {
        fn choice(source: Option<AptSource>, selected: Selection, configure: bool) -> Option<Self> {
            if !selected.valid()
                || (!configure && source == Some(AptSource::Keep))
                || (source.is_none() && configure)
            {
                return None;
            }
            Some(Self {
                origin: "selection",
                registered: configure,
                distribution: None,
                apt: source,
                sources: Default::default(),
                selection: selected,
                git_pending: false,
                codename: None,
            })
        }

        fn pending(catalog: &Catalog, task: Task) -> Option<Self> {
            wslctl_engine::plan(
                catalog,
                Some(&task.target.distro),
                task.base_user.as_deref(),
            )
            .ok()?;
            if !crate::validate_location(&task.target.location) {
                return None;
            }
            let software = task.base_user.is_some() && task.guest_step != Some(GuestStep::Check);
            Some(Self {
                origin: "pending",
                registered: task.registration.is_some(),
                distribution: task.distribution,
                apt: software.then_some(task.software.apt_source),
                sources: task.software.sources,
                selection: if software {
                    task.software.selection
                } else {
                    Selection::default()
                },
                git_pending: task.software.pending,
                codename: task.codename,
            })
        }

        fn component(&self, id: &str) -> Need {
            if self.apt.is_none() || (id == "ohmyzsh" && self.git_pending) {
                NotRequired
            } else if !self.selection.has(id) {
                Optional
            } else if id == "ohmyzsh" {
                // First installation can fall back to the bundled snapshot.
                Conditional
            } else {
                Required
            }
        }

        fn archive(&self, source: AptSource) -> Need {
            match self.apt {
                None => NotRequired,
                Some(chosen) if source == chosen => Required,
                _ => Alternative,
            }
        }
    }

    fn runtime_need(context: Option<&Context>, runtime: &Runtime) -> Need {
        if context.is_some_and(|c| c.registered)
            || matches!(runtime,Runtime::Installed(v) if *v >= crate::runtime::MINIMUM)
        {
            NotRequired
        } else if matches!(runtime, Runtime::Unknown) {
            Conditional
        } else {
            Alternative
        }
    }

    fn row(id: &str, label: &str, need: Need, ms: u64, status: &str, detail: &str) -> Value {
        json!({
            "id":id, "label":format!("{label} · {}", need.label()), "status":status,
            "requirement":need, "elapsedMs":ms, "detail":format!("{detail}（{ms} ms）"),
        })
    }

    fn wsl_list(
        runtime: &Runtime,
        context: Option<&Context>,
        online: impl FnOnce() -> crate::Result<Vec<String>>,
    ) -> Value {
        let need = match context {
            None => Conditional,
            Some(c) if c.registered => NotRequired,
            _ => Required,
        };
        let start = Instant::now();
        let (status, mut detail, names, error) = match runtime {
            Runtime::Installed(v) if *v >= crate::runtime::MINIMUM => match online() {
                Ok(names) => (
                    "ok",
                    format!(
                        "WSL 在线列表中有 {} 个 Debian 候选，{}。未下载镜像。",
                        names.len(),
                        names.join("、")
                    ),
                    Some(names),
                    None,
                ),
                Err(e) => (
                    "failed",
                    e.message.to_owned(),
                    (e.reason == "windows.wsl-online-empty").then(Vec::new),
                    Some(e.reason),
                ),
            },
            _ => (
                "unverified",
                "尚未确认 WSL 运行时已就绪，未查询发行版列表。请先完成运行时安装或更新。"
                    .to_owned(),
                None,
                None,
            ),
        };
        let selected_available = context
            .filter(|c| !c.registered)
            .and_then(|c| c.distribution.as_ref())
            .zip(names.as_ref())
            .map(|(saved, candidates)| candidates.iter().any(|n| saved.eq_ignore_ascii_case(n)));
        if selected_available == Some(false) && error.is_none() {
            detail.push_str("原选发行版现已不可用，请在续装时重新选择。");
        }
        let mut check = row(
            "wslOnline",
            "WSL · Debian 在线列表",
            need,
            start.elapsed().as_millis() as u64,
            status,
            &detail,
        );
        if let Some(available) = selected_available {
            check["selectedAvailable"] = available.into();
        }
        check["candidateCount"] = json!(names.as_ref().map(Vec::len));
        check["candidates"] = json!(names);
        if let Some(code) = error {
            check["errorCode"] = code.into();
        }
        check
    }

    struct Target {
        id: String,
        label: String,
        need: Need,
        url: Option<String>,
        method: Probe,
    }

    fn targets(catalog: &Catalog, context: Option<&Context>, release: Need) -> Vec<Target> {
        let mut targets = vec![Target {
            id: "wslRelease".into(),
            label: "GitHub · WSL 稳定版".into(),
            need: release,
            url: catalog.windows.sources.get("wslRelease").cloned(),
            method: Probe::Release,
        }];
        let code = context
            .and_then(|c| c.codename.as_deref())
            .unwrap_or("stable");
        for source in AptSource::ONLINE {
            let Some((archive, security)) = source.hosts() else {
                continue;
            };
            let name = source.label();
            for (id, label, host, repo, suffix) in [
                ("Main", "主仓库", archive, "debian", ""),
                ("Updates", "更新仓库", archive, "debian", "-updates"),
                (
                    "Security",
                    "安全仓库",
                    security,
                    "debian-security",
                    "-security",
                ),
            ] {
                targets.push(Target {
                    id: format!("{}{id}", source.id()),
                    label: format!("{name} · {label}（{code}{suffix}）"),
                    need: context.map_or(Conditional, |c| c.archive(source)),
                    url: Some(format!(
                        "https://{host}/{repo}/dists/{code}{suffix}/InRelease"
                    )),
                    method: Probe::Head,
                });
            }
        }
        let version = |id: &str| {
            catalog
                .base
                .items
                .iter()
                .find(|c| c.id == "fnm")
                .and_then(|c| c.versions.get(id))
        };
        for (id, label, url, method) in [
            (
                "ohmyzsh",
                "GitHub · Oh My Zsh",
                Some(
                    "https://github.com/ohmyzsh/ohmyzsh.git/info/refs?service=git-upload-pack"
                        .to_owned(),
                ),
                Probe::GitUploadPack,
            ),
            (
                "fnm",
                "GitHub · fnm",
                version("fnm").map(|v| {
                    format!("https://github.com/Schniz/fnm/releases/download/v{v}/fnm-linux.zip")
                }),
                Probe::Head,
            ),
            (
                "node",
                "Node.js · 版本索引",
                Some("https://nodejs.org/dist/index.json".to_owned()),
                Probe::Head,
            ),
            (
                "pnpm",
                "npm · pnpm",
                version("pnpm").map(|v| format!("https://registry.npmjs.org/pnpm/{v}")),
                Probe::Head,
            ),
        ] {
            targets.push(Target {
                id: id.into(),
                label: label.into(),
                url,
                method,
                need: context.map_or(Conditional, |c| c.component(id)),
            });
        }
        targets
    }

    type Response = std::result::Result<Vec<u8>, download::Error>;

    fn http_row(target: &Target, result: Option<Response>, ms: u64) -> Value {
        let (status, mut detail) = match &result {
            Some(Ok(_)) => (
                "ok",
                match target.method {
                    Probe::Release => "可读取并解析 WSL 稳定版信息。",
                    Probe::GitUploadPack => "Git 仓库识别成功，未克隆仓库。",
                    Probe::Head => "Windows 可达，未下载或校验文件。",
                }
                .to_owned(),
            ),
            Some(Err(download::Error::Transfer(e)))
                if target.method == Probe::Head && matches!(e.http_status, Some(405 | 501)) =>
            {
                (
                    "unverified",
                    "服务不支持 HEAD，尚未确认文件可下载。".to_owned(),
                )
            }
            Some(Err(download::Error::Transfer(e))) => ("failed", e.message().to_owned()),
            Some(Err(_)) if target.method == Probe::GitUploadPack => (
                "failed",
                "Git 服务响应无效，请检查 GitHub 访问和代理。".to_owned(),
            ),
            Some(Err(_)) => (
                "failed",
                "无法从官方清单确认受支持的下载地址或版本。".to_owned(),
            ),
            None => (
                "unverified",
                "未取得可核验的资源地址或检测未完成。".to_owned(),
            ),
        };
        if crate::offline::available()
            && target.method == Probe::GitUploadPack
            && matches!(target.need, Conditional)
        {
            detail.push_str("首次安装遇到可识别的网络故障时可用内置版。");
        }
        if target.id == "wslMsi" {
            detail.push_str("仅在选择 GitHub 备用安装包时下载。");
        }
        let mut check = row(&target.id, &target.label, target.need, ms, status, &detail);
        if let Some(Err(download::Error::Transfer(issue))) = result {
            check["causeCode"] = json!(issue.cause_code);
            if let Some(code) = issue.http_status {
                check["httpStatus"] = code.into();
                if !detail.contains(&code.to_string()) {
                    check["detail"] = format!("HTTP {code}，{detail}（{ms} ms）").into();
                }
            }
        }
        check
    }

    pub(super) fn inspect(
        catalog: &Catalog,
        sources: &wslctl_engine::Sources,
        context: Option<&Context>,
        runtime: Runtime,
        online: impl FnOnce() -> crate::Result<Vec<String>>,
        fetch: impl Fn(&str, Probe) -> Response + Sync,
    ) -> Value {
        let release = runtime_need(context, &runtime);
        let mut targets = targets(catalog, context, release);
        let mut sources = sources.clone();
        if let Some(ctx) = context {
            sources.override_with(&ctx.sources);
        }
        targets.retain_mut(|target| {
            let key = match target.id.as_str() {
                "node" => &sources.node,
                "pnpm" => &sources.pnpm,
                "ohmyzsh" => &sources.ohmyzsh,
                "fnm" => &sources.fnm,
                _ => return true,
            };
            if key.as_deref() == Some("builtin") {
                return false;
            }
            if target.id == "node" {
                target.label = format!("Node.js · {}", sources.node_url());
                target.url = Some(format!("{}/index.json", sources.node_url()))
            }
            if target.id == "pnpm"
                && let Some(url) = &mut target.url
            {
                target.label = format!("pnpm · {}", sources.pnpm_url());
                *url = url.replace("https://registry.npmjs.org", sources.pnpm_url())
            }
            true
        });
        let mut checks = vec![wsl_list(&runtime, context, online)];
        let mut next = 0;
        while next < targets.len() {
            let end = (next + 4).min(targets.len());
            let results = std::thread::scope(|scope| {
                let jobs = targets[next..end]
                    .iter()
                    .map(|target| {
                        let fetch = &fetch;
                        std::thread::Builder::new().spawn_scoped(scope, move || {
                            let start = Instant::now();
                            let result = target.url.as_deref().map(|url| fetch(url, target.method));
                            (result, start.elapsed().as_millis() as u64)
                        })
                    })
                    .collect::<Vec<_>>();
                jobs.into_iter()
                    .map(|j| j.ok()?.join().ok())
                    .collect::<Vec<_>>()
            });
            for (i, result) in (next..end).zip(results) {
                let (mut result, ms) = result.unwrap_or_default();
                if targets[i].method == Probe::Release {
                    let mut asset = None;
                    if let Some(Ok(raw)) = &result {
                        match download::msi_release(raw) {
                            Ok(release) => asset = Some(release),
                            Err(e) => result = Some(Err(e)),
                        }
                    }
                    targets.push(Target {
                        id: "wslMsi".into(),
                        label: "GitHub · WSL x64 MSI".into(),
                        need: release,
                        url: asset.map(|a| a.url),
                        method: Probe::Head,
                    });
                }
                checks.push(http_row(&targets[i], result, ms));
            }
            next = end;
        }
        let required = |status| {
            checks
                .iter()
                .filter(|r| r["requirement"] == "required" && r["status"] == status)
                .count()
        };
        let summary = match context {
            None => "没有可核实的安装计划，以下各项按条件列出。".to_owned(),
            Some(c) => {
                let plan = if c.origin == "pending" {
                    "待办任务"
                } else {
                    "已选配置"
                };
                let keep = if c.apt == Some(AptSource::Keep) {
                    "保留实例原有源，未探测私有配置。"
                } else {
                    ""
                };
                format!(
                    "按{plan}，当前需要的项目中 {} 项失败，{} 项未证实。{keep}",
                    required("failed"),
                    required("unverified")
                )
            }
        };
        checks[0]["detail"] = format!(
            "{}\n    {summary}",
            checks[0]["detail"].as_str().unwrap_or_default()
        )
        .into();
        json!({"checks":checks, "scope":"windows", "context":context.map_or("unknown", |c|c.origin),
            "summary":summary, "note":"仅检查 Windows 端可达性，未验证镜像下载、WSL 内网络或 APT 签名。"})
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::Mutex;

        fn release() -> Vec<u8> {
            let msi = download::bundled_msi();
            json!({"tag_name":"3.0.5","prerelease":false,"draft":false,"assets":[{"name":"wsl.3.0.5.0.x64.msi","browser_download_url":msi.url,
            "size":msi.size,"digest":format!("sha256:{}",msi.sha256)}]}).to_string().into_bytes()
        }

        fn check<'a>(report: &'a Value, id: &str) -> &'a Value {
            report["checks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .unwrap()
        }

        #[test]
        fn only_wsl_lists_debian_and_only_git_and_release_use_get() {
            let c = Catalog::embedded().unwrap();
            let called = Mutex::new(Vec::new());
            let report = inspect(
                &c,
                &Default::default(),
                None,
                Runtime::Installed([2, 5, 9]),
                || Ok(vec!["Debian".into()]),
                |url, method| {
                    called.lock().unwrap().push((url.to_owned(), method));
                    match method {
                        Probe::Release => Ok(release()),
                        Probe::GitUploadPack => Err(download::Error::Metadata),
                        Probe::Head => Err(Transfer::http(405).into()),
                    }
                },
            );
            let calls = called.into_inner().unwrap();
            assert_eq!(calls.len(), 24);
            assert!(calls.iter().all(|(u, kind)| {
                u.starts_with("https://")
                    && match kind {
                        Probe::Release => *u == c.windows.sources["wslRelease"],
                        Probe::GitUploadPack => {
                            u.ends_with("ohmyzsh.git/info/refs?service=git-upload-pack")
                        }
                        Probe::Head => {
                            u.ends_with("InRelease")
                                || u.ends_with(".msi")
                                || u.ends_with(".zip")
                                || u.ends_with("index.json")
                                || u.contains("npmjs.org/pnpm/")
                        }
                    }
            }));
            assert_eq!(
                calls
                    .iter()
                    .filter(|(_, kind)| *kind != Probe::Head)
                    .count(),
                2
            );
            let list = check(&report, "wslOnline");
            assert_eq!(list["candidateCount"], 1);
            assert_eq!(list["candidates"], json!(["Debian"]));
            assert_eq!(list["status"], "ok");
            assert_eq!(check(&report, "ohmyzsh")["status"], "failed");
            assert_eq!(check(&report, "wslMsi")["status"], "unverified");
            assert_eq!(check(&report, "wslMsi")["httpStatus"], 405);
            assert!(report["checks"].as_array().unwrap().iter().all(|c| {
                let expected = match c["id"].as_str() {
                    Some("wslRelease" | "wslMsi") => "notRequired",
                    _ => "conditional",
                };
                c["requirement"] == expected && c["elapsedMs"].is_u64()
            }));
        }

        #[test]
        fn preflight_honors_saved_overrides_and_excludes_embedded_downloads() {
            let catalog = Catalog::embedded().unwrap();
            let mut context = Context::choice(
                Some(AptSource::Tuna),
                Selection::parse("pnpm").unwrap(),
                false,
            )
            .unwrap();
            context.sources.node = Some("huawei".into());
            let prefs = wslctl_engine::Sources {
                fnm: Some("builtin".into()),
                ohmyzsh: Some("builtin".into()),
                pnpm: Some("builtin".into()),
                node: Some("builtin".into()),
                ..Default::default()
            };
            let report = inspect(
                &catalog,
                &prefs,
                Some(&context),
                Runtime::Unknown,
                || panic!(),
                |_, _| Ok(vec![]),
            );
            let rows = report["checks"].as_array().unwrap();
            for id in ["fnm", "ohmyzsh", "pnpm"] {
                assert!(!rows.iter().any(|r| r["id"] == id));
            }
            assert_eq!(check(&report, "tunaMain")["requirement"], "required");
            assert!(
                check(&report, "node")["label"]
                    .as_str()
                    .unwrap()
                    .contains("huaweicloud")
            );
        }

        #[test]
        fn unavailable_runtime_never_queries_online_list_or_guesses_msi_address() {
            let c = Catalog::embedded().unwrap();
            let selected = Context::choice(
                Some(AptSource::Ustc),
                Selection::parse("pnpm").unwrap(),
                false,
            );
            let report = inspect(
                &c,
                &Default::default(),
                selected.as_ref(),
                Runtime::BootstrapPrompt,
                || panic!(),
                |_, kind| {
                    if kind == Probe::Release {
                        Err(Transfer::http(403).into())
                    } else {
                        Ok(vec![])
                    }
                },
            );
            assert_eq!(check(&report, "wslOnline")["status"], "unverified");
            assert!(check(&report, "wslOnline")["candidateCount"].is_null());
            assert_eq!(check(&report, "wslRelease")["httpStatus"], 403);
            assert_eq!(check(&report, "wslMsi")["status"], "unverified");
            for id in ["wslRelease", "wslMsi"] {
                assert_eq!(check(&report, id)["requirement"], "alternative");
            }
            for id in [
                "ustcMain",
                "ustcUpdates",
                "ustcSecurity",
                "fnm",
                "node",
                "pnpm",
            ] {
                assert_eq!(check(&report, id)["requirement"], "required", "{id}");
            }
            assert_eq!(
                check(&report, "officialSecurity")["requirement"],
                "alternative"
            );
            assert_eq!(check(&report, "ohmyzsh")["requirement"], "optional");
        }

        #[test]
        fn unavailable_platform_skips_the_online_command() {
            for state in [
                Runtime::Installed([2, 5, 8]),
                Runtime::Unknown,
                Runtime::BootstrapPrompt,
            ] {
                let row = wsl_list(&state, None, || panic!("must not run wsl"));
                assert_eq!(row["status"], "unverified");
                assert!(row["candidateCount"].is_null());
            }
        }

        #[test]
        fn failed_list_does_not_claim_zero_unless_empty_was_confirmed() {
            for (reason, count) in [
                ("windows.wsl-online-empty", json!(0)),
                ("windows.wsl-online-timeout", Value::Null),
                ("windows.wsl-source", Value::Null),
            ] {
                let check = wsl_list(&Runtime::Installed([2, 5, 9]), None, || {
                    Err(crate::Failure::new("import", reason, "无法确认候选"))
                });
                assert_eq!(check["status"], "failed");
                assert_eq!(check["errorCode"], reason);
                assert_eq!(check["candidateCount"], count);
            }
        }

        #[test]
        fn task_only_changes_roles_and_validated_suite_never_exports_private_fields() {
            let c = Catalog::embedded().unwrap();
            let mut task = Task::new(
                wslctl_storage::Target {
                    distro: "LocalName".into(),
                    location: r"D:\WSL\LocalName".into(),
                },
                "owner".into(),
            );
            task.phase = wslctl_storage::Phase::Verify;
            task.registration = Some("private-guid".into());
            task.base_user = Some("private-user".into());
            task.software.apt_source = AptSource::Official;
            task.codename = Some("trixie".into());
            task.version_id = Some("13".into());
            task.runtime = Some([2, 4, 5]);
            task.validate("owner").unwrap();
            let context = Context::pending(&c, task.clone()).unwrap();
            let report = inspect(
                &c,
                &Default::default(),
                Some(&context),
                Runtime::Installed([2, 4, 5]),
                || Ok(vec!["Debian".into()]),
                |url, method| {
                    if url.ends_with("InRelease") {
                        assert!(url.contains("dists/trixie"));
                    }
                    if method == Probe::Release {
                        Ok(release())
                    } else {
                        Ok(vec![])
                    }
                },
            );
            assert_eq!(report["context"], "pending");
            assert_eq!(check(&report, "wslOnline")["requirement"], "notRequired");
            assert_eq!(check(&report, "wslRelease")["requirement"], "notRequired");
            assert_eq!(check(&report, "wslMsi")["requirement"], "notRequired");
            assert_eq!(check(&report, "officialUpdates")["requirement"], "required");
            assert_eq!(check(&report, "ustcMain")["requirement"], "alternative");
            assert!(!report.to_string().contains("private"));
            assert!(!report.to_string().contains("LocalName"));
            task.guest_step = Some(GuestStep::Check);
            let context = Context::pending(&c, task).unwrap();
            assert!(matches!(context.archive(AptSource::Official), NotRequired));
            assert!(matches!(context.component("node"), NotRequired));
        }

        #[test]
        fn a_windows_only_draft_needs_the_list_but_no_guest_downloads() {
            let c = Context::choice(None, Selection::default(), false).unwrap();
            assert!(matches!(c.archive(AptSource::Ustc), NotRequired));
            assert!(matches!(c.component("fnm"), NotRequired));
            let list = wsl_list(&Runtime::Installed([3, 0, 5]), Some(&c), || {
                Ok(vec!["Debian".into()])
            });
            assert_eq!(list["requirement"], "required");
        }
        #[test]
        fn previous_distribution_never_substitutes_for_the_live_list() {
            let mut context =
                Context::choice(Some(AptSource::Official), Selection::default(), false).unwrap();
            context.distribution = Some("Debian-12".into());
            let check = wsl_list(&Runtime::Installed([2, 5, 9]), Some(&context), || {
                Ok(vec!["Debian".into(), "Debian-13".into()])
            });
            assert_eq!(check["selectedAvailable"], false);
            assert_eq!(check["candidateCount"], 2);
            assert_eq!(check["candidates"], json!(["Debian", "Debian-13"]));
            assert!(!check.to_string().contains("Debian-12"));
        }
        #[test]
        fn compare_runtime_and_avoid_claiming_a_private_mirror_was_probed() {
            let c = Context::choice(Some(AptSource::Keep), Selection::default(), true).unwrap();
            let runtime = Runtime::Installed([2, 4, 5]);
            assert!(matches!(runtime_need(Some(&c), &runtime), NotRequired));
            assert!(matches!(c.archive(AptSource::Official), Alternative));
            assert!(matches!(c.archive(AptSource::Ustc), Alternative));
            let c =
                Context::choice(Some(AptSource::Official), Selection::default(), false).unwrap();
            assert!(matches!(runtime_need(Some(&c), &runtime), Alternative));
            assert!(matches!(
                runtime_need(Some(&c), &Runtime::Unknown),
                Conditional
            ));
            assert!(matches!(
                runtime_need(None, &Runtime::Installed([2, 5, 9])),
                NotRequired
            ));
            assert!(matches!(
                runtime_need(Some(&c), &Runtime::Installed([3, 0, 5])),
                NotRequired
            ));
        }
        #[test]
        fn context_stays_on_the_worker() {
            let mut error = Transfer::http(429);
            error.attempt = 3;
            remember("wslRelease", error);
            assert_eq!(last_failure().unwrap()["causeCode"], "http");
            assert_eq!(last_failure().unwrap()["httpStatus"], 429);
            assert_eq!(std::thread::spawn(last_failure).join().unwrap(), None);
        }
    }
}
