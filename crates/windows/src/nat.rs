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
    #[serde(skip)]
    pub candidate_id: Option<String>,
}
impl Status {
    /// The explicit CLI verifier needs a live reading. Operations never depend on it.
    pub fn has_runtime_mode(&self) -> bool {
        self.actual.as_deref().and_then(canonical).is_some()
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
const RECOMMENDED: &str = "mirrored";

/// Ignore warning lines, even ones that mention a mode by name. WSL can
/// prepend a UTF-16 diagnostic to a guest's UTF-8 stdout on startup.
#[cfg(any(windows, test))]
pub(crate) fn decode_mode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).replace('\0', "")
}

#[cfg(any(windows, test))]
pub(crate) fn runtime_mode(code: i32, text: &str) -> Option<String> {
    if code != 0 {
        return None;
    }
    let mut result = None;
    for line in text.lines() {
        let name = line
            .trim()
            .trim_start_matches('\u{feff}')
            .trim()
            .to_ascii_lowercase();
        let Some(mode) = canonical(&name) else {
            continue;
        };
        if result
            .as_deref()
            .and_then(canonical)
            .is_some_and(|seen| seen != mode)
        {
            return None;
        }
        result = Some(name);
    }
    result
}

/// Rechecking a running guest does not restart the shared WSL VM. Only a
/// kernel boot after the configuration change proves a pending mismatch is
/// an actual fallback, even when individual distributions were restarted.
#[cfg(any(windows, test))]
fn restarted_since(stat: &str, changed: u64) -> bool {
    stat.lines()
        .find_map(|line| line.strip_prefix("btime "))
        .and_then(|time| time.trim().parse::<u64>().ok())
        .is_some_and(|boot| boot > changed)
}

fn resolve(choice: &str, recommended: &str) -> Result<&'static str> {
    canonical(if choice == "auto" {
        recommended
    } else {
        choice
    })
    .ok_or(Failure::new(
        "network",
        "network.mode-invalid",
        "请选择可切换的 WSL 2 网络模式。",
    ))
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
        candidate_id: None,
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

// A passive check must not create application state on a fresh installation.
// Once a lock file exists, skip a conflicting probe rather than racing a stop.
#[cfg(any(windows, test))]
fn read_probe_lock(file: &std::path::Path) -> Result<Option<std::fs::File>> {
    match wslctl_storage::Store::read_lock(file) {
        Ok(guard) => Ok(Some(guard)),
        Err(wslctl_storage::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(crate::recovery::storage(e)),
    }
}

#[cfg(windows)]
pub(crate) fn probe_lock() -> Result<Option<std::fs::File>> {
    let file = crate::native::local()?.join("state-v3").join("task.lock");
    crate::host::path_check(&file)?;
    read_probe_lock(&file)
}

#[cfg(any(windows, test))]
fn probe_target<'a>(
    targets: &'a [crate::management::Instance],
    requested: Option<(&str, Option<&str>)>,
) -> Result<Option<&'a crate::management::Instance>> {
    let eligible = |i: &crate::management::Instance| {
        i.version == 2
            && i.backup()
            && i.kind != crate::management::Kind::Linked
            && crate::deployment::debian::registration_id(&i.id)
    };
    if let Some((name, expected_id)) = requested {
        let mut matches = targets.iter().filter(|i| i.name == name);
        let target = matches.next().ok_or(BLOCKED)?;
        if matches.next().is_some()
            || !eligible(target)
            || expected_id.is_some_and(|id| !target.id.eq_ignore_ascii_case(id))
        {
            return Err(BLOCKED);
        }
        return Ok(Some(target));
    }
    Ok(targets
        .iter()
        .find(|i| eligible(i) && i.running)
        .or_else(|| targets.iter().find(|i| eligible(i))))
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
        // Legacy verification stamps only describe NAT.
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
    fn configured() -> Result<String> {
        let file = native::profile()?.join(".wslconfig");
        Ok(parse(&read(&file)?.unwrap_or_default(), None)?.0)
    }
    fn write_lock() -> Result<wslctl_storage::Store> {
        let state = native::local()?.join("state-v3");
        host::path_check(&state.join("task.lock"))?;
        wslctl_storage::Store::lock(&state).map_err(crate::recovery::storage)
    }
    // Callers already hold a shared or exclusive task guard. Do not reacquire
    // it while reading back the state after a configuration change.
    fn inspect(allow_start: Option<(&str, Option<&str>)>, nat_only: bool) -> Result<Status> {
        let config = configured().unwrap_or_else(|_| "unknown".into());
        if nat_only && !matches!(config.as_str(), "nat" | "default") {
            return Err(NOT_NAT);
        }
        let recommended = RECOMMENDED;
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
            result.state = "platform";
            return Ok(result);
        }
        let stamp = mark(&config);
        let targets = match host::manager::network_targets() {
            Ok(items) => items,
            Err(e) if allow_start.is_some() || e.code == 130 => return Err(e),
            // A failed inventory must not hide a readable .wslconfig or
            // misreport a completed preference change as a failed write.
            Err(_) => {
                return Ok(status(
                    config,
                    Some("unknown".into()),
                    None,
                    stamp,
                    recommended,
                ));
            }
        };
        let candidate = probe_target(&targets, allow_start)?;
        let target = candidate.filter(|i| i.running || allow_start.is_some());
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
        result.candidate_id = candidate.map(|i| i.id.clone());
        if result.state == "restart"
            && let Some(item) = target
            && let Ok(changed) = native::profile()?
                .join(".wslconfig")
                .symlink_metadata()
                .and_then(|m| m.modified())
            && let Ok(since_epoch) = changed.duration_since(std::time::UNIX_EPOCH)
            && host::guest_kernel_stat(&item.id)
                .is_ok_and(|stat| restarted_since(&stat, since_epoch.as_secs()))
        {
            result.state = "fallback";
        }
        if target.is_none()
            && matches!(result.state, "unknown" | "unsupported")
            && candidate.is_some()
        {
            result.state = "stopped";
        }
        Ok(result)
    }
    pub fn detect() -> Result<Status> {
        let _guard = probe_lock()?;
        inspect(None, false)
    }
    fn confirmed(result: Status) -> Result<Status> {
        if matches!(result.state, "verified" | "fallback") {
            record(&result.configured, Mark::Verified)?;
        }
        Ok(result)
    }
    pub fn verify(name: &str) -> Result<Status> {
        let _guard = write_lock()?;
        confirmed(inspect(Some((name, None)), false)?)
    }
    /// The UI authorized the displayed registration, not a replacement with the same name.
    pub fn verify_candidate(name: &str, id: &str) -> Result<Status> {
        let _guard = write_lock()?;
        confirmed(inspect(Some((name, Some(id))), false)?)
    }
    /// Preserve the legacy refusal to start a non-NAT configuration.
    pub fn verify_nat(name: &str) -> Result<Status> {
        let _guard = write_lock()?;
        confirmed(inspect(Some((name, None)), true)?)
    }
    /// User-initiated recheck. A passive status query never modifies preferences.
    pub fn recheck() -> Result<Status> {
        let _guard = write_lock()?;
        confirmed(inspect(None, false)?)
    }
    pub fn switch_mode(choice: &str) -> Result<Status> {
        let target = resolve(choice, RECOMMENDED)?;
        let root = native::profile()?;
        let file = root.join(".wslconfig");
        let _guard = write_lock()?;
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
        let result = inspect(None, false)?;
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
#[cfg(not(windows))]
pub fn verify_candidate(_: &str, _: &str) -> Result<Status> {
    Err(BLOCKED)
}
#[cfg(not(windows))]
pub fn verify_nat(_: &str) -> Result<Status> {
    Err(BLOCKED)
}
pub fn switch() -> Result<Status> {
    switch_mode("nat")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passive_probes_never_create_state_or_run_during_an_exclusive_task() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("task.lock");
        assert!(read_probe_lock(&file).unwrap().is_none());
        assert!(!file.exists());
        let writer = wslctl_storage::Store::lock(root.path()).unwrap();
        assert!(matches!(read_probe_lock(&file), Err(e) if e.reason == "state.locked"));
        drop(writer);
        let reader = read_probe_lock(&file).unwrap().unwrap();
        assert!(read_probe_lock(&file).unwrap().is_some());
        assert!(matches!(
            wslctl_storage::Store::lock(root.path()),
            Err(wslctl_storage::Error::Busy)
        ));
        drop(reader);
    }
    #[test]
    fn explicit_start_rejects_replacement_registration_even_with_the_same_name() {
        use crate::management::{Instance, Kind};
        let id = "{01234567-89ab-cdef-0123-456789abcdef}";
        let mut targets = [Instance {
            id: id.into(),
            name: "Work".into(),
            running: false,
            kind: Kind::External,
            location: r"D:\Work".into(),
            version: 2,
            default: true,
        }];
        let request = Some(("Work", Some(id)));
        assert_eq!(probe_target(&targets, request).unwrap().unwrap().id, id);
        targets[0].id = "{01234567-89ab-cdef-0123-456789abcdea}".into();
        assert!(probe_target(&targets, request).is_err());
        assert!(
            probe_target(&targets, Some(("Work", None)))
                .unwrap()
                .is_some()
        );
        targets[0].kind = Kind::Linked;
        assert!(probe_target(&targets, Some(("Work", None))).is_err());
        assert!(probe_target(&targets, None).unwrap().is_none());
    }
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
    fn every_explicit_mode_is_available_and_auto_prefers_mirrored() {
        assert_eq!(resolve("auto", RECOMMENDED).unwrap(), "mirrored");
        for choice in ["mirrored", "nat", "bridged", "virtioproxy", "none"] {
            assert_eq!(resolve(choice, "nat").unwrap(), choice);
        }
        assert_eq!(resolve("consomme", RECOMMENDED).unwrap(), "virtioproxy");
        for choice in ["default", "unknown", "nat\nfoo=bar", ""] {
            assert!(resolve(choice, RECOMMENDED).is_err());
        }
    }

    #[test]
    fn probe_parses_complete_mode_lines_only() {
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(
            "wsl: NAT 未生效\r\n"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        bytes.extend(b"Mirrored\n");
        assert_eq!(
            runtime_mode(0, &decode_mode(&bytes)).as_deref(),
            Some("mirrored")
        );
        assert_eq!(
            runtime_mode(0, &decode_mode(b"\xff\xfeN\0A\0T\0")).as_deref(),
            Some("nat")
        );
        assert_eq!(
            runtime_mode(
                0,
                "WSL: mirrored failed, switching to NAT.\r\n \u{feff}NaT \r\n"
            )
            .as_deref(),
            Some("nat")
        );
        assert_eq!(
            runtime_mode(0, "consomme\nVirtioProxy").as_deref(),
            Some("virtioproxy")
        );
        for bad in [
            "",
            "WSL: mirrored failed, switching to NAT.",
            "mirrored\nnat",
            "unsupported",
        ] {
            assert_eq!(runtime_mode(0, bad), None);
        }
        assert_eq!(runtime_mode(1, "nat"), None);
    }

    #[test]
    fn only_a_later_kernel_boot_establishes_fallback_after_a_change() {
        for stat in ["", "btime nonsense", "btime 99", "btime 100"] {
            assert!(!restarted_since(stat, 100));
        }
        assert!(restarted_since("cpu 838 93\nbtime 101\nprocesses 78", 100));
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
    fn verifier_distinguishes_runtime_readings_and_fallbacks() {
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
            assert!(result.has_runtime_mode());
            assert_eq!(result.is_nat(), mode == "nat");
            let mut stale = active(mode, "unknown", None);
            assert!(!stale.has_runtime_mode());
            stale = active("unknown", mode, None);
            assert!(stale.has_runtime_mode());
            assert_eq!(stale.state, "unsupported");
        }
        for (config, actual) in [
            ("mirrored", "nat"),
            ("default", "virtioproxy"),
            ("nat", "consomme"),
        ] {
            let fallback = active(config, actual, None);
            assert_eq!(fallback.state, "fallback");
            assert_eq!(fallback.actual.as_deref(), Some(actual));
            assert!(fallback.has_runtime_mode());
            assert!(!fallback.is_nat());
        }
        assert!(active("default", "nat", None).is_nat());
        assert_eq!(active("virtioproxy", "consomme", None).state, "verified");
        let waiting = active("mirrored", "nat", Some(Mark::Pending));
        assert_eq!(waiting.state, "restart");
        assert!(waiting.has_runtime_mode());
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
        assert!(!stopped(None).has_runtime_mode());
        assert!(!stopped(Some(Mark::Pending)).has_runtime_mode());
        assert!(!stopped(Some(Mark::Verified)).has_runtime_mode());
        let new = status("default".into(), None, None, None, "mirrored");
        assert_eq!(new.state, "bootstrap");
        assert!(!new.has_runtime_mode());
        assert_eq!(new.target_mode("auto").unwrap(), "mirrored");
        let mut private = stopped(None);
        private.candidate_id = Some("registration".into());
        let json = serde_json::to_value(private).unwrap();
        assert!(json.get("candidate").is_none());
        assert!(json.get("candidateId").is_none());
    }
}
