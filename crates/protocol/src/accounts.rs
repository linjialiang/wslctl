//! Account changes are sent over a private pipe. Never derive Debug or include
//! this request in receipts, progress events or diagnostic reports.
use serde::{Deserialize, Serialize};

pub const MANAGE: &str = "--manage-wsl-account";
pub const REVOKE: &str = "--revoke-wsl-key";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Change {
    Create { name: String, shell: String },
    Modify { user: Identity, edit: Edit },
    Ssh { port: u16, proxy: Option<String> },
}
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub uid: u32,
    pub name: String,
    pub home: String,
    pub shell: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Edit {
    Default { replace: Option<Identity> },
    Mirrors { expected: Mirrors, desired: Mirrors },
    Shell(String),
    Password(String),
    DisablePassword,
    CheckDelete,
    Delete,
}

/// The account editor uses online choices only. An offline archive affects
/// installation, never the user's future downloads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mirrors {
    pub node: String,
    pub pnpm: String,
}
impl Default for Mirrors {
    fn default() -> Self {
        Self {
            node: "official".into(),
            pnpm: "official".into(),
        }
    }
}
impl Mirrors {
    pub fn new(node: &str, pnpm: &str) -> Option<Self> {
        (wslctl_engine::MIRRORS.contains(&node) && wslctl_engine::PNPM_MIRRORS.contains(&pnpm))
            .then(|| Self {
                node: node.into(),
                pnpm: pnpm.into(),
            })
    }
    pub fn path(uid: u32) -> String {
        format!("/var/lib/wslctl/user-mirrors-{uid}")
    }
    /// This file is sourced by login shells. Only emit fixed registry URLs,
    /// never a URL or shell fragment from the request or a user's config file.
    pub fn render(&self, user: &Identity) -> Option<String> {
        Self::new(&self.node, &self.pnpm)?;
        if !crate::ssh::valid_user(&user.name, user.uid)
            || !crate::ssh::safe_home(&user.home, user.uid)
        {
            return None;
        }
        let mut script = format!(
            "# wslctl {} {} {} {} {}\n",
            user.uid, user.name, user.home, self.node, self.pnpm
        );
        let sources = wslctl_engine::Sources {
            node: Some(self.node.clone()),
            pnpm: Some(self.pnpm.clone()),
            ..Default::default()
        };
        if self.node != "official" {
            script.push_str(&format!(
                "export FNM_NODE_DIST_MIRROR='{}'\n",
                sources.node_url()
            ));
        }
        if self.pnpm != "official" {
            script.push_str(&format!(
                "export pnpm_config_registry='{}/'\n",
                sources.pnpm_url()
            ));
        }
        Some(script)
    }
    pub fn read(user: &Identity, script: &str) -> Option<Self> {
        if script.is_empty() {
            return Some(Self::default());
        }
        let header = script
            .lines()
            .next()?
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        let ["#", "wslctl", _, _, _, node, pnpm] = header[..] else {
            return None;
        };
        let mirrors = Self::new(node, pnpm)?;
        (mirrors.render(user)?.trim_end_matches('\n') == script.trim_end_matches('\n'))
            .then_some(mirrors)
    }
}

pub fn debian(os_release: &str) -> bool {
    let mut ids = os_release
        .lines()
        .filter_map(|line| line.trim().strip_prefix("ID="));
    matches!(ids.next(), Some("debian" | "\"debian\"" | "'debian'")) && ids.next().is_none()
}

pub fn valid_password(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.contains(['\r', '\n', '\0', ':'])
}

pub fn shell_path(p: &str) -> bool {
    p.len() <= 256
        && p.starts_with('/')
        && p[1..].split('/').all(|s| {
            !matches!(s, "" | "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        })
}

pub fn interactive(shell: &str) -> bool {
    shell_path(shell) && !matches!(shell.rsplit('/').next(), Some("false" | "nologin"))
}

/// Exclude reserved identities, non-local accounts and homes rooted in Windows.
/// Identity discovery deliberately includes false and nologin shells.
pub fn users(passwd: &str) -> Option<Vec<Identity>> {
    if passwd.len() >= crate::ssh::MAX_PASSWD || passwd.contains(['\0', '\u{fffd}']) {
        return None;
    }
    let mut users = vec![];
    let mut names = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    for row in passwd
        .lines()
        .filter(|s| !s.is_empty() && !s.starts_with(['#', '+', '-']))
    {
        let fields: Vec<_> = row.split(':').collect();
        let [name, _, uid, _, _, home, shell] = fields[..] else {
            return None;
        };
        let uid = uid.parse().ok()?;
        if uid != 0 && uid < 1000 {
            continue;
        }
        if !names.insert(name) || !ids.insert(uid) {
            return None;
        }
        if !crate::ssh::valid_user(name, uid)
            || !shell_path(shell)
            || !crate::ssh::safe_home(home, uid)
        {
            continue;
        }
        users.push(Identity {
            uid,
            name: name.into(),
            home: home.into(),
            shell: shell.into(),
        });
    }
    users.sort_by_key(|u| u.uid);
    (users.first()?.uid == 0).then_some(users)
}
#[cfg(test)]
mod tests {
    use super::*;
    const ROWS: &str = "root:x:0:0::/root:/bin/sh\nsvc:x:997:997::/home/svc:/bin/sh\nuser:x:1004:10::/home/user:/bin/false\nnobody:x:65534:9::/home/nobody:/bin/sh\nops:x:70000:10::/var/home/ops:/usr/sbin/nologin\n";
    #[test]
    fn mirrors_are_uid_bound_and_render_only_curated_user_overrides() {
        let list = users(ROWS).unwrap();
        let current = &list[1];
        for node in wslctl_engine::MIRRORS {
            for pnpm in wslctl_engine::PNPM_MIRRORS {
                let choice = Mirrors::new(node, pnpm).unwrap();
                let text = choice.render(current).unwrap();
                assert_eq!(text.contains("FNM_NODE_DIST_MIRROR="), node != "official");
                assert_eq!(text.contains("pnpm_config_registry="), pnpm != "official");
                assert_eq!(Mirrors::read(current, text.trim_end()), Some(choice));
                assert!(Mirrors::read(&list[0], &text).is_none());
                assert!(Mirrors::read(current, &format!("{text}export X=1")).is_none());
            }
        }
        assert!(Mirrors::new("builtin", "official").is_none());
        assert!(Mirrors::new("official", "a; echo").is_none());
        assert!(debian("ID=\"debian\"\nVERSION_ID=13"));
        assert!(!debian("ID=ubuntu\nID_LIKE=debian"));
        assert!(!debian("ID=debian\nID=other"));
    }
    #[test]
    fn listing_and_login_have_different_requirements() {
        let result = users(ROWS).unwrap();
        assert_eq!(
            result.iter().map(|i| i.uid).collect::<Vec<_>>(),
            [0, 1004, 70000]
        );
        assert!(!interactive(&result[2].shell));
        assert!(users(&format!("{ROWS}other:x:1004:12::/home/other:/bin/sh")).is_none());
        assert!(!shell_path("/bin/../sh"));
        assert!(!valid_password("ab\nuser:new"));
    }
}
