//! Parse only the fixed fields required for a package-manager decision.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Health {
    pub locked: Option<bool>,
    pub audit_clean: bool,
    pub audit_exit: i32,
    pub check_exit: i32,
    pub ca_installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_package_state: Option<PackageState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_installed_version: Option<CaVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_candidate_version: Option<CaVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_bundle_present: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair_exit: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recheck_passed: Option<bool>,
    pub source_matches: Option<bool>,
    #[serde(rename = "freeKiB")]
    pub free_kib: Option<u64>,
    pub free_inodes: Option<u64>,
    pub host_free_bytes: u64,
    pub account_bound: bool,
    pub account_conflict: bool,
    pub simulation_exit: Option<i32>,
}
/// Only retain the Debian date release and known stable update suffixes.
/// A custom repository can otherwise embed an identifier in the version.
#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq)]
#[serde(try_from = "String")]
pub(crate) struct CaVersion(String);
impl TryFrom<String> for CaVersion {
    type Error = &'static str;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let invalid = "unexpected certificate version";
        let (date, suffix) = v.split_at_checked(8).ok_or(invalid)?;
        if !date.starts_with("20") || !digits(date) || v.len() > 24 {
            return Err(invalid);
        }
        if suffix.is_empty()
            || suffix.strip_prefix('.').is_some_and(digits)
            || suffix
                .strip_prefix("+deb")
                .and_then(|x| x.split_once('u'))
                .is_some_and(|(release, update)| digits(release) && digits(update))
        {
            Ok(Self(v))
        } else {
            Err(invalid)
        }
    }
}
pub(crate) fn ca_candidate(text: &str) -> Option<CaVersion> {
    let mut candidates = text
        .lines()
        .filter_map(|s| s.trim().strip_prefix("Candidate: "));
    let v = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    CaVersion::try_from(v.to_owned()).ok()
}
pub(crate) fn bundle_present(stat: &str) -> bool {
    let Some((mode, size)) = stat
        .trim()
        .strip_prefix("0:")
        .and_then(|s| s.split_once(':'))
    else {
        return false;
    };
    u32::from_str_radix(mode, 16).is_ok_and(|m| m & 0o170022 == 0o100000)
        && size.parse::<u64>().is_ok_and(|v| v > 0)
}

pub(crate) fn free(text: &str) -> Option<u64> {
    text.lines()
        .nth(1)?
        .split_ascii_whitespace()
        .nth(3)?
        .parse()
        .ok()
}
pub(crate) fn busy(locks: &str) -> bool {
    locks.lines().any(|p| {
        [
            "/var/lib/dpkg/lock",
            "/var/lib/dpkg/lock-frontend",
            "/var/lib/apt/lists/lock",
            "/var/cache/apt/archives/lock",
        ]
        .iter()
        .any(|lock| p.trim().starts_with(lock))
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PackageState {
    NotInstalled,
    ConfigFiles,
    HalfInstalled,
    Unpacked,
    HalfConfigured,
    TriggersAwaited,
    TriggersPending,
    Installed,
}
impl PackageState {
    pub(crate) fn pending(self) -> bool {
        matches!(
            self,
            Self::Unpacked | Self::HalfConfigured | Self::TriggersAwaited | Self::TriggersPending
        )
    }
}

pub(crate) struct Packages {
    pub ca: PackageState,
    pub installed_version: Option<CaVersion>,
    pending: bool,
    damaged: bool,
}
impl Packages {
    // A failed single-package query cannot prove the package is absent.
    // Read the full dpkg inventory once and discard all other names and versions.
    pub(crate) fn parse(code: i32, text: &str, diagnostic: &str) -> Option<Self> {
        use PackageState::*;
        if code != 0
            || !diagnostic.trim().is_empty()
            || text.len() >= 1024 * 1024
            || !text.ends_with('\n')
        {
            return None;
        }
        let mut ca = None;
        let mut installed_version = None;
        let mut pending = false;
        let mut damaged = false;
        for line in text.lines() {
            let (name, rest) = line.split_once('\t')?;
            let (status, version) = rest.split_once('\t')?;
            let state = match status {
                "not-installed" => NotInstalled,
                "config-files" => ConfigFiles,
                "half-installed" => HalfInstalled,
                "unpacked" => Unpacked,
                "half-configured" => HalfConfigured,
                "triggers-awaited" => TriggersAwaited,
                "triggers-pending" => TriggersPending,
                "installed" => Installed,
                _ => return None,
            };
            if name.is_empty() || version.contains('\t') || state == Installed && version.is_empty()
            {
                return None;
            }
            if name == "ca-certificates" {
                if ca.replace(state).is_some() {
                    return None;
                }
                if state == Installed {
                    installed_version = CaVersion::try_from(version.to_owned()).ok();
                }
            }
            pending |= state.pending();
            damaged |= state == HalfInstalled;
        }
        Some(Self {
            ca: ca.unwrap_or(NotInstalled),
            installed_version,
            pending,
            damaged,
        })
    }
    pub(crate) fn repair(&self, audit_ok: bool, code: i32, detail: &str) -> Option<&'static str> {
        if self.damaged {
            return None;
        }
        if !audit_ok
            && self.pending
            && (code == 0 || code == 100 && detail.contains("dpkg was interrupted"))
        {
            return Some("dpkg");
        }
        if audit_ok
            && !self.pending
            && code == 100
            && detail.lines().any(|l| {
                l.starts_with("E: Unmet dependencies") || l.starts_with("Error: Unmet dependencies")
            })
        {
            return Some("dependencies");
        }
        None
    }
}

pub(crate) fn resume(
    packages: Option<&Packages>,
    audit_exit: i32,
    clean: bool,
) -> crate::Result<()> {
    let Some(p) = packages.filter(|_| audit_exit == 0) else {
        return Err(crate::Failure::new(
            "guest",
            "base.apt.inspect",
            "无法核实 dpkg 软件包状态或审计结果。请到「修复与续装」检查原实例。",
        ));
    };
    if !clean || p.pending || p.damaged {
        return Err(crate::Failure::new(
            "guest",
            "base.apt.interrupted",
            if p.ca.pending() {
                "ca-certificates 尚未配置完成。请到「修复与续装」检查原实例，确认完成待配置的软件包并复检后再继续。"
            } else {
                "dpkg 软件包状态异常。请到「修复与续装」检查原实例，复检通过后再继续。"
            },
        ));
    }
    Ok(())
}
pub(crate) fn rechecked(
    packages: Option<&Packages>,
    clean: bool,
    check_exit: i32,
    require_ca: bool,
    bundle: Option<bool>,
) -> bool {
    clean
        && check_exit == 0
        && packages.is_some_and(|p| {
            !p.pending
                && !p.damaged
                && (!require_ca || p.ca == PackageState::Installed && bundle == Some(true))
        })
}
pub(crate) fn safe_plan(stdout: &str) -> bool {
    stdout.len() < 1024 * 1024
        && !stdout
            .lines()
            .any(|l| l.starts_with("Remv ") || l.starts_with("Purg ") || l.contains("DOWNGRADED"))
        && stdout
            .lines()
            .any(|l| l.starts_with("Inst ") || l.starts_with("Conf "))
}
#[test]
fn repair_needs_specific_evidence() {
    assert_eq!(
        free("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sdc 200 10 190 5% /"),
        Some(190)
    );
    assert_eq!(free("failed"), None);
    assert!(busy("/var/lib/dpkg/lock-frontend"));
    assert!(!busy("/var/log/other.lock"));
    let pending = Packages::parse(0, "dpkg\tinstalled\t1\nexample\tunpacked\t2\n", "").unwrap();
    assert_eq!(
        pending.repair(false, 100, "Error: dpkg was interrupted"),
        Some("dpkg")
    );
    assert_eq!(pending.repair(true, 0, ""), None);
    let damaged = Packages::parse(0, "example\thalf-installed\t1\n", "").unwrap();
    assert_eq!(damaged.repair(false, 0, ""), None);
    let installed = Packages::parse(0, "example\tinstalled\t1\n", "").unwrap();
    assert_eq!(
        installed.repair(true, 100, "E: Unmet dependencies."),
        Some("dependencies")
    );
    assert_eq!(installed.repair(true, 100, "E: Network timeout"), None);
    assert_eq!(installed.repair(false, 100, "E: Unmet dependencies"), None);
    assert!(safe_plan("Inst libfoo\nConf libfoo"));
    assert!(!safe_plan("Remv a\nInst b"));
    assert!(!safe_plan("DOWNGRADED\nInst b"));
}

#[test]
fn unfinished_ca_configuration_stops_resume_before_another_install() {
    for state in [
        "half-configured",
        "unpacked",
        "triggers-awaited",
        "triggers-pending",
    ] {
        let p = Packages::parse(
            0,
            &format!("ca-certificates\t{state}\t20250419+deb13u1\n"),
            "",
        )
        .unwrap();
        assert_eq!(serde_json::to_value(p.ca).unwrap(), state);
        assert!(p.installed_version.is_none());
        for clean in [true, false] {
            assert_eq!(
                resume(Some(&p), 0, clean).unwrap_err().reason,
                "base.apt.interrupted"
            );
        }
        assert_eq!(p.repair(false, 0, ""), Some("dpkg"));
        assert!(!rechecked(Some(&p), true, 0, true, Some(true)));
    }
}

#[test]
fn ca_repair_needs_installed_state_bundle_clean_audit_and_dependencies() {
    let p = Packages::parse(0, "ca-certificates\tinstalled\t20250419+deb13u1\n", "").unwrap();
    assert!(p.installed_version.is_some());
    assert!(resume(Some(&p), 0, true).is_ok());
    assert!(resume(Some(&p), 0, false).is_err());
    assert!(resume(Some(&p), 1, false).is_err());
    assert!(rechecked(Some(&p), true, 0, true, Some(true)));
    assert!(!rechecked(Some(&p), true, 0, true, None));
    assert!(!rechecked(Some(&p), true, 0, true, Some(false)));
    assert!(!rechecked(Some(&p), false, 0, true, Some(true)));
    assert!(!rechecked(Some(&p), true, 100, true, Some(true)));
    for text in [
        "dpkg\tinstalled\t1\n",
        "ca-certificates\tconfig-files\t20250419\n",
    ] {
        let bare = Packages::parse(0, text, "").unwrap();
        assert!(resume(Some(&bare), 0, true).is_ok());
        assert!(!rechecked(Some(&bare), true, 0, true, Some(true)));
        assert!(rechecked(Some(&bare), true, 0, false, None));
    }
}

#[test]
fn incomplete_inventory_never_implies_an_absent_package() {
    let line = "ca-certificates\tinstalled\t20250419\n";
    for text in [
        "",
        line.trim_end(),
        "malformed\n",
        "x\tsecret\t1\n",
        &line.repeat(2),
        &line.repeat(40000),
    ] {
        assert!(Packages::parse(0, text, "").is_none());
    }
    assert!(Packages::parse(1, line, "").is_none());
    assert!(Packages::parse(0, line, "warning").is_none());
    assert_eq!(
        resume(None, 0, true).unwrap_err().reason,
        "base.apt.inspect"
    );
    assert!(!rechecked(None, true, 0, false, None));
}

#[test]
fn certificate_metadata_is_filtered_and_requires_a_regular_nonempty_root_bundle() {
    let version =
        ca_candidate("ca-certificates:\n  Installed: 20250419\n  Candidate: 20250419+deb13u1\n")
            .unwrap();
    assert_eq!(serde_json::to_value(version).unwrap(), "20250419+deb13u1");
    for text in [
        "(none)",
        "20250419+secret",
        "20250419\nCandidate: 20250420",
        "http://user@example.invalid",
    ] {
        assert!(ca_candidate(&format!("Candidate: {text}")).is_none());
        assert!(serde_json::from_value::<CaVersion>(serde_json::json!(text)).is_err());
    }
    assert!(bundle_present("0:81a4:1234\n"));
    for status in [
        "0:81a4:0",
        "1000:81a4:1234",
        "0:81b6:1234",
        "0:a1ff:1234",
        "0:41ed:4096",
    ] {
        assert!(!bundle_present(status));
    }
}
