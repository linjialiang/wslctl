//! Pure checks for the Windows WSL client and the newly registered distribution.
use super::Failure;
use wslctl_storage::{Phase, Target, Task, valid_codename, valid_version_id};

pub(crate) fn install_args<'a>(t: &'a Target, name: &'a str) -> [&'a str; 10] {
    [
        "--install",
        "-d",
        name,
        "--name",
        &t.distro,
        "--location",
        &t.location,
        "--version",
        "2",
        "--no-launch",
    ]
}

pub(crate) const TIMEOUT: Failure = Failure::new(
    "import",
    "windows.wsl-online-timeout",
    "连接微软官方 WSL 服务异常。wsl --list --online 等待 30 秒超时，未安装 Debian。请检查网络、DNS、代理和防火墙后重试。",
);
pub(crate) const FAILED: Failure = Failure::new(
    "import",
    "windows.wsl-online-failed",
    "连接微软官方 WSL 服务异常，未安装 Debian。请在终端运行 wsl --list --online，检查 WSL 服务、网络和代理后重试。",
);
pub(crate) const INVALID: Failure = Failure::new(
    "import",
    "windows.wsl-online-invalid",
    "连接微软官方 WSL 服务异常。在线列表格式无法识别，未安装 Debian。请检查 wsl --list --online 的输出后重试。",
);
pub(crate) const EMPTY: Failure = Failure::new(
    "import",
    "windows.wsl-online-empty",
    "微软 WSL 官方列表中没有可安装的 Debian 发行版。请稍后重新检测。",
);
pub(crate) const CHOICE: Failure = Failure::new(
    "import",
    "windows.wsl-online-choice",
    "未确认有效的 Debian 发行版，请重新检测后选择。",
);
pub(crate) const UNAVAILABLE: Failure = Failure::new(
    "import",
    "windows.wsl-online-unavailable",
    "指定的 Debian 名称未出现在微软 WSL 在线列表中。请重新选择，或使用 resume --distribution 指定列表中的名称。",
);

// The non-elevated CLI sees only the child process exit status. Preserve
// the precise online failure without relaying stdout, URLs or task data.
const ELEVATED_ONLINE: [(u8, Failure); 10] = [
    (26, crate::runtime::NATIVE_FAILED),
    (27, crate::runtime::UNKNOWN),
    (28, crate::runtime::DIGEST),
    (29, crate::runtime::BUSY),
    (20, TIMEOUT),
    (21, FAILED),
    (22, INVALID),
    (23, EMPTY),
    (24, CHOICE),
    (25, UNAVAILABLE),
];
pub(crate) fn encode_elevated(mut failure: Failure) -> Failure {
    if let Some((code, _)) = ELEVATED_ONLINE
        .iter()
        .find(|(_, e)| e.reason == failure.reason)
    {
        failure.code = *code;
    }
    failure
}
pub(crate) fn decode_elevated(code: u8) -> Option<Failure> {
    ELEVATED_ONLINE
        .into_iter()
        .find_map(|(key, failure)| (key == code).then_some(failure))
}

/// WSL prints a localized introduction before its NAME / FRIENDLY NAME table.
/// Accept only identifiers in column one, never examples or a friendly name.
#[cfg(test)]
fn online_names(code: i32, stdout: &str) -> super::Result<Vec<String>> {
    debian_only(online_catalog(code, stdout)?)
}

pub(crate) fn debian_only(all: Vec<String>) -> super::Result<Vec<String>> {
    let names: Vec<_> = all
        .into_iter()
        .filter(|n| wslctl_storage::valid_distribution(n))
        .collect();
    if names.is_empty() {
        return Err(EMPTY);
    }
    Ok(names)
}

pub(crate) fn online_catalog(code: i32, stdout: &str) -> super::Result<Vec<String>> {
    if code != 0 {
        return Err(FAILED);
    }
    if stdout.contains(['\0', '\u{fffd}']) {
        return Err(INVALID);
    }
    let mut rows = stdout.trim_start_matches('\u{feff}').lines();
    if !rows.any(|line| {
        let mut parts = line.split_whitespace();
        matches!(parts.next(), Some("NAME" | "名称"))
            && matches!(
                parts.next(),
                Some("FRIENDLY" | "友好名称" | "易记名称" | "显示名称")
            )
    }) {
        return Err(INVALID);
    }
    let mut entries = 0;
    let mut names = Vec::<String>::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows.filter(|line| !line.trim().is_empty()) {
        let mut fields = row.split_whitespace();
        let name = fields.next().ok_or(INVALID)?;
        if fields.next().is_none() || name == "NAME" || name == "名称" {
            return Err(INVALID);
        }
        entries += 1;
        if crate::library::official_name(name) && seen.insert(name.to_ascii_lowercase()) {
            names.push(name.to_owned());
        }
    }
    if entries == 0 {
        return Err(INVALID);
    }
    if names.is_empty() {
        return Err(EMPTY);
    }
    Ok(names)
}

pub(crate) fn registration_id(id: &str) -> bool {
    let Some(s) = id.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    s.len() == 36
        && s != "00000000-0000-0000-0000-000000000000"
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// Only the documented getent "key not found" result means the name is free.
pub(crate) fn account_exists(
    db: &str,
    key: &str,
    code: i32,
    stdout: &str,
    stderr: &str,
) -> Option<bool> {
    if code == 2 && stdout.is_empty() && stderr.is_empty() {
        return Some(false);
    }
    if code != 0 || stdout.lines().count() != 1 {
        return None;
    }
    let mut fields = stdout.trim_end_matches('\n').split(':');
    let first = fields.next()?;
    let id = fields.nth(1)?;
    if !matches!(db, "passwd" | "group") || id.parse::<u32>().is_err() {
        return None;
    }
    let matches = if key.parse::<u32>().is_ok() {
        id == key
    } else {
        first == key
    };
    matches.then_some(true)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DebianInfo {
    pub version_id: String,
    pub codename: String,
}
impl DebianInfo {
    pub fn parse(os: &str) -> Option<Self> {
        let field = |key: &str| {
            let mut values = os.lines().filter_map(|line| line.strip_prefix(key));
            let value = values.next()?;
            if values.next().is_some() {
                return None;
            }
            Some(
                value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                    .unwrap_or(value),
            )
        };
        let version_id = field("VERSION_ID=")?;
        let codename = field("VERSION_CODENAME=")?;
        if field("ID=")? != "debian"
            || !valid_version_id(version_id)
            || !valid_codename(codename)
            || (version_id.split('.').next() == Some("13")) != (codename == "trixie")
        {
            return None;
        }
        Some(Self {
            version_id: version_id.to_owned(),
            codename: codename.to_owned(),
        })
    }
    pub fn matches(&self, task: &Task) -> bool {
        match task.phase {
            Phase::Inspect => task.version_id.is_none() && task.codename.is_none(),
            Phase::Complete | Phase::Verify => {
                task.codename.as_deref() == Some(&self.codename)
                    && (task.version_id.as_deref() == Some(&self.version_id)
                        || task.phase == Phase::Complete && task.version_id.is_none())
            }
            _ => false,
        }
    }
}

/// The presence of a custom OOBE default UID changes how a new account
/// can be created. Never silently select a different identity.
pub(crate) fn default_uid(conf: &str) -> Result<Option<u32>, ()> {
    let mut oobe = false;
    let mut uid = None;
    for raw in conf.lines() {
        let line = raw.split(['#', ';']).next().unwrap_or_default().trim();
        if line.starts_with('[') {
            oobe = line.eq_ignore_ascii_case("[oobe]");
        } else if oobe
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("defaultUid")
        {
            if uid.is_some() {
                return Err(());
            }
            uid = Some(value.trim().parse::<u32>().map_err(|_| ())?);
        }
    }
    Ok(uid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uac_exit_does_not_mask_online_errors_or_collide_with_normal_statuses() {
        for (code, e) in ELEVATED_ONLINE {
            assert_eq!(encode_elevated(e).code, code);
            let restored = decode_elevated(code).unwrap();
            assert_eq!(restored.reason, e.reason);
            assert_eq!(restored.code, 1);
        }
        for code in [0, 1, 2, 3, 4, 130] {
            assert!(decode_elevated(code).is_none());
        }
    }
    #[test]
    fn separate_debian_choices_and_generic_official_names() {
        let rows = "以下是可安装的发行版\nNAME          FRIENDLY NAME\nUbuntu-24.04 Ubuntu\nDebian Debian GNU/Linux\nDebian-13 Debian 13\nDEBIAN-13 duplicate\nkali-linux Kali\n";
        assert_eq!(
            online_catalog(0, rows).unwrap(),
            ["Ubuntu-24.04", "Debian", "Debian-13", "kali-linux"]
        );
        assert_eq!(online_names(0, rows).unwrap(), ["Debian", "Debian-13"]);
        assert_eq!(
            online_names(0, "名称  友好名称\nDebian Debian GNU/Linux").unwrap(),
            ["Debian"]
        );
    }
    #[test]
    fn parse_native_online_table_only() {
        let text = "使用 wsl --install -d Debian\r\r\nNAME           FRIENDLY NAME\r\nUbuntu            Debian testing\r\nDebian-13    Debian 13\r\nDebian   Debian GNU/Linux\r\ndebian-13    Duplicate\r\nDebianFake    Invalid\r\n";
        for bytes in [
            text.as_bytes().to_vec(),
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            assert_eq!(
                online_names(0, &crate::decode(&bytes)).unwrap(),
                ["Debian-13", "Debian"]
            );
        }
        assert_eq!(
            online_names(0, "\u{feff}  名称\t友好名称\n Debian\tDebian GNU/Linux").unwrap(),
            ["Debian"]
        );
        assert_eq!(online_names(-1, text).unwrap_err().reason, FAILED.reason);
        assert_eq!(
            online_names(0, "NAME    FRIENDLY NAME\nUbuntu  Debian")
                .unwrap_err()
                .reason,
            EMPTY.reason
        );
        for bad in [
            "",
            "Debian GNU/Linux",
            "NAME FRIENDLY NAME\n",
            "NAME FRIENDLY NAME\nDebian",
            "NAME FRIENDLY NAME\nDebian x\0",
        ] {
            assert_eq!(online_names(0, bad).unwrap_err().reason, INVALID.reason);
        }
    }
    #[test]
    fn install_keeps_source_and_instance_separate() {
        let t = Target {
            distro: "Demo".into(),
            location: r"D:\WSL 测试\Demo".into(),
        };
        assert_eq!(
            install_args(&t, "Debian-13"),
            [
                "--install",
                "-d",
                "Debian-13",
                "--name",
                "Demo",
                "--location",
                r"D:\WSL 测试\Demo",
                "--version",
                "2",
                "--no-launch"
            ]
        );
        assert!(registration_id("{01234567-abcd-EF90-7890-0123456789ab}"));
        assert!(!registration_id("{fake}"));
        assert!(!registration_id("{00000000-0000-0000-0000-000000000000}"));
    }
    #[test]
    fn getent_absence_must_be_explicit_and_conflict_must_match_the_key() {
        let account = "dev:x:1000:1000::/home/dev:/bin/bash\n";
        assert_eq!(account_exists("passwd", "dev", 0, account, ""), Some(true));
        assert_eq!(account_exists("passwd", "1000", 0, account, ""), Some(true));
        assert_eq!(
            account_exists("group", "staff", 0, "staff:x:50:\n", ""),
            Some(true)
        );
        assert_eq!(account_exists("passwd", "other", 0, account, ""), None);
        assert_eq!(account_exists("passwd", "1001", 0, account, ""), None);
        assert_eq!(account_exists("passwd", "dev", 2, "", ""), Some(false));
        assert_eq!(account_exists("passwd", "dev", 2, "", "wsl failure"), None);
        assert_eq!(account_exists("passwd", "dev", 1, "", ""), None);
        assert_eq!(account_exists("passwd", "dev", 0, "", ""), None);
    }
    #[test]
    fn release_is_unambiguous_and_once_recorded_cannot_change() {
        let text = "ID=debian\nVERSION_ID=\"13\"\nVERSION_CODENAME=trixie\n";
        let info = DebianInfo::parse(text).unwrap();
        for invalid in [
            text.replace("debian", "ubuntu"),
            text.replace("trixie", "bookworm"),
            text.replace("13", "12"),
            text.replace("trixie", ""),
            text.replace("trixie", "../trixie"),
            text.replace("13", "13.0b"),
            format!("{text}ID=debian"),
            text.replace("\"13\"", "\"13"),
        ] {
            assert!(DebianInfo::parse(&invalid).is_none());
        }
        let mut t = Task::new(
            Target {
                distro: "D".into(),
                location: "L".into(),
            },
            "u".into(),
        );
        t.phase = Phase::Inspect;
        assert!(info.matches(&t));
        t.phase = Phase::Verify;
        assert!(!info.matches(&t));
        t.codename = Some(info.codename.clone());
        t.version_id = Some(info.version_id.clone());
        assert!(info.matches(&t));
        t.version_id = Some("12".into());
        assert!(!info.matches(&t));
        t.version_id = None;
        t.phase = Phase::Complete;
        assert!(info.matches(&t));
        t.codename = Some("bookworm".into());
        assert!(!info.matches(&t));
    }
    #[test]
    fn oobe_default_uid_is_unique_and_section_scoped() {
        assert_eq!(
            default_uid("[oobe]\ndefaultUid = 1000\n[other]\ndefaultUid=5"),
            Ok(Some(1000))
        );
        assert_eq!(default_uid("[other]\ndefaultUid=999"), Ok(None));
        assert!(default_uid("[oobe]\ndefaultUid=1\ndefaultUid=2").is_err());
        assert!(default_uid("[oobe]\ndefaultUid=wrong").is_err());
    }
}
