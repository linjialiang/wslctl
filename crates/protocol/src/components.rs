//! Optional package failures are actionable only when bound to the exact
//! request, group, package owner and a known, recoverable operation.
use super::*;

/// APT grouping must not turn a missing extension into a failed runtime.
pub fn package_owner<'a>(group: &'a str, package: &'a str) -> Option<&'a str> {
    match (group, package) {
        ("apt", "ca-certificates" | "adduser" | "sudo") | ("user" | "wsl", _) => None,
        ("apt", p) => Some(p),
        ("zsh", "zsh-autosuggestions") => Some("autosuggestions"),
        ("zsh", "zsh-syntax-highlighting") => Some("highlighting"),
        ("docker", "curl") => Some("gitea"),
        ("docker", "docker-compose") => Some("compose"),
        ("docker", "docker-buildx") => Some("buildx"),
        ("fnm", "tar" | "gzip" | "libatomic1") => Some("node"),
        (id, _) => Some(id),
    }
}
impl Request {
    pub fn install_items(&self, catalog: &Catalog) -> Vec<wslctl_catalog::Component> {
        let mut items = self.selection.items(catalog, self.pending);
        if self.bundle.is_some()
            && !self.update
            && (self.needs_bundle("node") || self.needs_bundle("pnpm"))
            && let Some(group) = items.iter_mut().find(|item| item.id == "fnm")
        {
            group.packages.push("xz-utils".into());
        }
        items
    }
    /// The builtin binary is extracted with unzip. curl, tar and gzip may
    /// still be needed for the requested Node.js and pnpm downloads.
    pub fn package_owner<'a>(&self, group: &'a str, pkg: &'a str) -> Option<&'a str> {
        if group == "fnm" && pkg == "xz-utils" {
            return Some(if self.needs_bundle("node") {
                "node"
            } else {
                "pnpm"
            });
        }
        if group == "fnm"
            && pkg == "curl"
            && (self.sources.fnm.as_deref() == Some("builtin") || self.offline.contains("fnm"))
        {
            return if self.selection.has("node") && !self.builtin("node") {
                Some("node")
            } else if self.selection.has("pnpm") && !self.builtin("pnpm") {
                Some("pnpm")
            } else {
                None
            };
        }
        package_owner(group, pkg)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentIssue {
    pub id: String,
    pub reason: String,
    pub offline: bool,
    /// Requested archives, not evidence that a particular archive failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
}
impl ComponentIssue {
    pub fn new(id: &str, reason: &str, offline: bool) -> Self {
        Self {
            id: id.to_owned(),
            reason: reason.to_owned(),
            offline,
            packages: Vec::new(),
        }
    }
    /// Optional APT archives only. A simulated removal, an upgrade or an
    /// alternative involving a bundled tool still needs its own decision.
    pub fn auto_deferrable(&self) -> bool {
        !self.packages.is_empty()
            && self.id != "upgrade"
            && matches!(
                self.reason.as_str(),
                "apt-missing" | "apt-network" | "apt-timeout" | "apt-mirror" | "apt-cache"
            )
    }
    pub fn apt_issue(&self) -> Option<AptIssue> {
        Some(match self.reason.as_str() {
            "apt-missing" => AptIssue::PackageMissing,
            "apt-removal" => AptIssue::RemovalRequired,
            "apt-network" => AptIssue::Network,
            "apt-mirror" | "apt-cache" => AptIssue::Mirror,
            "apt-timeout" => AptIssue::Timeout,
            _ => return None,
        })
    }
    pub(super) fn valid(&self, r: &Receipt, req: &Request) -> bool {
        let Some(group) = r.failed.as_deref() else {
            return false;
        };
        if !req.selection.has(&self.id) || r.action != Action::Finish || req.update || r.restart {
            return false;
        }
        if !self.packages.is_empty()
            && (self.apt_issue().is_none()
                || group == "upgrade"
                || self.packages.len() > 32
                || self.packages.iter().collect::<BTreeSet<_>>().len() != self.packages.len())
        {
            return false;
        }
        if let Some(apt) = self.apt_issue() {
            if r.apt != Some(apt)
                || (self.reason == "apt-cache") != req.cached_packages.contains(&self.id)
                || self.offline && req.cached_packages.contains(&self.id)
            {
                return false;
            }
            if apt == AptIssue::RemovalRequired {
                return group == "upgrade"
                    && self.id == "upgrade"
                    && !self.offline
                    && r.apt_result.as_ref().is_some_and(AptResult::removal_plan);
            }
            let op = if group == "upgrade" {
                AptOperation::DistUpgrade
            } else {
                AptOperation::Install
            };
            // Older receipts had no request group. A new group may trigger a
            // session decision, so insist on matching evidence. A local cache
            // miss is determined before invoking the installer.
            if !self.packages.is_empty() && self.reason != "apt-cache" && r.apt_result.is_none() {
                return false;
            }
            if r.apt_result.as_ref().is_some_and(|a| {
                if a.missing_candidate() {
                    return apt != AptIssue::PackageMissing
                        || group == "upgrade"
                        || !a
                            .failed_package
                            .as_ref()
                            .is_some_and(|name| self.packages.contains(name));
                }
                !a.acquisition_failure(op)
            }) {
                return false;
            }
            if group == "upgrade" {
                return self.id == "upgrade" && !self.offline && r.apt_result.is_some();
            }
            return Catalog::embedded().is_ok_and(|c| {
                req.install_items(&c).iter().any(|i| {
                    i.id == group
                        && self.packages.iter().all(|name| {
                            i.packages.contains(name)
                                && req.package_owner(group, name) == Some(self.id.as_str())
                        })
                        && i.packages
                            .iter()
                            .any(|p| req.package_owner(group, p) == Some(self.id.as_str()))
                })
            });
        }
        if r.apt.is_some() || r.apt_result.is_some() {
            return false;
        }
        match (group, self.id.as_str(), self.reason.as_str()) {
            ("docker", "docker", "mirror-conflict") => {
                !self.offline && req.sources.docker.is_some() && req.sources.valid()
            }
            ("docker", "gitea", "daemon-route" | "docker-socks4") => {
                !self.offline
                    && req.gitea.is_some()
                    && (self.reason == "docker-socks4")
                        == req
                            .proxy
                            .as_deref()
                            .is_some_and(|v| v.starts_with("socks4://"))
            }
            ("zsh", "ohmyzsh", "network" | "no-git") => {
                self.offline && !req.builtin("ohmyzsh") && (self.reason == "no-git") == req.pending
            }
            ("zsh", "ohmyzsh", "builtin") => !self.offline && req.builtin("ohmyzsh"),
            ("fnm", "fnm", "switch") => {
                self.offline && req.sources.fnm.as_deref() != Some("builtin")
            }
            ("fnm", "node" | "pnpm", "baseline") => {
                self.offline && !req.baseline.contains(&self.id)
            }
            (
                "fnm",
                "fnm" | "node" | "pnpm",
                "network" | "stalled" | "builtin" | "install" | "cache" | "paused" | "integrity",
            ) => true,
            _ => false,
        }
    }
}
impl std::fmt::Display for ComponentIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.id, self.reason)
    }
}
impl std::error::Error for ComponentIssue {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_candidate_must_belong_to_selected_optional_component() {
        let req = Request {
            selection: wslctl_engine::Selection::parse("compose").unwrap(),
            ..Default::default()
        };
        let mut r = Receipt::new(Action::Finish, "dev");
        r.bind(&req);
        r.failed = Some("docker".into());
        let mut issue = ComponentIssue::new("compose", "apt-missing", false);
        issue.packages = vec!["docker-compose".into()];
        assert!(issue.auto_deferrable());
        r.component = Some(issue);
        r.apt = Some(AptIssue::PackageMissing);
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.apt_result = Some(AptResult {
            frontend: AptFrontend::AptCache,
            operation: AptOperation::Policy,
            phase: Some(AptPhase::Query),
            stage: AptStage::Start,
            failed_package: Some("docker-compose".into()),
            exit_code: None,
            dpkg_exit_code: None,
            cause: None,
            script_exit_code: None,
            script_failure: None,
            elapsed_ms: 0,
            retries_allowed: 0,
            output_truncated: false,
        });
        assert!(r.bound(&req, Action::Finish, "dev"));
        r.apt_result.as_mut().unwrap().failed_package = Some("sudo".into());
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.component.as_mut().unwrap().packages = vec!["sudo".into()];
        assert!(!r.bound(&req, Action::Finish, "dev"));
        assert!(!ComponentIssue::new("upgrade", "apt-removal", false).auto_deferrable());
    }

    #[test]
    fn docker_mirror_conflict_requires_an_explicit_source_change() {
        let mut req = Request {
            selection: wslctl_engine::Selection::parse("docker").unwrap(),
            ..Default::default()
        };
        let mut r = Receipt::new(Action::Finish, "dev");
        r.failed = Some("docker".into());
        r.component = Some(ComponentIssue::new("docker", "mirror-conflict", false));
        r.bind(&req);
        assert!(!r.bound(&req, Action::Finish, "dev"));
        for id in ["official", "domestic", "1ms"] {
            req.sources.docker = Some(id.into());
            r.bind(&req);
            assert!(r.bound(&req, Action::Finish, "dev"));
        }
        r.component.as_mut().unwrap().offline = true;
        assert!(!r.bound(&req, Action::Finish, "dev"));
    }

    #[test]
    fn docker_route_failure_matches_the_attempted_proxy() {
        let mut req = Request {
            selection: wslctl_engine::Selection::parse("gitea").unwrap(),
            gitea: Some(wslctl_engine::Gitea::default()),
            ..Default::default()
        };
        let mut r = Receipt::new(Action::Finish, "dev");
        r.bind(&req);
        r.failed = Some("docker".into());
        r.component = Some(ComponentIssue::new("gitea", "daemon-route", false));
        assert!(r.bound(&req, Action::Finish, "dev"));
        req.proxy = Some("socks4://host:1080".into());
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.component = Some(ComponentIssue::new("gitea", "docker-socks4", false));
        assert!(r.bound(&req, Action::Finish, "dev"));
    }
    #[test]
    fn failure_bound_to_selected_option_only() {
        let req = Request {
            selection: wslctl_engine::Selection::parse("compose,fnm").unwrap(),
            ..Default::default()
        };
        let mut r = Receipt::new(Action::Finish, "dev");
        r.selection = req.selection.clone();
        r.failed = Some("docker".into());
        r.apt = Some(AptIssue::Network);
        r.component = Some(ComponentIssue::new("compose", "apt-network", false));
        assert!(r.bound(&req, Action::Finish, "dev"));
        r.apt = Some(AptIssue::Integrity);
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.apt = Some(AptIssue::Network);
        r.component = Some(ComponentIssue::new("buildx", "apt-network", false));
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.apt = None;
        r.component = Some(ComponentIssue::new("fnm", "network", true));
        assert!(!r.bound(&req, Action::Finish, "dev"));
        r.failed = Some("fnm".into());
        assert!(r.bound(&req, Action::Finish, "dev"));
        r.failed = Some("upgrade".into());
        assert!(!r.bound(&req, Action::Finish, "dev"));
    }
    #[test]
    fn upgrade_is_its_own_last_step() {
        let selection = wslctl_engine::Selection::parse("fnm,upgrade").unwrap();
        let items = selection.items(&Catalog::embedded().unwrap(), false);
        let mut r = Receipt::new(Action::Finish, "dev");
        r.selection = selection;
        r.failed = Some("upgrade".into());
        assert!(!r.matches_failure(&items, Action::Finish, "dev"));
        r.passed = items.iter().map(|c| c.id.clone()).collect();
        assert!(r.matches_failure(&items, Action::Finish, "dev"));
        r.selection.toggle("upgrade", false);
        assert!(!r.matches_failure(&items, Action::Finish, "dev"));
    }
}
