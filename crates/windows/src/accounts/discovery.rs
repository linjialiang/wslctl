//! Parse the distro's default and out-of-box experience independently of its
//! package manager. Never assume UID 1000 on an existing installation.
use crate::{Result, ssh::material::CONFLICT};
use wslctl_protocol::accounts::Identity;
pub(crate) fn default_from(text: &str) -> Result<Option<String>> {
    let mut active = false;
    let mut found = None;
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        if line.starts_with('[') {
            active = line.eq_ignore_ascii_case("[user]")
        } else if active
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("default")
            && found.replace(v.trim().to_owned()).is_some()
        {
            return Err(CONFLICT);
        }
    }
    Ok(found)
}
pub(crate) fn oobe_pending(
    text: &str,
    users: &[Identity],
    configured: Option<&str>,
    primary: Option<&str>,
) -> bool {
    // defaultUid describes what OOBE creates, not the durable identity of the
    // default user. Once a replacement is confirmed the first UID may be gone.
    if users.iter().any(|u| {
        u.uid != 0 && (Some(u.name.as_str()) == configured || Some(u.name.as_str()) == primary)
    }) {
        return false;
    }
    let mut active = false;
    let mut command = false;
    let mut uid = None;
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        if line.starts_with('[') {
            active = line.eq_ignore_ascii_case("[oobe]")
        } else if active && let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("defaultUid") {
                uid = v.trim().parse::<u32>().ok()
            }
            if k.trim().eq_ignore_ascii_case("command") {
                command = !v.trim().is_empty()
            }
        }
    }
    command
        && uid.map_or_else(
            || users.iter().all(|u| u.uid == 0),
            |id| id != 0 && !users.iter().any(|u| u.uid == id),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initialized_accounts_prevent_a_second_first_run() {
        let text = "[oobe]\ncommand=/etc/oobe.sh\ndefaultUid=1003";
        let root = "root:x:0:0::/root:/bin/sh\n";
        let users = wslctl_protocol::accounts::users(root).unwrap();
        assert!(oobe_pending(text, &users, None, None));
        assert!(!oobe_pending("[oobe]\ndefaultUid=1000", &users, None, None));
        assert!(oobe_pending("[oobe]\ncommand=setup", &users, None, None));
        let users = wslctl_protocol::accounts::users(&format!(
            "{root}dev:x:1003:1003::/home/dev:/bin/bash"
        ))
        .unwrap();
        assert!(!oobe_pending(text, &users, None, None));
    }
    #[test]
    fn deleting_first_user_after_default_migration_does_not_require_oobe() {
        let text = "[oobe]\ncommand=/etc/oobe.sh\ndefaultUid=1000";
        let users = wslctl_protocol::accounts::users(
            "root:x:0:0::/root:/bin/sh\nnew:x:1001:1001::/home/new:/bin/bash",
        )
        .unwrap();
        assert!(!oobe_pending(text, &users, Some("new"), None));
        assert!(!oobe_pending(text, &users, None, Some("new")));
        assert!(oobe_pending(text, &users, Some("root"), Some("removed")));
        assert!(oobe_pending(text, &users, None, None));
    }
    #[test]
    fn default_user_rejects_conflicting_directives() {
        assert_eq!(
            default_from("[boot]\ndefault=conflict\n[user]\nDefault=dev # keep")
                .unwrap()
                .as_deref(),
            Some("dev")
        );
        assert!(default_from("[user]\ndefault=one\ndefault=two").is_err());
    }
}
