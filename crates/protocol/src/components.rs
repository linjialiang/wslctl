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
    /// The builtin binary is extracted with unzip. curl, tar and gzip may
    /// still be needed for the requested Node.js and pnpm downloads.
    pub fn package_owner<'a>(&self, group: &'a str, pkg: &'a str) -> Option<&'a str> {
        if group == "fnm"
            && pkg == "curl"
            && (self.sources.fnm.as_deref() == Some("builtin") || self.offline.contains("fnm"))
        {
            return self.selection.has("node").then_some("node");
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
}
impl ComponentIssue {
    pub fn new(id: &str, reason: &str, offline: bool) -> Self {
        Self {
            id: id.to_owned(),
            reason: reason.to_owned(),
            offline,
        }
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
            if r.apt_result.as_ref().is_some_and(|a| {
                !matches!(a.stage, AptStage::Start | AptStage::Download)
                    || a.operation != op
                    || a.output_truncated
                    || a.dpkg_exit_code.is_some()
                    || a.cause.is_some()
                    || a.phase != Some(AptPhase::Download)
            }) {
                return false;
            }
            if group == "upgrade" {
                return self.id == "upgrade" && !self.offline && r.apt_result.is_some();
            }
            return Catalog::embedded().is_ok_and(|c| {
                req.selection.items(&c, req.pending).iter().any(|i| {
                    i.id == group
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
                self.offline
                    && !req.offline.contains("ohmyzsh")
                    && (self.reason == "no-git") == req.pending
            }
            ("zsh", "ohmyzsh", "builtin") => !self.offline && req.offline.contains("ohmyzsh"),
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
