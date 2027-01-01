//! Instance names are local to the GUI. Never forward them to the diagnostic journal.
use std::sync::{OnceLock, mpsc::Sender};
static SINK: OnceLock<Sender<Event>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    AptFailure(wslctl_protocol::AptResult),
    AptPlan(Vec<String>),
    AptPackages {
        stage: &'static str,
        names: Vec<&'static str>,
    },
    Waiting {
        seconds: u64,
    },
    Attempt(u64),
    Plan(Vec<i32>),
    Targets(Vec<String>),
    Work {
        completed: usize,
        total: usize,
        item: Option<usize>,
        label: &'static str,
    },
    Item {
        index: usize,
        status: &'static str,
    },
    Batch {
        index: usize,
        count: usize,
    },
    Stage(&'static str),
    Detail {
        id: &'static str,
        status: &'static str,
    },
    Version {
        id: &'static str,
        version: String,
    },
    Download {
        received: u64,
        total: Option<u64>,
    },
    Component {
        index: usize,
        check: bool,
    },
}
// The CLI observer must not set SINK. active() selects GUI-only callbacks.
static CLI: OnceLock<fn(&Event)> = OnceLock::new();
pub fn observe_cli(observer: fn(&Event)) {
    let _ = CLI.set(observer);
}

pub fn connect(sender: Sender<Event>) {
    let _ = SINK.set(sender);
}
pub fn active() -> bool {
    SINK.get().is_some()
}
#[cfg(test)]
thread_local! {
    static CAPTURE:std::cell::RefCell<Option<Vec<Event>>>=const{std::cell::RefCell::new(None)};
}
#[cfg(test)]
pub(crate) fn capture(f: impl FnOnce()) -> Vec<Event> {
    CAPTURE.with(|slot| slot.replace(Some(Vec::new())));
    f();
    CAPTURE.with(|slot| slot.take().unwrap())
}
// A background picker probe can outlive the page that requested it. Its
// events must not leak into the progress or journal of a concurrent job.
#[cfg(all(windows, target_arch = "x86_64"))]
thread_local! { pub(crate) static PICKER_PROBE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)}; }
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn probe<T>(run: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            PICKER_PROBE.set(self.0);
        }
    }
    let _restore = Restore(PICKER_PROBE.replace(true));
    run()
}

pub fn send(e: Event) {
    #[cfg(all(windows, target_arch = "x86_64"))]
    if PICKER_PROBE.get() {
        return;
    }
    #[cfg(test)]
    CAPTURE.with(|slot| {
        if let Some(events) = slot.borrow_mut().as_mut() {
            events.push(e.clone())
        }
    });
    #[cfg(any(test, all(windows, target_arch = "x86_64")))]
    if !matches!(
        e,
        Event::Targets(_) | Event::Work { .. } | Event::Item { .. }
    ) {
        crate::diagnostics::progress(&e);
    }
    if let Some(observer) = CLI.get() {
        observer(&e);
    }
    if let Some(tx) = SINK.get() {
        let _ = tx.send(e);
    }
}
pub(crate) const COMPONENTS: [&str; 8] =
    ["apt", "user", "wsl", "git", "zsh", "ssh", "docker", "fnm"];
const COMPONENT_LABELS: [&str; 8] = [
    "APT 与基础软件包",
    "日常账号与项目目录",
    "默认用户与 systemd",
    "Git",
    "Zsh 与所选插件",
    "OpenSSH 服务",
    "Docker 与所选扩展",
    "fnm 与所选运行时",
];
const DETAILS: &[(&str, &str)] = &[
    ("account-create", "创建并核验日常用户"),
    ("account-ready", "已核验账号绑定与默认登录配置"),
    ("apt-install", "安装软件包，等待 APT 进度"),
    ("apt-error", "软件包管理器报告处理失败"),
    ("apt-deferred", "暂缓安装"),
    ("apt-tools", "安装选中的常用工具"),
    ("account-probe", "检查 Debian 用户名与用户组"),
    ("apt-preflight", "检查 APT 软件源和密钥环"),
    ("apt-keyring-pgp", "核验 Debian 归档密钥环（.pgp）"),
    ("apt-keyring-gpg", "核验 Debian 归档密钥环（.gpg）"),
    ("apt-default-found", "发现 0000debian.sources，核对默认源"),
    (
        "apt-default-absent",
        "已确认默认源文件 0000debian.sources 不存在",
    ),
    ("apt-main", "检查 Debian 主仓库"),
    ("apt-updates", "检查 Debian 更新仓库"),
    ("apt-security", "检查 Debian 安全仓库"),
    ("apt-backup", "备份原 APT 软件源"),
    ("apt-backed-up", "已保存原 APT 软件源和恢复记录"),
    (
        "apt-default-removed",
        "已移除 Debian 默认源 0000debian.sources",
    ),
    ("apt-commit", "启用已核验的 APT 软件源"),
    ("apt-committed", "已核验 APT 软件源切换结果"),
    ("apt-rollback", "恢复原 APT 软件源"),
    ("apt-refresh", "刷新 APT 索引"),
    ("apt-candidates", "核对软件包候选版本"),
    ("apt-upgrade", "升级 Debian 软件包"),
    ("apt-fetch", "下载 APT 软件包"),
    ("apt-unpack", "解包 APT 软件包"),
    ("apt-configure", "配置 APT 软件包"),
    ("omz-github", "从 GitHub 获取 Oh My Zsh"),
    ("omz-builtin", "使用内置 Oh My Zsh 快照"),
    ("fnm-builtin", "读取 fnm 内置离线包"),
    ("fnm-verify", "校验并安装 fnm"),
    ("fnm-download", "从 GitHub 下载 fnm"),
    ("node-install", "安装 Node.js LTS"),
    ("pnpm-install", "从 npm 安装 pnpm"),
];

// Generate package IDs only from the embedded catalog, never from guest text.
fn packages() -> &'static [(String, String)] {
    static PACKAGES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    PACKAGES.get_or_init(|| {
        let Ok(catalog) = wslctl_catalog::Catalog::embedded() else {
            return vec![];
        };
        catalog
            .base
            .items
            .into_iter()
            .flat_map(|c| c.packages)
            .flat_map(|name| {
                [
                    (format!("pkg-{name}"), format!("处理软件包 {name}")),
                    (format!("installed-{name}"), format!("已安装 {name}")),
                ]
            })
            .collect()
    })
}
/// Resolve only package rows generated from the catalog. User text is never
/// interpreted as a package or a state transition.
pub fn pending_package(label: &str) -> Option<&'static str> {
    packages()
        .iter()
        .find(|(_, name)| name == label)
        .and_then(|(id, _)| id.strip_prefix("pkg-"))
}

pub fn detail_label(id: &str) -> &'static str {
    if let Some(index) = COMPONENTS.iter().position(|&key| key == id) {
        return COMPONENT_LABELS[index];
    }
    if let Some((_, label)) = DETAILS.iter().find(|(key, _)| *key == id) {
        return label;
    }
    packages()
        .iter()
        .find(|(key, _)| key == id)
        .map_or("未知步骤", |(_, label)| label.as_str())
}
pub(crate) fn detail_id(id: &str) -> Option<&'static str> {
    DETAILS
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(key, _)| *key)
        .or_else(|| {
            packages()
                .iter()
                .find(|(key, _)| key == id)
                .map(|(key, _)| key.as_str())
        })
}
pub fn package_label(pkg: &str) -> Option<&'static str> {
    let id = detail_id(&format!("pkg-{pkg}"))?;
    Some(detail_label(id))
}

pub fn apt_stage(stage: &str) -> &'static str {
    match stage {
        "apt-fetch" => "正在下载",
        "apt-install" => "正在安装",
        "apt-unpack" => "正在解包",
        "apt-configure" => "配置中",
        "apt-error" => "失败",
        "apt-deferred" => "已暂缓",
        _ => "等待处理",
    }
}

pub(crate) fn apt_event(stage: &str, targets: &str) -> Option<Event> {
    let stage = detail_id(stage)?;
    if !matches!(
        stage,
        "apt-install" | "apt-fetch" | "apt-unpack" | "apt-configure" | "apt-error" | "apt-deferred"
    ) {
        return None;
    }
    let mut names = Vec::new();
    for raw in targets.split(',') {
        let name = detail_id(&format!("pkg-{raw}"))?.strip_prefix("pkg-")?;
        if names.len() >= 32 || names.contains(&name) {
            return None;
        }
        names.push(name);
    }
    Some(Event::AptPackages { stage, names })
}

/// Component selection and the bound attempt provide the evidence for this
/// report. Never reconstruct an error using the last displayed progress row.
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) fn package_results(components: &serde_json::Value) -> serde_json::Value {
    use serde_json::json;
    let rows = components
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let apt = row["apt"].as_object()?;
            let status = if row["status"] == "verified" {
                "recovered"
            } else {
                row["status"].as_str()?
            };
            let phase = match apt.get("reason")?.as_str()? {
                "apt-removal" => "simulate",
                "apt-cache" => "cache",
                "apt-missing" if row["id"] != "git" => "candidate",
                _ => "download",
            };
            Some(
                json!({"component":row["id"], "status":status, "phase":phase,
            "targets":apt.get("targets"), "failedPackage":apt.get("failedPackage"),
            "reason":apt.get("reason"), "blockedBy":row["blockedBy"]}),
            )
        })
        .collect::<Vec<_>>();
    json!(rows)
}

pub fn component(line: &[u8]) -> Option<Event> {
    let raw = std::str::from_utf8(line)
        .ok()?
        .trim_end()
        .strip_prefix("wslctl:")?;
    let (phase, id) = raw.split_once(':')?;
    if phase == "apt" {
        let (stage, targets) = id.split_once(':')?;
        // Deferrals come from a host choice after receipt verification.
        if stage == "apt-deferred" {
            return None;
        }
        return apt_event(stage, targets);
    }
    if phase == "download" {
        let (done, size) = id.split_once(':')?;
        if ![done, size]
            .iter()
            .all(|v| v.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let received = done.parse::<u64>().ok()?;
        let total = size.parse::<u64>().ok()?;
        if received > 4 << 30 || total > 4 << 30 || (total > 0 && received > total) {
            return None;
        }
        return Some(Event::Download {
            received,
            total: (total > 0).then_some(total),
        });
    }
    if phase == "version" {
        let (name, v) = id.split_once(':')?;
        let id = ["fnm", "node", "pnpm"].into_iter().find(|i| *i == name)?;
        let parsed = semver::Version::parse(v).ok()?;
        if !parsed.pre.is_empty() || !parsed.build.is_empty() || v.len() > 30 {
            return None;
        }
        return Some(Event::Version {
            id,
            version: v.into(),
        });
    }
    if phase == "detail" {
        return Some(Event::Detail {
            id: detail_id(id)?,
            status: "detail",
        });
    }
    let index = COMPONENTS.iter().position(|s| *s == id)?;
    match phase {
        "done" => Some(Event::Detail {
            id: COMPONENTS[index],
            status: "done",
        }),
        "verified" => Some(Event::Detail {
            id: COMPONENTS[index],
            status: "verified",
        }),
        "prepare" if index < 3 => Some(Event::Component {
            index,
            check: false,
        }),
        "finish" if index == 0 || index >= 3 => Some(Event::Component {
            index,
            check: false,
        }),
        "check" => Some(Event::Component { index, check: true }),
        _ => None,
    }
}
#[test]
fn component_lines_are_filtered() {
    for id in [
        "apt-main",
        "omz-github",
        "pkg-zsh",
        "installed-apt-no-such-package",
        "installed-curl",
    ] {
        let event = component(format!("wslctl:detail:{id}").as_bytes());
        if id == "installed-apt-no-such-package" {
            assert!(event.is_none());
        } else {
            assert_eq!(
                event,
                Some(Event::Detail {
                    id,
                    status: "detail"
                })
            );
            assert_ne!(detail_label(id), "未知步骤");
        }
    }
    assert_eq!(
        component(b"wslctl:done:apt"),
        Some(Event::Detail {
            id: "apt",
            status: "done"
        })
    );
    assert_eq!(
        component(b"wslctl:verified:git"),
        Some(Event::Detail {
            id: "git",
            status: "verified"
        })
    );
    assert_eq!(
        component(b"wslctl:prepare:apt\r"),
        Some(Event::Component {
            index: 0,
            check: false
        })
    );
    assert_eq!(
        component(b"wslctl:check:fnm"),
        Some(Event::Component {
            index: 7,
            check: true
        })
    );
    for line in [
        "raw error",
        "wslctl:prepare:fnm",
        "wslctl:check:user extra",
        "wslctl:finish:user",
        "wslctl:verified:pkg-git",
        "wslctl:detail:pkg-token",
        "wslctl:detail:apt-refresh:secret",
    ] {
        assert!(component(line.as_bytes()).is_none())
    }
}

#[cfg(any(test, windows))]
pub(crate) fn work(completed: usize, total: usize, item: Option<usize>, label: &'static str) {
    send(Event::Work {
        completed,
        total,
        item,
        label,
    });
}

#[test]
fn only_bounded_artifact_progress_is_displayed() {
    assert_eq!(
        component(b"wslctl:download:42:0"),
        Some(Event::Download {
            received: 42,
            total: None
        })
    );
    assert!(matches!(
        component(b"wslctl:version:node:26.1.0"),
        Some(Event::Version { .. })
    ));
    for msg in [
        "download:1:-2",
        "download:10:8",
        "download:99999999999:0",
        "download:0:1:2",
        "version:node:26.1.0+secret",
        "version:git:1.2.3",
    ] {
        assert!(component(format!("wslctl:{msg}").as_bytes()).is_none());
    }
}

#[test]
fn package_events_are_atomic_and_cannot_authorize_a_skip() {
    assert_eq!(
        component(b"wslctl:apt:apt-fetch:docker.io,containerd"),
        Some(Event::AptPackages {
            stage: "apt-fetch",
            names: vec!["docker.io", "containerd"]
        })
    );
    assert!(matches!(
        component(b"wslctl:apt:apt-configure:openssh-server"),
        Some(Event::AptPackages {
            stage: "apt-configure",
            ..
        })
    ));
    for bad in [
        "apt-deferred:git",
        "apt-fetch:git,git",
        "apt-install:git,unknown",
        "apt-unpack:git:token",
        "apt-error:",
        "fnm-install:curl",
    ] {
        assert!(
            component(format!("wslctl:apt:{bad}").as_bytes()).is_none(),
            "{bad}"
        );
    }
}

#[test]
fn package_report_preserves_multiple_chosen_deferrals_and_recoveries() {
    use serde_json::json;
    let rows = package_results(&json!([
        {"id":"compose","status":"deferred","apt":{"targets":["docker-compose"],"failedPackage":"docker-compose","reason":"apt-timeout"}},
        {"id":"ssh","status":"deferred","apt":{"targets":["openssh-server","iproute2"],"failedPackage":null,"reason":"apt-network"}},
        {"id":"htop","status":"verified","apt":{"targets":["htop"],"failedPackage":"htop","reason":"apt-missing"}},
        {"id":"node","status":"blocked","blockedBy":["fnm"]}
    ]));
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["failedPackage"], "docker-compose");
    assert_eq!(rows[1]["targets"], json!(["openssh-server", "iproute2"]));
    assert!(rows[1]["failedPackage"].is_null());
    assert_eq!(rows[2]["status"], "recovered");
}
