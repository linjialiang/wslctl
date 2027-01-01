use super::*;

/// Keep installer and recovery commands on the same noninteractive apt profile.
/// apt(8) defaults to removing downloaded files after installation.
pub const APT_ARGS: &[&str] = &[
    "-o",
    "APT::Color=0",
    "-o",
    "Dpkg::Use-Pty=0",
    "-o",
    "Dpkg::Progress-Fancy=0",
    "-o",
    "APT::Keep-Downloaded-Packages=true",
    "-o",
    "APT::Get::AutomaticRemove=false",
    "-o",
    "APT::Get::allow-downgrades=false",
    "-o",
    "APT::Get::allow-change-held-packages=false",
    "-o",
    "APT::Get::allow-remove-essential=false",
    "-o",
    "APT::Get::Fix-Broken=false",
    "-o",
    "APT::Get::Fix-Missing=false",
    "-o",
    "Dpkg::Options::=--force-confold",
];

/// Never inherit an APT proxy detector or a conflicting route for a managed host.
/// The flags apply to just this invocation, including recovery and native SSH setup.
pub fn apt_proxy_args(proxy: Option<&str>) -> Result<Vec<String>, AptIssue> {
    // APT accepts SOCKS5 only with proxy-side DNS (socks5h). SOCKS4 is
    // unsupported and must never be treated as DIRECT or as an HTTP proxy.
    let route = match proxy {
        None => "DIRECT".to_owned(),
        Some(url) if !wslctl_engine::valid_proxy(url) || url.starts_with("socks4://") => {
            return Err(AptIssue::Proxy);
        }
        Some(url) => url.replacen("socks5://", "socks5h://", 1),
    };
    let mut args = Vec::new();
    for scheme in ["http", "https"] {
        for option in ["Proxy-Auto-Detect", "ProxyAutoDetect"] {
            args.extend(["-o".to_owned(), format!("Acquire::{scheme}::{option}=")]);
        }
        args.extend(["-o".to_owned(), format!("Acquire::{scheme}::Proxy={route}")]);
        for host in apt_hosts() {
            args.extend([
                "-o".to_owned(),
                format!("Acquire::{scheme}::Proxy::{host}={route}"),
            ]);
        }
    }
    Ok(args)
}

/// apt-config lists key names only. Do not accept unscoped host exceptions
/// that would take precedence over the generic HTTP route on third-party sources.
fn apt_hosts() -> impl Iterator<Item = &'static str> {
    wslctl_engine::AptSource::ONLINE
        .into_iter()
        .filter_map(|s| s.hosts())
        .flat_map(|(a, b)| std::iter::once(a).chain((a != b).then_some(b)))
}
pub fn apt_routes_supported(keys: &str) -> bool {
    keys.lines().all(|name| {
        let name = name.trim().to_ascii_lowercase();
        let Some((_, rest)) = name.split_once("acquire::") else {
            return true;
        };
        let Some((scheme, option)) = rest.split_once("::") else {
            return true;
        };
        if !matches!(scheme, "http" | "https") {
            return true;
        }
        let Some(host) = option.strip_prefix("proxy::") else {
            return true;
        };
        apt_hosts().any(|v| v == host)
    })
}

#[test]
fn apt_proxy_protocol_is_explicit_and_cannot_fall_back_to_direct() {
    for (endpoint, expected) in [
        (None, "DIRECT"),
        (Some("http://host:80"), "http://host:80"),
        (Some("https://host:443"), "https://host:443"),
        (Some("socks5://host:1080"), "socks5h://host:1080"),
    ] {
        let args = apt_proxy_args(endpoint).unwrap();
        let routes: Vec<_> = args
            .iter()
            .filter(|s| s.contains("::Proxy=") || s.contains("::Proxy::"))
            .collect();
        assert_eq!(routes.len(), 16);
        assert!(routes.iter().all(|s| s.ends_with(&format!("={expected}"))));
    }
    for unsupported in ["socks4://host:1080", "invalid", "http://user@host:123"] {
        assert_eq!(apt_proxy_args(Some(unsupported)), Err(AptIssue::Proxy));
    }
}

#[test]
fn specific_apt_host_cannot_override_route() {
    assert!(apt_routes_supported(
        "Acquire::HTTP::Proxy::deb.debian.org\nAcquire::https::Proxy"
    ));
    assert!(!apt_routes_supported(
        "Acquire::https::Proxy::example.invalid"
    ));
    let flags = apt_proxy_args(Some("http://proxy:1080")).unwrap();
    assert!(
        flags
            .iter()
            .any(|s| s == "Acquire::https::Proxy::deb.debian.org=http://proxy:1080")
    );
    assert!(
        flags
            .iter()
            .any(|s| s == "Acquire::http::Proxy-Auto-Detect=")
    );
}

/// apt(8) lacks a check subcommand. Simulate an install with no targets or fixes.
pub const APT_CHECK: &[&str] = &["--simulate", "--no-remove", "install"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptFrontend {
    /// v2 logs before alpha.25 predate this field.
    #[default]
    AptGet,
    Apt,
    AptCache,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptPhase {
    Simulate,
    Download,
    Apply,
    Query,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptCause {
    RemovalRequired,
    ConfigurationPrompt,
    PreInstall,
    PostInstall,
    PreRemove,
    PostRemove,
    Trigger,
    Dpkg,
}
impl AptCause {
    pub fn script(self) -> bool {
        matches!(
            self,
            Self::PreInstall
                | Self::PostInstall
                | Self::PreRemove
                | Self::PostRemove
                | Self::Trigger
        )
    }
    fn label(self) -> &'static str {
        match self {
            Self::RemovalRequired => " · 计划需要移除包",
            Self::ConfigurationPrompt => " · 配置文件等待输入",
            Self::PreInstall => " · 安装前脚本",
            Self::PostInstall => " · 安装后脚本",
            Self::PreRemove => " · 移除前脚本",
            Self::PostRemove => " · 移除后脚本",
            Self::Trigger => " · 触发器",
            Self::Dpkg => " · dpkg 处理失败",
        }
    }
}

/// A more specific symptom from the failing script. Never carry its output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptScriptFailure {
    Stdout,
    Debconf,
    CertificateUpdate,
}
impl AptScriptFailure {
    fn label(self) -> &'static str {
        match self {
            Self::Stdout => " · 标准输出写入失败",
            Self::Debconf => " · debconf 配置失败",
            Self::CertificateUpdate => " · 更新证书失败",
        }
    }
}

/// Only catalog package IDs and fixed fields cross the agent boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AptResult {
    #[serde(default)]
    pub frontend: AptFrontend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<AptPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<AptCause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_exit_code: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_failure: Option<AptScriptFailure>,
    pub operation: AptOperation,
    pub stage: AptStage,
    pub exit_code: Option<i32>,
    pub dpkg_exit_code: Option<u8>,
    pub elapsed_ms: u64,
    pub failed_package: Option<String>,
    pub retries_allowed: u8,
    pub output_truncated: bool,
}
impl AptResult {
    /// A killed process, partial output, or any package transaction evidence
    /// must never authorize deferring a failed download.
    pub fn acquisition_failure(&self, operation: AptOperation) -> bool {
        self.frontend == AptFrontend::Apt
            && self.operation == operation
            && self.phase == Some(AptPhase::Download)
            && matches!(self.stage, AptStage::Start | AptStage::Download)
            && self.exit_code == Some(100)
            && self.cause.is_none()
            && self.dpkg_exit_code.is_none()
            && self.script_exit_code.is_none()
            && self.script_failure.is_none()
            && !self.output_truncated
    }

    pub fn missing_candidate(&self) -> bool {
        self.frontend == AptFrontend::AptCache
            && self.operation == AptOperation::Policy
            && self.phase == Some(AptPhase::Query)
            && self.stage == AptStage::Start
            && self.cause.is_none()
            && self.failed_package.is_some()
            && self.exit_code.is_none()
            && self.dpkg_exit_code.is_none()
            && self.script_exit_code.is_none()
            && self.script_failure.is_none()
            && self.retries_allowed == 0
            && !self.output_truncated
    }
    pub fn summary(&self) -> String {
        if self.missing_candidate()
            && let Some(name) = &self.failed_package
        {
            return format!("apt-cache policy · {name} · 缺少候选版本");
        }
        let operation = match (self.frontend, self.operation) {
            (_, AptOperation::Policy) => "apt-cache policy",
            (AptFrontend::AptGet, AptOperation::Update) => "apt-get update",
            (AptFrontend::AptGet, AptOperation::Install) => "apt-get install",
            (AptFrontend::AptGet, AptOperation::DistUpgrade) => "apt-get dist-upgrade",
            (AptFrontend::AptGet, AptOperation::Check) => "apt-get check",
            (_, AptOperation::Update) => "apt update",
            (_, AptOperation::Install) => "apt install",
            (_, AptOperation::DistUpgrade) => "apt full-upgrade",
            (_, AptOperation::Check) => "apt --simulate install",
        };
        let phase = match self.phase {
            Some(AptPhase::Simulate) => "（模拟）",
            Some(AptPhase::Download) => "（下载）",
            Some(AptPhase::Apply) => "（执行）",
            _ => "",
        };
        let cause = self.cause.map_or("", AptCause::label);
        let failure = self.script_failure.map_or("", AptScriptFailure::label);
        let script = self
            .script_exit_code
            .map_or_else(String::new, |code| format!(" · 脚本 {code}"));
        let code = self
            .exit_code
            .map_or_else(|| "未知".to_owned(), |n| n.to_string());
        let dpkg = self
            .dpkg_exit_code
            .map_or_else(String::new, |n| format!(" · dpkg {n}"));
        let package = self.failed_package.as_deref().unwrap_or("未确认");
        format!(
            "{operation}{phase} · 退出码 {code}{dpkg}{script} · {} ms · 失败包 {package}{cause}{failure}",
            self.elapsed_ms
        )
    }
    pub fn removal_plan(&self) -> bool {
        self.operation == AptOperation::DistUpgrade
            && self.frontend == AptFrontend::Apt
            && self.phase == Some(AptPhase::Simulate)
            && self.stage == AptStage::Start
            && self.cause == Some(AptCause::RemovalRequired)
            && self.exit_code == Some(100)
            && self.dpkg_exit_code.is_none()
            && self.script_exit_code.is_none()
            && self.script_failure.is_none()
            && !self.output_truncated
    }
    pub fn valid(&self) -> bool {
        self.exit_code != Some(0)
            && self
                .script_exit_code
                .is_none_or(|code| code != 0 && self.cause.is_some_and(AptCause::script))
            && self.script_failure.is_none_or(|failure| {
                self.frontend == AptFrontend::Apt
                    && self.phase == Some(AptPhase::Apply)
                    && matches!(
                        self.operation,
                        AptOperation::Install | AptOperation::DistUpgrade
                    )
                    && self.cause.is_some_and(AptCause::script)
                    && !self.output_truncated
                    && self.failed_package.as_deref().is_some_and(|pkg| {
                        failure != AptScriptFailure::CertificateUpdate || pkg == "ca-certificates"
                    })
            })
            && (self.cause != Some(AptCause::RemovalRequired)
                || self.dpkg_exit_code.is_none() && self.stage == AptStage::Start)
            && self.retries_allowed <= 2
            && self.failed_package.as_ref().is_none_or(|p| {
                Catalog::embedded()
                    .is_ok_and(|c| c.base.items.iter().any(|x| x.packages.contains(p)))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn historical_reports_do_not_rewrite_the_tool_or_guess_a_script() {
        let legacy = serde_json::json!({"operation":"dist-upgrade","stage":"package-error","exitCode":100,"dpkgExitCode":1,"elapsedMs":17014,"failedPackage":"ca-certificates","retriesAllowed":2,"outputTruncated":false});
        let old: AptResult = serde_json::from_value(legacy.clone()).unwrap();
        assert!(old.valid() && old.summary().starts_with("apt-get dist-upgrade"));
        assert!(
            old.cause.is_none() && old.script_exit_code.is_none() && old.script_failure.is_none()
        );
        let mut raw = legacy;
        raw["cause"] = serde_json::json!("private-raw-value");
        assert!(serde_json::from_value::<AptResult>(raw).is_err());
    }
    #[test]
    fn script_failure_is_optional_and_scoped_to_a_confirmed_script() {
        let mut raw = serde_json::json!({
            "frontend":"apt","phase":"apply","operation":"install","stage":"package-error",
            "exitCode":100,"dpkgExitCode":1,"elapsedMs":3021,"failedPackage":"ca-certificates",
            "cause":"post-install","scriptExitCode":1,"retriesAllowed":2,"outputTruncated":false
        });
        let old: AptResult = serde_json::from_value(raw.clone()).unwrap();
        assert!(old.valid() && old.script_failure.is_none());
        assert_eq!(serde_json::to_value(old).unwrap(), raw);
        for (value, label) in [
            ("stdout", "标准输出写入失败"),
            ("debconf", "debconf 配置失败"),
            ("certificate-update", "更新证书失败"),
        ] {
            raw["scriptFailure"] = serde_json::json!(value);
            let mut info: AptResult = serde_json::from_value(raw.clone()).unwrap();
            assert!(info.valid() && info.summary().contains(label));
            info.script_exit_code = None;
            info.cause = Some(AptCause::Dpkg);
            assert!(!info.valid());
        }
        raw["failedPackage"] = serde_json::json!("curl");
        assert!(
            !serde_json::from_value::<AptResult>(raw.clone())
                .unwrap()
                .valid()
        );
        raw["scriptFailure"] = serde_json::json!("/private/path");
        assert!(serde_json::from_value::<AptResult>(raw).is_err());
    }
    #[test]
    fn simulation_guard_requires_the_matching_upgrade_before_dpkg() {
        let req = Request {
            selection: wslctl_engine::Selection::parse("upgrade").unwrap(),
            ..Default::default()
        };
        let mut r = Receipt::new(Action::Finish, "dev");
        r.selection = req.selection.clone();
        r.failed = Some("upgrade".into());
        r.component = Some(ComponentIssue::new("upgrade", "apt-removal", false));
        r.apt = Some(AptIssue::RemovalRequired);
        let res = AptResult {
            frontend: AptFrontend::Apt,
            phase: Some(AptPhase::Simulate),
            cause: Some(AptCause::RemovalRequired),
            operation: AptOperation::DistUpgrade,
            stage: AptStage::Start,
            exit_code: Some(100),
            dpkg_exit_code: None,
            script_exit_code: None,
            script_failure: None,
            elapsed_ms: 40,
            failed_package: None,
            retries_allowed: 0,
            output_truncated: false,
        };
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.apt_result = Some(res.clone());
        assert!(r.bound(&req, Action::Finish, "dev"));
        for bad in [
            AptResult {
                phase: Some(AptPhase::Apply),
                ..res.clone()
            },
            AptResult {
                output_truncated: true,
                ..res.clone()
            },
            AptResult {
                dpkg_exit_code: Some(1),
                ..res.clone()
            },
            AptResult {
                stage: AptStage::PackageError,
                ..res.clone()
            },
            AptResult {
                cause: Some(AptCause::PostInstall),
                ..res.clone()
            },
            AptResult {
                operation: AptOperation::Install,
                ..res.clone()
            },
        ] {
            r.apt_result = Some(bad);
            assert!(!r.bound(&req, Action::Finish, "dev"));
        }
    }
}
