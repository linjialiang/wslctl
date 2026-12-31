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
    Shell(String),
    Password(String),
    DisablePassword,
    CheckDelete,
    Delete,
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
