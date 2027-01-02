//! Only the small typed receipt crosses the WSL boundary. No command output.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use wslctl_catalog::Catalog;
pub mod accounts;
pub mod bundle;
mod components;
pub mod ssh;
pub use components::{ComponentIssue, package_owner};

/// Only these two Debian-supplied filenames may appear in managed sources.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AptKeyring {
    Gpg,
    Pgp,
}

pub fn matches_apt_sources(
    text: &str,
    source: wslctl_engine::AptSource,
    code: &str,
    components: &[String],
) -> bool {
    [AptKeyring::Pgp, AptKeyring::Gpg].into_iter().any(|ring| {
        apt_sources_with_keyring(source, code, components, false, ring).as_deref() == Some(text)
    })
}

/// Original template used by tasks through alpha.24, with the legacy filename.
pub fn apt_sources(
    source: wslctl_engine::AptSource,
    code: &str,
    components: &[String],
    bootstrap: bool,
) -> Option<String> {
    apt_sources_with_keyring(source, code, components, bootstrap, AptKeyring::Gpg)
}

pub fn apt_sources_with_keyring(
    source: wslctl_engine::AptSource,
    code: &str,
    components: &[String],
    bootstrap: bool,
    ring: AptKeyring,
) -> Option<String> {
    let keyring = match ring {
        AptKeyring::Pgp => "/usr/share/keyrings/debian-archive-keyring.pgp",
        AptKeyring::Gpg => "/usr/share/keyrings/debian-archive-keyring.gpg",
    };
    let (archive, security) = source.hosts()?;
    if components != ["main", "contrib", "non-free", "non-free-firmware"] {
        return None;
    }
    let protocol = if bootstrap { "http" } else { "https" };
    let parts = if bootstrap {
        "main".to_owned()
    } else {
        components.join(" ")
    };
    let mut out = String::from("# Managed by wslctl\n");
    for (host, repo, suffix, max_age) in [
        (archive, "debian", "", 180 * 86400),
        (archive, "debian", "-updates", 10 * 86400),
        (security, "debian-security", "-security", 10 * 86400),
    ] {
        // Base Release may lack Valid-Until. Bound its validity explicitly.
        out.push_str(&format!(
            "Types: deb\nURIs: {protocol}://{host}/{repo}/\nSuites: {code}{suffix}\nComponents: {parts}\nSigned-By: {keyring}\nCheck-Valid-Until: yes\nValid-Until-Max: {max_age}\n\n"
        ));
    }
    Some(out)
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const AGENT: &str = concat!("/opt/wslctl-agent-", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Initialize,
    Prepare,
    Finish,
    Check,
}
impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Prepare => "prepare",
            Self::Finish => "finish",
            Self::Check => "check",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptOperation {
    Update,
    Install,
    DistUpgrade,
    Check,
    Policy,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptStage {
    Start,
    Download,
    Unpack,
    Configure,
    PackageError,
}
mod apt;
pub use apt::{
    APT_ARGS, APT_CHECK, AptCause, AptFrontend, AptPhase, AptResult, AptScriptFailure,
    apt_proxy_args, apt_routes_supported,
};
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_credential_store: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea: Option<wslctl_engine::Gitea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docker_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<ComponentIssue>,
    #[serde(default)]
    pub apt: Option<AptIssue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apt_result: Option<AptResult>,
    pub selection: wslctl_engine::Selection,
    pub pending: bool,
    pub version: String,
    pub action: Action,
    pub user: String,
    pub passed: Vec<String>,
    pub restart: bool,
    pub ohmyzsh: Option<String>,
    pub failed: Option<String>,
}
impl Receipt {
    pub fn new(action: Action, user: &str) -> Self {
        Self {
            git_credential_store: None,
            gitea: None,
            gitea_fingerprint: None,
            docker_source: None,
            component: None,
            apt: None,
            apt_result: None,
            selection: Default::default(),
            pending: false,
            version: VERSION.into(),
            action,
            user: user.into(),
            passed: vec![],
            restart: false,
            ohmyzsh: None,
            failed: None,
        }
    }
    pub fn matches(&self, c: &Catalog, action: Action, user: &str) -> bool {
        self.matches_items(&c.base.items, action, user)
    }
    pub fn matches_failure(
        &self,
        items: &[wslctl_catalog::Component],
        action: Action,
        user: &str,
    ) -> bool {
        if action == Action::Initialize {
            return self.version == VERSION
                && self.action == action
                && self.user == user
                && !self.restart
                && self.passed.is_empty()
                && self.failed.as_deref() == Some("user");
        }
        let count = if action == Action::Prepare {
            3.min(items.len())
        } else {
            items.len()
        };
        if self.failed.as_deref() == Some("upgrade") {
            return self.version == VERSION
                && self.action == action
                && self.user == user
                && matches!(action, Action::Finish | Action::Check)
                && !self.restart
                && self.selection.has("upgrade")
                && self.passed.iter().eq(items.iter().map(|i| &i.id));
        }
        self.version == VERSION
            && self.action == action
            && self.user == user
            && (!self.restart || action == Action::Prepare)
            && self.passed.len() < count
            && self
                .passed
                .iter()
                .eq(items.iter().take(self.passed.len()).map(|i| &i.id))
            && self.failed.as_ref() == Some(&items[self.passed.len()].id)
    }
    pub fn matches_items(
        &self,
        items: &[wslctl_catalog::Component],
        action: Action,
        user: &str,
    ) -> bool {
        if action == Action::Initialize {
            return self.version == VERSION
                && self.action == action
                && self.user == user
                && !self.restart
                && self.failed.is_none()
                && self.passed == ["user"];
        }
        let count = if action == Action::Prepare {
            3
        } else {
            items.len()
        };
        self.version == VERSION
            && self.action == action
            && self.user == user
            && self.failed.is_none()
            && (!self.restart || action == Action::Prepare)
            && items.len() >= count
            && self.passed.iter().eq(items[..count].iter().map(|i| &i.id))
    }
}
#[test]
fn initialize_uses_only_the_single_account_receipt_and_fixed_package_evidence() {
    let c = Catalog::embedded().unwrap();
    let req = Request::default();
    let mut r = Receipt::new(Action::Initialize, "dev");
    r.passed.push("user".into());
    assert!(
        r.matches_items(&c.base.items, Action::Initialize, "dev")
            && r.bound(&req, Action::Initialize, "dev")
    );
    r.passed.push("apt".into());
    assert!(!r.matches_items(&c.base.items, Action::Initialize, "dev"));
    r.passed.clear();
    r.failed = Some("user".into());
    r.apt = Some(AptIssue::Disk);
    r.apt_result = Some(AptResult {
        frontend: AptFrontend::Apt,
        phase: Some(AptPhase::Apply),
        cause: None,
        script_exit_code: None,
        script_failure: None,
        operation: AptOperation::Install,
        stage: AptStage::Start,
        exit_code: Some(100),
        dpkg_exit_code: None,
        failed_package: Some("ca-certificates".into()),
        elapsed_ms: 4000,
        retries_allowed: 2,
        output_truncated: false,
    });
    assert!(
        r.matches_failure(&c.base.items, Action::Initialize, "dev")
            && r.bound(&req, Action::Initialize, "dev")
    );
    r.apt_result.as_mut().unwrap().failed_package = Some("private text".into());
    assert!(!r.bound(&req, Action::Initialize, "dev"));
}
#[test]
fn receipt_is_bound_to_request() {
    let c = Catalog::embedded().unwrap();
    let mut r = Receipt::new(Action::Check, "dev");
    assert!(!r.matches(&c, Action::Check, "dev"));
    r.passed = c.base.items.iter().map(|i| i.id.clone()).collect();
    assert!(r.matches(&c, Action::Check, "dev"));
    assert!(!r.matches(&c, Action::Finish, "dev"));
    assert!(!r.matches(&c, Action::Check, "other"));
    r.version = "old".into();
    assert!(!r.matches(&c, Action::Check, "dev"));
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_credential_store: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea: Option<wslctl_engine::Gitea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea_password: Option<String>,
    #[serde(default)]
    pub sources: wslctl_engine::Sources,
    #[serde(default)]
    pub proxy: Option<String>,
    #[serde(default)]
    pub offline: BTreeSet<String>,
    #[serde(default)]
    pub cached_packages: BTreeSet<String>,
    #[serde(default)]
    pub baseline: BTreeSet<String>,
    #[serde(default)]
    pub rechecked: BTreeSet<String>,
    #[serde(default)]
    pub apt_source: wslctl_engine::AptSource,
    #[serde(default)]
    pub codename: Option<String>,
    pub refresh: bool,
    pub selection: wslctl_engine::Selection,
    pub identity: Option<wslctl_engine::GitIdentity>,
    pub pending: bool,
    pub update: bool,
    #[serde(default)]
    pub update_fnm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

pub fn revision(s: &str) -> bool {
    s.split_once(':').is_some_and(|(source, rev)| {
        matches!(source, "github" | "builtin")
            && rev.len() == 40
            && rev.bytes().all(|b| b.is_ascii_hexdigit())
    })
}
impl Request {
    pub fn valid_services(&self, action: Action) -> bool {
        (!self.update_fnm || self.update)
            && self
                .bundle
                .as_deref()
                .is_none_or(|token| action == Action::Finish && bundle::directory(token).is_some())
            && (self.git_credential_store.is_none() || self.selection.has("git"))
            && (self.sources.docker.is_none() || self.selection.has("docker"))
            && self.gitea.is_some() == self.selection.has("gitea")
            && self.gitea.as_ref().is_none_or(wslctl_engine::Gitea::valid)
            && self.gitea_password.as_deref().is_none_or(|p| {
                action == Action::Finish
                    && !self.update
                    && self.gitea.is_some()
                    && !self.rechecked.contains("docker")
                    && valid_initial_password(p)
            })
    }
}

pub fn valid_initial_password(p: &str) -> bool {
    p.strip_suffix("aA1!").is_some_and(|v| {
        v.len() == 32
            && v.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

impl Receipt {
    pub fn bind(&mut self, req: &Request) {
        self.selection = req.selection.clone();
        self.pending = req.pending;
        self.git_credential_store = req.git_credential_store;
        self.gitea.clone_from(&req.gitea);
        self.docker_source.clone_from(&req.sources.docker);
    }
    pub fn requires_fingerprint(&self) -> bool {
        self.gitea.as_ref().is_some_and(|v| v.lan_host.is_some())
            && self.passed.iter().any(|v| v == "docker")
    }
    pub fn bound(&self, req: &Request, action: Action, user: &str) -> bool {
        self.version == VERSION
            && self.action == action
            && self.user == user
            && self.selection == req.selection
            && self.pending == req.pending
            && self.git_credential_store == req.git_credential_store
            && self.docker_source == req.sources.docker
            && self.gitea == req.gitea
            && self.requires_fingerprint() == self.gitea_fingerprint.is_some()
            && self
                .gitea_fingerprint
                .as_deref()
                .is_none_or(wslctl_engine::valid_fingerprint)
            && self
                .component
                .as_ref()
                .is_none_or(|issue| issue.valid(self, req))
            && (self.apt.is_none() || self.failed.is_some())
            && self
                .apt_result
                .as_ref()
                .is_none_or(|r| self.apt.is_some() && r.valid())
            && match self.ohmyzsh.as_deref() {
                Some(s) => {
                    self.passed.iter().any(|id| id == "zsh")
                        && req.selection.has("ohmyzsh")
                        && revision(s)
                }
                None => !req.selection.has("ohmyzsh") || !self.passed.iter().any(|id| id == "zsh"),
            }
    }
    pub fn retryable(&self, code: i32) -> bool {
        self.failed.as_deref() == Some("git")
            && self.apt == Some(AptIssue::GitMissing)
            && self.action == Action::Finish
            && !self.pending
            && self.selection.has("git")
            && self.passed == ["apt", "user", "wsl"]
            && code == 1
    }
}
#[test]
fn service_receipts_bind_non_secret_choices_and_lan_certificate_only() {
    let mut req = Request {
        selection: wslctl_engine::Selection::parse("git,gitea").unwrap(),
        git_credential_store: Some(true),
        gitea: Some(wslctl_engine::Gitea {
            lan_host: Some("git.lan".into()),
            ..Default::default()
        }),
        gitea_password: Some(format!("{}aA1!", "a".repeat(32))),
        ..Default::default()
    };
    req.sources.docker = Some("daocloud".into());
    assert!(req.valid_services(Action::Finish));
    for action in [Action::Check, Action::Initialize, Action::Prepare] {
        assert!(!req.valid_services(action));
    }
    let mut receipt = Receipt::new(Action::Finish, "dev");
    receipt.bind(&req);
    receipt.passed.push("docker".into());
    assert!(!receipt.bound(&req, Action::Finish, "dev"));
    receipt.gitea_fingerprint = Some("b".repeat(64));
    assert!(receipt.bound(&req, Action::Finish, "dev"));
    let json = serde_json::to_string(&receipt).unwrap();
    assert!(!json.contains("password") && !json.contains(req.gitea_password.as_deref().unwrap()));
    req.sources.docker = Some("domestic".into());
    assert!(req.valid_services(Action::Finish));
    assert!(!receipt.bound(&req, Action::Finish, "dev"));
    receipt.bind(&req);
    assert!(receipt.bound(&req, Action::Finish, "dev"));
    req.sources.docker = Some("official".into());
    assert!(!receipt.bound(&req, Action::Finish, "dev"));
    req.gitea_password = Some("invalid".into());
    assert!(!req.valid_services(Action::Finish));
    req.gitea_password = None;
    req.gitea = None;
    assert!(!req.valid_services(Action::Check));
}
#[test]
fn fallback_is_narrow() {
    let mut r = Receipt::new(Action::Finish, "dev");
    let mut req = Request {
        selection: wslctl_engine::Selection::parse("ohmyzsh").unwrap(),
        ..Default::default()
    };
    r.selection = req.selection.clone();
    r.passed = vec!["apt".into(), "user".into(), "wsl".into()];
    r.failed = Some("git".into());
    r.apt = Some(AptIssue::GitMissing);
    assert!(r.bound(&req, Action::Finish, "dev") && r.retryable(1));
    assert!(!r.retryable(0));
    r.apt = Some(AptIssue::Network);
    assert!(!r.retryable(1));
    r.apt = None;
    req.pending = true;
    assert!(!r.bound(&req, Action::Finish, "dev"));
    r.pending = true;
    r.passed.push("zsh".into());
    r.failed = None;
    assert!(!r.bound(&req, Action::Finish, "dev"));
    r.ohmyzsh = Some(format!("builtin:{}", "a".repeat(40)));
    assert!(r.bound(&req, Action::Finish, "dev"));
    assert!(!revision("github:user@example.net"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AptIssue {
    Network,
    Proxy,
    Mirror,
    Integrity,
    Suite,
    Local,
    Lock,
    Disk,
    Interrupted,
    Dependency,
    Configure,
    RemovalRequired,
    Timeout,
    Unknown,
    AccountUid,
    GitMissing,
    AccountTaken,
    AccountGroup,
    AccountHome,
    AccountProbe,
    PackageMissing,
    SourceConflict,
    SourceRollback,
}
impl std::fmt::Display for AptIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for AptIssue {}

#[test]
fn failed_component_must_follow_exact_prefix() {
    let c = Catalog::embedded().unwrap();
    let mut r = Receipt::new(Action::Check, "dev");
    r.failed = Some("user".into());
    let items = &c.base.items;
    assert!(!r.matches_failure(items, Action::Check, "dev"));
    r.passed.push("apt".into());
    assert!(r.matches_failure(items, Action::Check, "dev"));
    assert!(!r.matches_failure(items, Action::Check, "other"));
    r.passed[0] = "wsl".into();
    assert!(!r.matches_failure(items, Action::Check, "dev"));
}
