//! An installation may refer only to a private directory created for this
//! invocation. No guest paths, byte payloads or URLs cross the JSON channel.
use crate::Request;

pub const FILES: [(&str, &str); 5] = [
    ("fnm", "fnm.zip"),
    ("ohmyzsh", "ohmyzsh.tgz"),
    ("node", "node.tar.xz"),
    ("pnpm", "pnpm.tgz"),
    ("pnpm", "native.tar.xz"),
];

pub fn directory(token: &str) -> Option<String> {
    (token.len() == 10 && token.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| format!("/opt/.wslctl.{token}"))
}

impl Request {
    pub fn builtin(&self, id: &str) -> bool {
        let source = match id {
            "fnm" => &self.sources.fnm,
            "node" => &self.sources.node,
            "pnpm" => &self.sources.pnpm,
            "ohmyzsh" => &self.sources.ohmyzsh,
            _ => return false,
        };
        source.as_deref() == Some("builtin")
            || matches!(id, "ohmyzsh" | "fnm") && self.offline.contains(id)
    }

    pub fn needs_bundle(&self, id: &str) -> bool {
        if self.update {
            return !self.update_fnm && id == "ohmyzsh" && self.builtin(id);
        }
        let group = if id == "ohmyzsh" { "zsh" } else { "fnm" };
        self.selection.has(id) && self.builtin(id) && !self.rechecked.contains(group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wslctl_engine::Selection;
    #[test]
    fn distinguish_cache_bundle_and_updates() {
        let mut req = Request {
            selection: Selection::parse("pnpm,ohmyzsh").unwrap(),
            ..Default::default()
        };
        req.offline.insert("node".into());
        assert!(!req.builtin("node"));
        req.sources.node = Some("builtin".into());
        req.sources.ohmyzsh = Some("builtin".into());
        assert!(req.needs_bundle("node"));
        assert!(!req.needs_bundle("pnpm"));
        req.rechecked.insert("fnm".into());
        assert!(!req.needs_bundle("node"));
        req.update = true;
        assert!(req.needs_bundle("ohmyzsh"));
        req.update_fnm = true;
        assert!(!req.needs_bundle("ohmyzsh"));
        assert!(directory("0123456789").is_some());
        assert!(directory("0/../34567").is_none());
    }

    #[test]
    fn xz_is_needed_only_when_staging_runtime_files() {
        let catalog = wslctl_catalog::Catalog::embedded().unwrap();
        let requires_xz = |req: &Request| {
            req.install_items(&catalog)
                .iter()
                .any(|item| item.id == "fnm" && item.packages.iter().any(|p| p == "xz-utils"))
        };
        let mut req = Request {
            selection: Selection::parse("pnpm").unwrap(),
            ..Default::default()
        };
        req.sources.fnm = Some("builtin".into());
        req.sources.pnpm = Some("builtin".into());
        assert!(!requires_xz(&req));
        req.bundle = Some("0123456789".into());
        assert!(req.valid_services(crate::Action::Finish));
        assert!(!req.valid_services(crate::Action::Check));
        assert!(requires_xz(&req));
        assert_eq!(req.package_owner("fnm", "xz-utils"), Some("pnpm"));
        assert_eq!(req.package_owner("fnm", "curl"), Some("node"));
        req.sources.node = Some("builtin".into());
        assert_eq!(req.package_owner("fnm", "xz-utils"), Some("node"));
        assert_eq!(req.package_owner("fnm", "curl"), None);
        req.rechecked.insert("fnm".into());
        assert!(!requires_xz(&req));
    }
}
