//! Bind a login continuation to the exact executable, task and Windows account.
use sha2::{Digest, Sha256};
use wslctl_storage::{RuntimeUpdate, Task};
#[cfg(test)]
pub fn fingerprint(task: &Task, exe: &[u8]) -> String {
    fingerprint_hash(task, &Sha256::digest(exe))
}
pub fn fingerprint_hash(task: &Task, hash: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(hash);
    h.update(serde_json::to_vec(task).expect("serializable task"));
    format!("{:x}", h.finalize())
}
pub fn command(path: &str, key: &str) -> Option<String> {
    continuation(path, key, "--wizard-login")
}
fn continuation(path: &str, key: &str, flag: &str) -> Option<String> {
    if !crate::validate_location(path)
        || path.contains('%')
        || key.len() != 64
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let s = format!("\"{path}\" {flag} {key}");
    (s.encode_utf16().count() < 260).then_some(s)
}
/// Login may request UAC for the fixed update, never select a source or distro.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlatformTicket {
    pub boot: u64,
    pub features: bool,
    pub auto: bool,
    pub update: RuntimeUpdate,
    #[serde(default)]
    pub offline: bool,
    token: String,
}
impl PlatformTicket {
    pub fn new(
        boot: u64,
        features: bool,
        auto: bool,
        update: RuntimeUpdate,
        sid: &str,
        path: &str,
        identity: (&[u8], bool),
    ) -> Self {
        let mut h = Sha256::new();
        h.update(b"wslctl-platform-v2");
        h.update(boot.to_le_bytes());
        h.update([features as u8, auto as u8]);
        h.update([match update {
            RuntimeUpdate::Required => 1,
            RuntimeUpdate::Retry => 2,
            RuntimeUpdate::Verify => 3,
        }]);
        h.update(sid);
        h.update([0]);
        h.update(path);
        h.update(identity.0);
        if identity.1 {
            h.update(b"offline");
        }
        Self {
            boot,
            features,
            auto,
            update,
            offline: identity.1,
            token: format!("{:x}", h.finalize()),
        }
    }
    pub fn matches(&self, sid: &str, path: &str, exe: &[u8], login: Option<&str>) -> bool {
        login.is_none_or(|s| self.auto && s == self.token)
            && *self
                == Self::new(
                    self.boot,
                    self.features,
                    self.auto,
                    self.update,
                    sid,
                    path,
                    (exe, self.offline),
                )
    }
    pub fn command(&self, path: &str) -> Option<String> {
        if !self.auto {
            return None;
        }
        continuation(path, &self.token, "--wizard-platform")
    }
}

#[test]
fn platform_login_can_only_restore_its_own_page_and_boot() {
    let path = r"D:\测试 目录\wslctl.exe";
    let a = PlatformTicket::new(
        90,
        true,
        true,
        RuntimeUpdate::Required,
        "owner",
        path,
        (b"exe", false),
    );
    assert_eq!(
        a.command(path).unwrap(),
        format!("\"{path}\" --wizard-platform {}", a.token)
    );
    assert!(a.matches("owner", path, b"exe", Some(&a.token)));
    assert!(!a.matches("owner", path, b"other", None));
    assert!(!a.matches("other", path, b"exe", None));
    assert!(!a.matches("owner", r"D:\moved.exe", b"exe", None));
    assert!(!a.matches("owner", path, b"exe", Some("--yes")));
    assert!(a.command(r"\\remote\share\app.exe").is_none());
    assert!(same_boot(a.boot, 91));
    assert!(!same_boot(a.boot, 101));
    let b = PlatformTicket::new(
        90,
        false,
        false,
        RuntimeUpdate::Verify,
        "owner",
        path,
        (b"exe", true),
    );
    assert!(b.command(path).is_none());
    assert!(b.matches("owner", path, b"exe", None));
    assert!(!b.matches("owner", path, b"exe", Some(&b.token)));
    let mut edited = a.clone();
    edited.update = RuntimeUpdate::Verify;
    assert!(!edited.matches("owner", path, b"exe", Some(&a.token)));
    let mut edited = a;
    edited.features = false;
    assert!(!edited.matches("owner", path, b"exe", None));
}

pub fn same_boot(saved: u64, current: u64) -> bool {
    saved.abs_diff(current) < 3
}
fn restart_origin(task: &Task) -> Option<u64> {
    if task.registration.is_none()
        && matches!(
            task.phase,
            wslctl_storage::Phase::Features | wslctl_storage::Phase::Runtime
        )
    {
        task.reboot_boot_time
    } else {
        None
    }
}
pub fn after_reboot(task: &Task, boot: u64) -> bool {
    restart_origin(task).is_some_and(|start| !same_boot(start, boot))
}
pub fn awaiting_restart(task: &Task, boot: u64) -> bool {
    restart_origin(task).is_some_and(|start| same_boot(start, boot))
}
// Only select a page. Never pass a destructive request, user consent or paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagerPage {
    Home,
    Backups,
    Archives,
    Install,
    Doctor,
    Reports,
    Removals,
    Review,
    Recovery,
    Software,
}
impl ManagerPage {
    pub fn route(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Backups => "backups",
            Self::Archives => "archives",
            Self::Install => "install",
            Self::Doctor => "doctor",
            Self::Reports => "reports",
            Self::Removals => "removals",
            Self::Review => "review",
            Self::Recovery => "recovery",
            Self::Software => "apps",
        }
    }
}
pub(crate) fn manager_page(arg: &str, owner: &str, admin: bool) -> Option<ManagerPage> {
    let (page, sid) = arg.split_once(':')?;
    if !admin || owner.is_empty() || sid != owner {
        return None;
    }
    use ManagerPage::*;
    [
        Home, Backups, Archives, Install, Doctor, Reports, Removals, Review, Recovery, Software,
    ]
    .into_iter()
    .find(|p| p.route() == page)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn pending() -> Task {
        let mut t = Task::new(
            wslctl_storage::Target {
                distro: "Demo".into(),
                location: r"D:\Demo".into(),
            },
            "account".into(),
        );
        t.reboot_boot_time = Some(100);
        t
    }
    #[test]
    fn restored_wait_does_not_resume_until_next_boot() {
        let mut t = pending();
        for phase in [
            wslctl_storage::Phase::Features,
            wslctl_storage::Phase::Runtime,
        ] {
            t.phase = phase;
            assert!(awaiting_restart(&t, 102));
            assert!(!after_reboot(&t, 102));
            assert!(!awaiting_restart(&t, 103));
            assert!(after_reboot(&t, 103));
        }
        t.reboot_boot_time = None;
        assert!(!awaiting_restart(&t, 100));
    }
    #[test]
    fn bound_to_user_plan_and_binary() {
        let mut t = pending();
        let a = fingerprint(&t, b"exe");
        assert_ne!(a, fingerprint(&t, b"different"));
        t.base_user = Some("dev".into());
        assert_ne!(a, fingerprint(&t, b"exe"));
        assert!(t.validate("other").is_err());
        assert!(!after_reboot(&t, 100));
        assert!(after_reboot(&t, 500));
        t.registration = Some("id".into());
        assert!(!after_reboot(&t, 500));
    }
    #[test]
    fn login_command_accepts_only_local_short_paths() {
        let key = fingerprint(&pending(), b"x");
        let path = r"D:\测试 目录\wslctl.exe";
        assert_eq!(
            command(path, &key).unwrap(),
            format!("\"{path}\" --wizard-login {key}")
        );
        for p in [
            r"\\pc\test.exe",
            r"C:\%TEMP%\a.exe",
            r#"C:\bad" path.exe"#,
            &format!("C:\\{}.exe", "a".repeat(240)),
        ] {
            assert!(command(p, &key).is_none())
        }
        assert!(command(path, "--yes").is_none());
    }
}

#[test]
fn manager_launch_only_accepts_same_account_elevated_navigation() {
    let sid = "S-1-5-21-123";
    use ManagerPage::*;
    for page in [
        Home, Backups, Archives, Install, Doctor, Reports, Removals, Review, Recovery, Software,
    ] {
        let arg = format!("{}:{sid}", page.route());
        assert_eq!(manager_page(&arg, sid, true), Some(page));
        assert_eq!(manager_page(&arg, sid, false), None);
        assert_eq!(manager_page(&arg, "other", true), None);
    }
    assert_eq!(manager_page("review:S-1-5-21-123", sid, false), None);
    for arg in [
        "review:S-1-5-21-444",
        "review:",
        "review",
        "uninstall:S-1-5-21-123",
        "purge:S-1-5-21-123",
        "review:S-1-5-21-123 --yes",
    ] {
        assert_eq!(manager_page(arg, sid, true), None);
    }
}

pub fn request_restart(
    mut invoke: impl FnMut(&str, &[&str]) -> crate::Result<i32>,
) -> crate::Result<()> {
    if invoke("shutdown.exe", &["/r", "/t", "0"])? != 0 {
        return Err(crate::Failure::new(
            "windows",
            "windows.restart",
            "Windows 未接受重启请求，请检查权限后重试，或从开始菜单重启。",
        ));
    }
    Ok(())
}

#[test]
fn restart_is_explicit_and_non_forcing() {
    let mut calls = 0;
    for code in [1, 0] {
        let result = request_restart(|program, args| {
            calls += 1;
            assert_eq!(program, "shutdown.exe");
            assert_eq!(args, ["/r", "/t", "0"]);
            Ok(code)
        });
        assert_eq!(result.is_ok(), code == 0);
    }
    assert_eq!(calls, 2);
}
