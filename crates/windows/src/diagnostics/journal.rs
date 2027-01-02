//! Version 2 keeps the original fields and adds typed context. Diagnostic
//! files are untrusted input when read back. Never include free-form values.
use super::*;
use crate::progress::{COMPONENTS, detail_id};
use std::path::PathBuf;
use wslctl_download::Transfer;
use wslctl_engine::AptSource;

pub(super) const SEGMENT_MAX: u64 = 128 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub(super) enum Level {
    Info,
    Warn,
    Error,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Source {
    WslRelease,
    WslMsi,
    WslLocalMsi,
    DebianRelease,
    Distributions,
    DebianImage,
    WslNative,
    DebianApt,
    AptKeep,
    AptUstc,
    AptOfficial,
    AptTuna,
    AptAliyun,
    AptTencent,
    AptHuawei,
    OhMyZsh,
    Fnm,
    Node,
    Npm,
}
pub(super) fn stage_source(step: &str) -> Option<Source> {
    use Source::*;
    match step {
        "从 GitHub 查询 WSL 稳定版本" => Some(WslRelease),
        "下载 Microsoft WSL 安装包" | "从 GitHub 下载 Microsoft WSL x64 MSI" => {
            Some(WslMsi)
        }
        "读取本地 WSL x64 MSI" => Some(WslLocalMsi),
        "通过微软安装 WSL 运行时（不安装发行版）" | "本机 WSL 低于 2.5.9，正在通过微软更新" => {
            Some(WslNative)
        }
        "查询 Debian 稳定版代号" => Some(DebianRelease),
        "读取 Microsoft 发行版清单" => Some(Distributions),
        "下载 Debian 发行版镜像" => Some(DebianImage),
        "使用 WSL 下载并安装 Debian"
        | "通过 WSL 安装所选发行版"
        | "检查 WSL 发行版来源"
        | "从微软 WSL 查询可安装发行版"
        | "等待选择 Debian 发行版"
        | "核验 Debian 注册信息" => Some(WslNative),
        "omz-github" => Some(OhMyZsh),
        "fnm-download" => Some(Fnm),
        "node-install" => Some(Node),
        "pnpm-install" => Some(Npm),
        "apt" | "等待 APT 修复确认" | "检查目标实例包管理器" | "修复目标实例包管理器" => {
            Some(DebianApt)
        }
        s if s.starts_with("apt-") || s.starts_with("pkg-") || s.starts_with("installed-") => {
            Some(DebianApt)
        }
        _ => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Distro {
    pub(super) codename: String,
    pub(super) version_id: String,
}
fn valid_code(code: &str) -> bool {
    matches!(
        code,
        "bullseye" | "bookworm" | "trixie" | "forky" | "duke" | "unknown"
    )
}
fn valid_version(id: &str) -> bool {
    id == "unknown"
        || (id.len() <= 10
            && id
                .split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
}

fn utc(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64).map_or_else(String::new, |ts| {
        ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    })
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Online {
    pub(super) elapsed_ms: u64,
    pub(super) candidate_count: Option<u32>,
}

fn option_id(id: &str) -> bool {
    wslctl_engine::SOFTWARE.iter().any(|o| o.id == id)
}
fn valid_cause(s: &str) -> bool {
    matches!(
        s,
        "network"
            | "apt-network"
            | "apt-cache"
            | "apt-missing"
            | "apt-timeout"
            | "apt-mirror"
            | "mirror-conflict"
            | "apt-removal"
            | "builtin"
            | "no-git"
            | "cache"
            | "baseline"
            | "switch"
            | "install"
            | "stalled"
            | "paused"
            | "integrity"
    )
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct ComponentResult {
    pub(super) id: String,
    pub(super) status: String,
    pub(super) offline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) apt: Option<wslctl_engine::AptAttempt>,
    reason: Option<String>,
    blocked_by: Vec<String>,
}
impl ComponentResult {
    pub(super) fn valid(&self) -> bool {
        option_id(&self.id)
            && self
                .apt
                .as_ref()
                .is_none_or(wslctl_engine::AptAttempt::valid)
            && matches!(self.status.as_str(), "verified" | "deferred" | "blocked")
            && self.reason.as_deref().is_none_or(valid_cause)
            && self.blocked_by.len() <= wslctl_engine::SOFTWARE.len()
            && self.blocked_by.iter().all(|s| option_id(s))
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "event", rename_all = "camelCase")]
pub(super) enum Artifact {
    Version {
        id: String,
        version: String,
    },
    Route {
        mode: String,
        sources: wslctl_engine::Sources,
    },
    Issue {
        id: String,
        cause: String,
        offline: bool,
    },
}
impl Artifact {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Version { id, version } => {
                matches!(id.as_str(), "fnm" | "node" | "pnpm")
                    && version.len() <= 30
                    && semver::Version::parse(version)
                        .is_ok_and(|v| v.pre.is_empty() && v.build.is_empty())
            }
            Self::Route { mode, sources } => {
                matches!(mode.as_str(), "system" | "manual" | "direct" | "unknown")
                    && sources.valid()
            }
            Self::Issue { id, cause, .. } => option_id(id) && valid_cause(cause),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) artifact: Option<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) software_results: Vec<ComponentResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) schema_version: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) level: Option<Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sequence: Option<u64>,
    pub(super) started_ms: u64,
    pub(super) elapsed_ms: u64,
    pub(super) operation: String,
    pub(super) step: String,
    pub(super) value: Option<u64>,
    pub(super) error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) ohmyzsh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) detail_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) source_id: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) apt_source: Option<AptSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) attempt: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) bytes_received: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) bytes_total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) transfer: Option<Transfer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) apt_result: Option<wslctl_protocol::AptResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) guest_health: Option<crate::health::Health>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) distro: Option<Distro>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) distribution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) runtime: Option<[u32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) online: Option<Online>,
}
impl Row {
    pub(super) fn valid(&self) -> bool {
        let identifier = |s: &String| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit());
        self.artifact.as_ref().is_none_or(Artifact::valid)
            && self.software_results.len() <= wslctl_engine::SOFTWARE.len()
            && self.software_results.iter().all(ComponentResult::valid)
            && self.schema_version.is_none_or(|v| v == 2)
            && (self.guest_health.is_none()
                || self.step == "finish"
                    && matches!(
                        self.operation.as_str(),
                        "inspect-guest" | "repair-guest" | "install" | "resume" | "configure"
                    ))
            && self.apt_result.as_ref().is_none_or(|r| {
                self.step == "finish" && self.error.starts_with("base.apt.") && r.valid()
            })
            && self
                .distribution
                .as_deref()
                .is_none_or(wslctl_storage::valid_distribution)
            && self.run_id.as_ref().is_none_or(identifier)
            && self.task_id.as_ref().is_none_or(identifier)
            && self
                .timestamp
                .as_ref()
                .is_none_or(|t| *t == utc(self.started_ms.saturating_add(self.elapsed_ms)))
            && self
                .detail_id
                .as_deref()
                .is_none_or(|id| detail_id(id).is_some() || COMPONENTS.contains(&id))
            && self
                .distro
                .as_ref()
                .is_none_or(|d| valid_code(&d.codename) && valid_version(&d.version_id))
    }
}

fn key(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))[..24].to_owned()
}
fn segment(dir: &Path, prefix: &str, part: u64) -> std::io::Result<File> {
    let file = tempfile::Builder::new()
        .prefix(&format!("{prefix}-{part:08}-"))
        .suffix(".jsonl")
        .tempfile_in(dir)?
        .keep()
        .map_err(|e| e.error)?;
    Ok(file.0)
}
pub(crate) struct Journal {
    pub(super) artifact: Option<Artifact>,
    pub(super) software_results: Vec<ComponentResult>,
    last_download_ms: u64,
    next_download: u64,
    pub(super) ohmyzsh: Option<String>,
    file: File,
    dir: PathBuf,
    prefix: String,
    segment: u64,
    bytes: u64,
    start: Instant,
    pub(super) started_ms: u64,
    op: String,
    sequence: u64,
    task_id: Option<String>,
    run_id: String,
    distro: Option<Distro>,
    pub(super) distribution: Option<String>,
    pub(super) runtime: Option<[u32; 3]>,
    pub(super) online: Option<Online>,
    detail_id: Option<&'static str>,
    source_id: Option<Source>,
    apt_source: Option<AptSource>,
    attempt: Option<u8>,
    bytes_received: Option<u64>,
    bytes_total: Option<u64>,
    transfer: Option<Transfer>,
    pub(super) apt_result: Option<wslctl_protocol::AptResult>,
    pub(super) guest_health: Option<crate::health::Health>,
}
impl Journal {
    pub(super) fn new(dir: &Path, op: &str) -> std::io::Result<Self> {
        let started_ms = now();
        fs::create_dir_all(dir)?;
        let random = tempfile::Builder::new()
            .prefix("run-")
            .rand_bytes(18)
            .tempfile_in(dir)?;
        let run_id = key(random
            .path()
            .file_name()
            .unwrap_or_default()
            .as_encoded_bytes());
        let prefix = format!("{started_ms}-{run_id}");
        let file = segment(dir, &prefix, 0)?;
        Ok(Self {
            artifact: None,
            software_results: vec![],
            last_download_ms: 0,
            next_download: 0,
            ohmyzsh: None,
            file,
            dir: dir.to_owned(),
            prefix,
            segment: 0,
            bytes: 0,
            start: Instant::now(),
            started_ms,
            op: op.into(),
            sequence: 0,
            task_id: None,
            run_id,
            distro: None,
            distribution: None,
            runtime: None,
            online: None,
            detail_id: None,
            source_id: None,
            apt_source: None,
            attempt: None,
            bytes_received: None,
            bytes_total: None,
            transfer: None,
            guest_health: None,
            apt_result: None,
        })
    }
    pub(super) fn sync(&self) {
        if self.file.sync_data().is_err() {
            INCOMPLETE.store(true, Ordering::Relaxed);
        }
    }
    pub(super) fn bind(&mut self, started_ns: u64) {
        if started_ns != 0 {
            self.task_id = Some(key(&started_ns.to_le_bytes()));
            self.push("task.bound", None, "")
        }
    }
    pub(super) fn distro(&mut self, code: &str, version_id: &str) {
        self.distro = Some(Distro {
            codename: if valid_code(code) { code } else { "unknown" }.into(),
            version_id: if valid_version(version_id) {
                version_id
            } else {
                "unknown"
            }
            .into(),
        });
        self.push("distro.version", None, "")
    }
    pub(super) fn apt_source(&mut self, source: AptSource) {
        if self.apt_source != Some(source) {
            self.apt_source = Some(source);
            self.push("apt.source", None, "");
        }
    }
    fn source(&self, step: &str) -> Option<Source> {
        if self.source_id == Some(Source::DebianApt) || step == "apt.source" {
            return Some(match self.apt_source {
                Some(AptSource::Ustc) => Source::AptUstc,
                Some(AptSource::Official) => Source::AptOfficial,
                Some(AptSource::Tuna) => Source::AptTuna,
                Some(AptSource::Aliyun) => Source::AptAliyun,
                Some(AptSource::Tencent) => Source::AptTencent,
                Some(AptSource::Huawei) => Source::AptHuawei,
                Some(AptSource::Keep) => Source::AptKeep,
                None => Source::DebianApt,
            });
        }
        self.source_id
    }
    fn write(&mut self, row: &Row) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(row)?;
        line.push(b'\n');
        if self.bytes + line.len() as u64 > SEGMENT_MAX {
            self.sync();
            self.segment += 1;
            self.file = segment(&self.dir, &self.prefix, self.segment)?;
            self.bytes = 0;
        }
        self.file.write_all(&line)?;
        self.bytes += line.len() as u64;
        Ok(())
    }
    pub(super) fn push(&mut self, step: &str, value: Option<u64>, error: &str) {
        if !OPS.contains(&self.op.as_str()) || !STEPS.contains(&step) {
            return;
        }
        self.sequence += 1;
        let elapsed = self.start.elapsed().as_millis() as u64;
        let level = if step == "attempt.failed"
            && self
                .transfer
                .is_some_and(|t| t.retryable() && t.attempt < wslctl_download::MAX_ATTEMPTS)
            || matches!(
                error,
                "windows.reboot" | "windows.paused" | "windows.cancelled"
            )
            || (step == "finish" && value == Some(4))
        {
            Level::Warn
        } else if !error.is_empty() {
            Level::Error
        } else {
            Level::Info
        };
        let row = Row {
            artifact: self.artifact.take(),
            software_results: std::mem::take(&mut self.software_results),
            schema_version: Some(2),
            timestamp: Some(utc(self.started_ms.saturating_add(elapsed))),
            level: Some(level),
            task_id: self.task_id.clone(),
            run_id: Some(self.run_id.clone()),
            sequence: Some(self.sequence),
            started_ms: self.started_ms,
            elapsed_ms: elapsed,
            operation: self.op.clone(),
            step: step.into(),
            value,
            error: if CODES.contains(&error) {
                error
            } else {
                "unknown"
            }
            .into(),
            ohmyzsh: self.ohmyzsh.take(),
            detail_id: match step {
                "passed" => value
                    .and_then(|index| usize::try_from(index).ok())
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| COMPONENTS.get(index).copied()),
                "apt.source" => None,
                _ => self.detail_id,
            }
            .map(str::to_owned),
            source_id: if step == "passed" {
                None
            } else {
                self.source(step)
            },
            apt_source: self.apt_source,
            attempt: self.attempt,
            bytes_received: self.bytes_received,
            bytes_total: self.bytes_total,
            transfer: self.transfer,
            guest_health: if step == "finish" {
                self.guest_health.take()
            } else {
                None
            },
            apt_result: if step == "finish" {
                self.apt_result
                    .take()
                    .filter(|_| error.starts_with("base.apt."))
            } else {
                None
            },
            distro: self.distro.clone(),
            distribution: self.distribution.clone(),
            runtime: self.runtime,
            online: self.online,
        };
        if self.write(&row).is_err() {
            INCOMPLETE.store(true, Ordering::Relaxed);
        }
    }
    fn new_attempt(&mut self, n: Option<u8>) {
        self.attempt = n;
        self.next_download = 0;
        self.transfer = None;
        self.bytes_received = None;
        self.bytes_total = None;
    }
    pub(super) fn failed(&mut self, issue: Transfer) {
        self.transfer = Some(issue);
        self.push(
            "attempt.failed",
            self.attempt.map(u64::from),
            "windows.transfer",
        );
    }
    pub(super) fn record(&mut self, event: &Event) {
        match event {
            Event::Version { id, version } => {
                let a = Artifact::Version {
                    id: (*id).into(),
                    version: version.clone(),
                };
                if a.valid() {
                    self.artifact = Some(a);
                    self.push("component.version", None, "");
                }
            }
            Event::AptFailure(r) if r.valid() => self.apt_result = Some(r.clone()),
            Event::AptPackages { stage, names } => {
                self.source_id = Some(Source::DebianApt);
                self.detail_id = detail_id(stage);
                self.push("detail", None, "");
                for name in names {
                    if let Some(id) = detail_id(&format!("pkg-{name}")) {
                        self.detail_id = Some(id);
                        self.push("detail", None, "");
                    }
                }
            }
            Event::Waiting { seconds } => self.push("waiting", Some(*seconds), ""),
            Event::Attempt(n) => {
                self.new_attempt((*n).try_into().ok());
                self.push("attempt", Some(*n), "")
            }
            Event::Stage(label) => {
                if crate::i18n::id(label) == "gui.query-available-distributions-from-microsoft-wsl"
                {
                    self.online = None;
                    self.distribution = None;
                }
                self.new_attempt(None);
                self.source_id = stage_source(label);
                self.detail_id = None;
                self.push(label, None, "")
            }
            Event::Component { index, check } => {
                self.detail_id = COMPONENTS.get(*index).copied();
                self.source_id = self.detail_id.and_then(stage_source);
                self.push(
                    if *check { "verify" } else { "component" },
                    Some((*index + 1) as u64),
                    "",
                )
            }
            Event::Detail { id, status } => {
                if (*status == "detail" && detail_id(id).is_some())
                    || (matches!(*status, "done" | "verified") && COMPONENTS.contains(id))
                {
                    if matches!(
                        *id,
                        "fnm-download" | "node-install" | "pnpm-install" | "fnm-builtin"
                    ) {
                        self.new_attempt(None);
                    }
                    self.detail_id = Some(id);
                    self.source_id = stage_source(id);
                    self.push(status, None, "");
                }
            }
            Event::Batch { index, .. } => self.push("batch", Some(*index as u64), ""),
            Event::Download { received, total } => {
                self.bytes_received = Some(*received);
                self.bytes_total = *total;
                let ms = self.start.elapsed().as_millis() as u64;
                if *received >= self.next_download
                    || *total == Some(*received)
                    || *received == 0 && self.next_download == 0
                    || ms.saturating_sub(self.last_download_ms) >= 2000
                {
                    self.last_download_ms = ms;
                    self.next_download = received.saturating_add(16 << 20);
                    self.push("download", Some(*received), "");
                }
            }
            _ => (),
        }
    }
}
