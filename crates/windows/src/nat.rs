//! Keep requested and effective WSL 2 networking separate. Reading a preference
//! must never start a distribution or write a Windows setting.
use crate::{Failure, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub configured: String,
    pub actual: Option<String>,
    pub recommended: &'static str,
    pub state: &'static str,
    #[serde(skip)]
    pub candidate: Option<String>,
}
impl Status {
    pub fn restricted(&self) -> bool {
        // An older mode can still be active until the VM restarts.
        match self.state {
            "verified" | "fallback" | "bootstrap" | "idle" => false,
            "restart" => self.actual.as_deref().and_then(canonical).is_none(),
            _ => true,
        }
    }
    pub fn target_mode(&self, choice: &str) -> Result<&'static str> {
        resolve(choice, self.recommended)
    }
    pub fn is_nat(&self) -> bool {
        matches!(self.configured.as_str(), "default" | "nat")
            && self.actual.as_deref() == Some("nat")
    }
}

// The older spelling is accepted by both generations of WSL. Keep the raw
// name in diagnostics so users can compare it directly with wslinfo.
pub(crate) fn canonical(mode: &str) -> Option<&'static str> {
    match mode {
        "nat" => Some("nat"),
        "mirrored" => Some("mirrored"),
        "consomme" | "virtioproxy" => Some("virtioproxy"),
        "none" => Some("none"),
        "bridged" => Some("bridged"),
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn recommendation(build: Option<u32>) -> &'static str {
    if build.is_some_and(|b| b >= 22621) {
        "mirrored"
    } else {
        "nat"
    }
}

fn resolve(choice: &str, recommended: &str) -> Result<&'static str> {
    match canonical(if choice == "auto" {
        recommended
    } else {
        choice
    }) {
        Some("mirrored") if recommended != "mirrored" => Err(Failure::new(
            "network",
            "network.mirrored-unavailable",
            "镜像模式需要 Windows 11 22H2 或更高版本，请选择自动推荐或 NAT。",
        )),
        Some(mode @ ("nat" | "mirrored" | "virtioproxy" | "none")) => Ok(mode),
        _ => Err(Failure::new(
            "network",
            "network.mode-invalid",
            "请选择可切换的 WSL 2 网络模式。",
        )),
    }
}
pub const NOT_NAT: Failure = Failure::new(
    "network",
    "network.nat-required",
    "未通过 NAT 核验。检查其他网络模式请使用 network verify-mode。",
);
pub const BLOCKED: Failure = Failure::new(
    "network",
    "network.mode-required",
    "无法核实 WSL 2 网络模式。请检查网络配置，切换后手动重启 WSL 并重新检测。",
);
#[cfg(any(windows, test))]
const CONFIG: Failure = Failure::new(
    "network",
    "network.config",
    "无法安全更新 .wslconfig，请检查文件、权限、重复配置和系统策略。",
);

#[cfg(any(windows, test))]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, serde::Deserialize)]
enum Mark {
    Pending,
    Verified,
}

#[cfg(any(windows, test))]
#[derive(Serialize, serde::Deserialize)]
struct Stamp {
    boot: u64,
    configured: String,
    mark: Mark,
}

#[cfg(any(windows, test))]
impl Stamp {
    fn current(&self, configured: &str, boot: u64) -> Option<Mark> {
        (self.configured == configured && crate::ticket::same_boot(self.boot, boot))
            .then_some(self.mark)
    }
}

#[cfg(any(windows, test))]
fn status(
    configured: String,
    actual: Option<String>,
    candidate: Option<String>,
    mark: Option<Mark>,
    recommended: &'static str,
) -> Status {
    let expected = if configured == "default" {
        Some("nat")
    } else {
        canonical(&configured)
    };
    let state = match (expected, actual.as_deref()) {
        (None, _) => "unsupported",
        (_, Some(mode)) if canonical(mode).is_none() => "unknown",
        (_, Some(mode)) if canonical(mode) == expected => "verified",
        (_, Some(_)) if mark == Some(Mark::Pending) => "restart",
        (_, Some(_)) => "fallback",
        (_, None) if candidate.is_none() => "bootstrap",
        (_, None) => match mark {
            Some(Mark::Pending) => "restart",
            Some(Mark::Verified) => "idle",
            None => "stopped",
        },
    };
    Status {
        configured,
        actual,
        recommended,
        state,
        candidate,
    }
}

#[cfg(any(windows, test))]
fn parse(raw: &[u8], target: Option<&str>) -> Result<(String, Vec<u8>)> {
    if raw.len() > 1024 * 1024 {
        return Err(CONFIG);
    }
    let le = raw.starts_with(&[255, 254]);
    let text = if le {
        if !raw.len().is_multiple_of(2) {
            return Err(CONFIG);
        }
        String::from_utf16(
            &raw[2..]
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| CONFIG)?
    } else {
        std::str::from_utf8(raw)
            .map_err(|_| CONFIG)?
            .trim_start_matches('\u{feff}')
            .to_owned()
    };
    if text.contains('\0') {
        return Err(CONFIG);
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    let mut in_wsl = false;
    let mut legacy = false;
    let mut insert = None;
    let mut mode = None;
    let mut migrated = false;
    for line in text.split_inclusive('\n') {
        let body = line.split(['#', ';']).next().unwrap_or_default();
        let item = body.trim();
        if item.starts_with('[') {
            if !item.ends_with(']') {
                return Err(CONFIG);
            }
            let section = item[1..item.len() - 1].trim();
            in_wsl = section.eq_ignore_ascii_case("wsl2");
            legacy = section.eq_ignore_ascii_case("experimental");
            if in_wsl && insert.replace(out.len() + line.len()).is_some() {
                return Err(CONFIG);
            }
        } else if (in_wsl || legacy)
            && let Some((key, val)) = body.split_once('=')
            && key.trim().eq_ignore_ascii_case("networkingMode")
        {
            let val = val.trim();
            if val.is_empty() || mode.is_some() {
                return Err(CONFIG);
            }
            mode = Some(val.to_ascii_lowercase());
            let Some(target) = target else {
                out.push_str(line);
                continue;
            };
            if legacy {
                // Keep the original comment while moving the obsolete key to [wsl2].
                migrated = true;
                out.push_str(&line[body.trim_end().len()..]);
                continue;
            }
            let end = body.trim_end().len();
            out.push_str(&line[..end - val.len()]);
            if mode.as_deref().and_then(canonical) == Some(target) {
                out.push_str(val);
            } else {
                out.push_str(target);
            }
            out.push_str(&line[end..]);
            continue;
        }
        out.push_str(line);
    }
    if let Some(target) = target
        && (mode.is_none() || migrated)
    {
        if let Some(at) = insert {
            let separator = if out[..at].ends_with('\n') { "" } else { eol };
            out.insert_str(at, &format!("{separator}networkingMode={target}{eol}"));
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(eol)
            }
            out.push_str(&format!("[wsl2]{eol}networkingMode={target}{eol}"));
        }
    }
    let encoded = if le {
        [255, 254]
            .into_iter()
            .chain(out.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()
    } else {
        if raw.starts_with(&[239, 187, 191]) {
            out.insert(0, '\u{feff}')
        }
        out.into_bytes()
    };
    if encoded.len() > 1024 * 1024 {
        return Err(CONFIG);
    }
    let set = mode.is_some();
    let configured = mode
        .filter(|s| canonical(s).is_some())
        .unwrap_or_else(|| if set { "unknown" } else { "default" }.to_owned());
    Ok((configured, encoded))
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::{host, native};
    use std::{
        fs,
        io::{self, Read, Write},
        os::windows::fs::MetadataExt,
        path::Path,
    };
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    const KEY: &str = r"Software\wslctl";
    const STAMP: &str = "NetworkModeV1";

    fn mark(configured: &str) -> Option<Mark> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY).ok()?;
        let boot = native::boot();
        match key.get_value::<String, _>(STAMP) {
            Ok(data) => {
                return serde_json::from_str::<Stamp>(&data)
                    .ok()?
                    .current(configured, boot);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => return None,
        }
        // A pre-upgrade NAT check can never authorize another mode.
        if matches!(configured, "nat" | "default") {
            for (name, mark) in [
                ("NatRestartBoot", Mark::Pending),
                ("NatVerifiedBoot", Mark::Verified),
            ] {
                if key
                    .get_value::<u64, _>(name)
                    .is_ok_and(|b| crate::ticket::same_boot(b, boot))
                {
                    return Some(mark);
                }
            }
        }
        None
    }
    fn record(configured: &str, mark: Mark) -> Result<()> {
        let data = serde_json::to_string(&Stamp {
            boot: native::boot(),
            configured: configured.to_owned(),
            mark,
        })
        .map_err(|_| CONFIG)?;
        RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(KEY)
            .and_then(|(k, _)| k.set_value(STAMP, &data))
            .map_err(|_| CONFIG)
    }
    fn read(file: &Path) -> Result<Option<Vec<u8>>> {
        host::path_check(file)?;
        match file.symlink_metadata() {
            Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 && m.len() <= 1048576 => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(CONFIG),
        }
        let mut bytes = vec![];
        fs::File::open(file)
            .and_then(|f| f.take(1048577).read_to_end(&mut bytes))
            .map_err(|_| CONFIG)?;
        Ok(Some(bytes))
    }
    pub(super) fn configured() -> Result<String> {
        let file = native::profile()?.join(".wslconfig");
        Ok(parse(&read(&file)?.unwrap_or_default(), None)?.0)
    }
    fn inspect(allow_start: Option<&str>) -> Result<Status> {
        let config = configured()?;
        let compatible = config != "unknown";
        let recommended = recommendation(host::windows_build());
        if allow_start.is_some() && !compatible {
            return Err(BLOCKED);
        }
        // A checkpoint deliberately blocks all wsl.exe calls until the platform
        // update finishes. Only platform preparation may cross that barrier.
        if let Err(e) = host::wizard::platform::gate() {
            if allow_start.is_some()
                || (e.reason != crate::runtime::RESTART.reason
                    && e.reason != crate::runtime::UPDATE_REQUIRED.reason)
            {
                return Err(e);
            }
            let mut result = status(config, None, None, None, recommended);
            if compatible {
                result.state = "platform";
            }
            return Ok(result);
        }
        let stamp = mark(&config);
        let targets = host::manager::network_targets()?;
        let eligible = |i: &crate::management::Instance| {
            i.version == 2 && i.backup() && i.kind != crate::management::Kind::Linked
        };
        let candidate = targets
            .iter()
            .find(|i| eligible(i) && i.running)
            .or_else(|| targets.iter().find(|i| eligible(i)));
        let target = if let Some(name) = allow_start {
            Some(
                targets
                    .iter()
                    .find(|i| i.name == name && eligible(i))
                    .ok_or(BLOCKED)?,
            )
        } else {
            candidate.filter(|i| i.running)
        };
        let actual = if let Some(i) = target {
            Some(host::network_mode(&i.id).unwrap_or_else(|_| "unknown".into()))
        } else if targets.iter().any(|i| i.version == 2 && i.running) {
            Some("unknown".to_owned())
        } else {
            None
        };
        let mut result = status(
            config,
            actual,
            candidate.map(|i| i.name.clone()),
            stamp,
            recommended,
        );
        if target.is_none() && result.state == "unknown" && candidate.is_some() {
            result.state = "stopped";
        }
        Ok(result)
    }
    pub fn detect() -> Result<Status> {
        inspect(None)
    }
    fn confirmed(mut result: Status) -> Result<Status> {
        // An explicit probe confirms what WSL actually runs. A policy or a
        // fallback may leave it different from the user's chosen setting.
        if result.state == "restart" && result.actual.is_some() {
            result.state = "fallback";
        }
        if matches!(result.state, "verified" | "fallback") {
            record(&result.configured, Mark::Verified)?;
        }
        Ok(result)
    }
    pub fn verify(name: &str) -> Result<Status> {
        confirmed(inspect(Some(name))?)
    }
    /// User-initiated recheck. A passive status query never modifies preferences.
    pub fn recheck() -> Result<Status> {
        confirmed(detect()?)
    }
    pub fn require_running(id: &str) -> Result<()> {
        if configured()? == "unknown" {
            return Err(BLOCKED);
        }
        host::network_mode(id).map(drop)
    }
    pub fn switch_mode(choice: &str) -> Result<Status> {
        let target = resolve(choice, recommendation(host::windows_build()))?;
        let root = native::profile()?;
        let file = root.join(".wslconfig");
        let state = native::local()?.join("state-v3");
        host::path_check(&state.join("task.lock"))?;
        let _lock = wslctl_storage::Store::lock(&state).map_err(|_| CONFIG)?;
        let previous = read(&file)?;
        let (_, bytes) = parse(previous.as_deref().unwrap_or_default(), Some(target))?;
        if previous.as_ref() != Some(&bytes) {
            let mut temp = tempfile::NamedTempFile::new_in(&root).map_err(|_| CONFIG)?;
            temp.write_all(&bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(|_| CONFIG)?;
            if let Some(orig) = &previous {
                let mut backup = tempfile::Builder::new()
                    .prefix(".wslconfig.wslctl-")
                    .suffix(".bak")
                    .tempfile_in(&root)
                    .map_err(|_| CONFIG)?;
                backup
                    .write_all(orig)
                    .and_then(|()| backup.as_file().sync_all())
                    .map_err(|_| CONFIG)?;
                backup.keep().map_err(|_| CONFIG)?;
            }
            if read(&file)? != previous {
                return Err(CONFIG);
            }
            if previous.is_some() {
                temp.persist(file).map_err(|_| CONFIG)?;
            } else {
                temp.persist_noclobber(file).map_err(|_| CONFIG)?;
            }
            record(target, Mark::Pending)?;
        }
        let result = detect()?;
        if result.state == "verified" {
            record(&result.configured, Mark::Verified)?;
        }
        Ok(result)
    }
}
#[cfg(windows)]
pub use windows::*;
#[cfg(not(windows))]
pub fn recheck() -> Result<Status> {
    Err(BLOCKED)
}
#[cfg(not(windows))]
pub fn detect() -> Result<Status> {
    Err(BLOCKED)
}
#[cfg(not(windows))]
pub fn verify(_: &str) -> Result<Status> {
    Err(BLOCKED)
}
#[cfg(not(windows))]
pub fn switch_mode(_: &str) -> Result<Status> {
    Err(BLOCKED)
}
/// Preserve the legacy command's refusal to start a non-NAT configuration.
pub fn verify_nat(name: &str) -> Result<Status> {
    #[cfg(windows)]
    if !matches!(windows::configured()?.as_str(), "nat" | "default") {
        return Err(NOT_NAT);
    }
    verify(name)
}
pub fn switch() -> Result<Status> {
    switch_mode("nat")
}
#[cfg(windows)]
pub(crate) fn require_setup() -> Result<()> {
    guard(Some("platform"))
}

#[cfg(windows)]
pub(crate) fn require_start() -> Result<()> {
    guard(Some("stopped"))
}

pub fn require() -> Result<()> {
    guard(None)
}
fn guard(exception: Option<&str>) -> Result<()> {
    let current = detect().map_err(|_| BLOCKED)?;
    if current.restricted() && Some(current.state) != exception {
        Err(BLOCKED)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn to_nat(raw: &[u8]) -> Result<(String, Vec<u8>)> {
        parse(raw, Some("nat"))
    }
    #[test]
    fn preserves_config() {
        let text = "\u{feff}# abc\r\n[WSL2]\r\n  networkingMode = Mirrored  # local\r\n[other]\r\nkey=2\r\n";
        let (mode, bytes) = to_nat(text.as_bytes()).unwrap();
        assert_eq!(mode, "mirrored");
        assert_eq!(bytes, text.replace("Mirrored", "nat").as_bytes());
        assert_eq!(to_nat(&bytes).unwrap(), ("nat".into(), bytes));
        for input in [
            "",
            "[wsl2]",
            "[wsl2]\n[other]\nnetworkingMode=none",
            "\u{feff}[boot]\n",
        ] {
            let (mode, bytes) = to_nat(input.as_bytes()).unwrap();
            assert_eq!(mode, "default");
            assert_eq!(to_nat(&bytes).unwrap().0, "nat");
        }
        for input in [
            "[wsl2]\nnetworkingMode=nat\nNetworkingMode=mirrored",
            "[wsl2]\n[wsl2]",
            "[wsl2",
            "x\0y",
        ] {
            assert!(to_nat(input.as_bytes()).is_err())
        }
    }
    #[test]
    fn moves_legacy_mode_and_preserves_utf16() {
        let original = "[experimental]\r\nnetworkingMode=mirrored # legacy\r\n[wsl2]\r\nmemory=4GB";
        let encode = |s: &str| {
            [255, 254]
                .into_iter()
                .chain(s.encode_utf16().flat_map(u16::to_le_bytes))
                .collect::<Vec<_>>()
        };
        let (mode, changed) = to_nat(&encode(original)).unwrap();
        assert_eq!(mode, "mirrored");
        assert_eq!(
            changed,
            encode("[experimental]\r\n # legacy\r\n[wsl2]\r\nnetworkingMode=nat\r\nmemory=4GB")
        );
        assert_eq!(to_nat(&changed).unwrap(), ("nat".into(), changed));
        assert!(to_nat(&[255, 254, 0]).is_err());
        assert!(to_nat(&vec![b'x'; 1048577]).is_err());
        // An edit must not grow a readable file past the safe read limit.
        assert!(to_nat(&vec![b'x'; 1048576]).is_err());
    }

    #[test]
    fn auto_chooses_only_compatible_modes_and_rejects_unknown_input() {
        for build in [None, Some(19045), Some(22000), Some(22620)] {
            let recommended = recommendation(build);
            assert_eq!(resolve("auto", recommended).unwrap(), "nat");
            assert_eq!(
                resolve("mirrored", recommended).unwrap_err().reason,
                "network.mirrored-unavailable"
            );
        }
        for build in [22621, 26100] {
            assert_eq!(
                resolve("auto", recommendation(Some(build))).unwrap(),
                "mirrored"
            );
        }
        for choice in ["bridged", "default", "unknown", "nat\nfoo=bar", ""] {
            assert!(resolve(choice, "mirrored").is_err());
        }
    }

    #[test]
    fn only_changes_the_requested_key_and_preserves_aliases() {
        let original =
            "[wsl2]\nnetworkingMode=Bridged ; old\nvmSwitch=Test\n[other]\nnetworkingMode=nat\n";
        assert_eq!(
            parse(original.as_bytes(), None).unwrap().1,
            original.as_bytes()
        );
        for choice in ["auto", "mirrored", "nat", "none", "virtioproxy", "consomme"] {
            let target = resolve(choice, "mirrored").unwrap();
            let (prior, bytes) = parse(original.as_bytes(), Some(target)).unwrap();
            assert_eq!(prior, "bridged");
            assert_eq!(bytes, original.replace("Bridged", target).as_bytes());
            assert_eq!(parse(&bytes, Some(target)).unwrap().1, bytes);
            let created = parse(&[], Some(target)).unwrap().1;
            assert_eq!(
                created,
                format!("[wsl2]\nnetworkingMode={target}\n").as_bytes()
            );
        }
        let existing = b"[wsl2]\nnetworkingMode=Consomme\n";
        assert_eq!(parse(existing, Some("virtioproxy")).unwrap().1, existing);
    }

    fn active(configured: &str, actual: &str, stamp: Option<Mark>) -> Status {
        status(
            configured.into(),
            Some(actual.into()),
            Some("D".into()),
            stamp,
            "mirrored",
        )
    }
    #[test]
    fn known_modes_allow_writes_including_runtime_fallbacks() {
        for mode in [
            "mirrored",
            "nat",
            "none",
            "virtioproxy",
            "consomme",
            "bridged",
        ] {
            let result = active(mode, mode, None);
            assert_eq!(result.state, "verified");
            assert!(!result.restricted());
            assert_eq!(result.is_nat(), mode == "nat");
            let mut stale = active(mode, "unknown", None);
            assert!(stale.restricted());
            stale = active("unknown", mode, None);
            assert!(stale.restricted());
        }
        for (config, actual) in [
            ("mirrored", "nat"),
            ("default", "virtioproxy"),
            ("nat", "consomme"),
        ] {
            let fallback = active(config, actual, None);
            assert_eq!(fallback.state, "fallback");
            assert_eq!(fallback.actual.as_deref(), Some(actual));
            assert!(!fallback.restricted());
            assert!(!fallback.is_nat());
        }
        assert!(active("default", "nat", None).is_nat());
        assert_eq!(active("virtioproxy", "consomme", None).state, "verified");
        let waiting = active("mirrored", "nat", Some(Mark::Pending));
        assert_eq!(waiting.state, "restart");
        assert!(!waiting.restricted());
    }

    #[test]
    fn verification_does_not_cross_a_boot_or_configuration_change() {
        let stamp = Stamp {
            boot: 100,
            configured: "nat".into(),
            mark: Mark::Verified,
        };
        assert_eq!(stamp.current("nat", 101), Some(Mark::Verified));
        assert_eq!(stamp.current("mirrored", 100), None);
        assert_eq!(stamp.current("nat", 200), None);
        let stopped = |mark| status("mirrored".into(), None, Some("A".into()), mark, "mirrored");
        assert!(stopped(None).restricted());
        assert!(stopped(Some(Mark::Pending)).restricted());
        assert!(!stopped(Some(Mark::Verified)).restricted());
        let new = status("default".into(), None, None, None, "mirrored");
        assert_eq!(new.state, "bootstrap");
        assert!(!new.restricted());
        assert_eq!(new.target_mode("auto").unwrap(), "mirrored");
        assert!(
            serde_json::to_value(stopped(None))
                .unwrap()
                .get("candidate")
                .is_none()
        );
    }
}
