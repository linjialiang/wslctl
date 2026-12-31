//! Keep requested and effective WSL 2 networking separate. Reading a preference
//! must never start a distribution or write a Windows setting.
use crate::{Failure, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub configured: String,
    pub actual: Option<String>,
    pub state: &'static str,
    #[serde(skip)]
    pub candidate: Option<String>,
}
impl Status {
    pub fn restricted(&self) -> bool {
        !matches!(self.state, "verified" | "bootstrap" | "idle")
    }
}
pub const BLOCKED: Failure = Failure::new(
    "network",
    "network.nat-required",
    "仅支持 NAT。请检查 WSL 网络模式，切换后手动重启 WSL 并重新检测。",
);
#[cfg(any(windows, test))]
const CONFIG: Failure = Failure::new(
    "network",
    "network.config",
    "无法安全更新 .wslconfig，请检查文件、权限、重复配置和系统策略。",
);

#[cfg(any(windows, test))]
fn status(
    configured: String,
    actual: Option<String>,
    candidate: Option<String>,
    pending: bool,
) -> Status {
    let state = if !matches!(configured.as_str(), "nat" | "default") {
        "unsupported"
    } else {
        match actual.as_deref() {
            Some("nat") => "verified",
            Some("unknown") => "unknown",
            Some(_) if pending => "restart",
            Some(_) => "unsupported",
            None if pending => "restart",
            None if candidate.is_some() => "stopped",
            None => "bootstrap",
        }
    };
    Status {
        configured,
        actual,
        state,
        candidate,
    }
}

#[cfg(any(windows, test))]
fn parse(raw: &[u8]) -> Result<(String, Vec<u8>)> {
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
            if legacy {
                // Keep the original comment while moving the obsolete key to [wsl2].
                migrated = true;
                out.push_str(&line[body.trim_end().len()..]);
                continue;
            }
            let end = body.trim_end().len();
            out.push_str(&line[..end - val.len()]);
            out.push_str("nat");
            out.push_str(&line[end..]);
            continue;
        }
        out.push_str(line);
    }
    if mode.is_none() || migrated {
        if let Some(at) = insert {
            let separator = if out[..at].ends_with('\n') { "" } else { eol };
            out.insert_str(at, &format!("{separator}networkingMode=nat{eol}"));
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(eol)
            }
            out.push_str(&format!("[wsl2]{eol}networkingMode=nat{eol}"));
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
    let set = mode.is_some();
    let configured = mode
        .filter(|s| {
            matches!(
                s.as_str(),
                "nat" | "mirrored" | "bridged" | "none" | "virtioproxy" | "consomme"
            )
        })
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
    const PENDING: &str = "NatRestartBoot";
    const VERIFIED: &str = "NatVerifiedBoot";

    fn marked(name: &str) -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(KEY)
            .ok()
            .and_then(|k| k.get_value::<u64, _>(name).ok())
            .is_some_and(|b| crate::ticket::same_boot(b, native::boot()))
    }
    fn record_verification() -> Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(KEY)
            .map_err(|_| CONFIG)?;
        key.set_value(VERIFIED, &native::boot())
            .map_err(|_| CONFIG)?;
        match key.delete_value(PENDING) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(CONFIG),
        }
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
        Ok(parse(&read(&file)?.unwrap_or_default())?.0)
    }
    fn inspect(allow_start: Option<&str>) -> Result<Status> {
        let config = configured()?;
        let compatible = matches!(config.as_str(), "nat" | "default");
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
            let mut result = status(config, None, None, false);
            if compatible {
                result.state = "platform";
            }
            return Ok(result);
        }
        let pending = marked(PENDING);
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
            pending && candidate.is_some(),
        );
        // A short-lived wslinfo process may exit before the next command. Reuse
        // explicit consent for *stopped* instances only, never for a running VM.
        if result.state == "stopped" && marked(VERIFIED) {
            result.state = "idle";
        }
        if target.is_none() && result.state == "unknown" && candidate.is_some() {
            result.state = "stopped";
        }
        Ok(result)
    }
    pub fn detect() -> Result<Status> {
        inspect(None)
    }
    fn confirmed(result: Status) -> Result<Status> {
        if result.state == "verified" {
            record_verification()?;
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
        if matches!(configured()?.as_str(), "nat" | "default") && host::network_mode(id)? == "nat" {
            Ok(())
        } else {
            Err(BLOCKED)
        }
    }
    pub fn switch() -> Result<Status> {
        let root = native::profile()?;
        let file = root.join(".wslconfig");
        let state = native::local()?.join("state-v3");
        host::path_check(&state.join("task.lock"))?;
        let _lock = wslctl_storage::Store::lock(&state).map_err(|_| CONFIG)?;
        let previous = read(&file)?;
        let (mode, bytes) = parse(previous.as_deref().unwrap_or_default())?;
        if mode != "nat" || previous.as_ref() != Some(&bytes) {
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
            let k = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(KEY)
                .map_err(|_| CONFIG)?
                .0;
            if previous.is_some() {
                temp.persist(file).map_err(|_| CONFIG)?;
            } else {
                temp.persist_noclobber(file).map_err(|_| CONFIG)?;
            }
            k.set_value(PENDING, &native::boot()).map_err(|_| CONFIG)?;
            let _ = k.delete_value(VERIFIED);
        }
        recheck()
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
pub fn switch() -> Result<Status> {
    Err(BLOCKED)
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
    #[test]
    fn preserves_config() {
        let text = "\u{feff}# abc\r\n[WSL2]\r\n  networkingMode = Mirrored  # local\r\n[other]\r\nkey=2\r\n";
        let (mode, bytes) = parse(text.as_bytes()).unwrap();
        assert_eq!(mode, "mirrored");
        assert_eq!(bytes, text.replace("Mirrored", "nat").as_bytes());
        assert_eq!(parse(&bytes).unwrap(), ("nat".into(), bytes));
        for input in [
            "",
            "[wsl2]",
            "[wsl2]\n[other]\nnetworkingMode=none",
            "\u{feff}[boot]\n",
        ] {
            let (mode, bytes) = parse(input.as_bytes()).unwrap();
            assert_eq!(mode, "default");
            assert_eq!(parse(&bytes).unwrap().0, "nat");
        }
        for input in [
            "[wsl2]\nnetworkingMode=nat\nNetworkingMode=mirrored",
            "[wsl2]\n[wsl2]",
            "[wsl2",
            "x\0y",
        ] {
            assert!(parse(input.as_bytes()).is_err())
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
        let (mode, changed) = parse(&encode(original)).unwrap();
        assert_eq!(mode, "mirrored");
        assert_eq!(
            changed,
            encode("[experimental]\r\n # legacy\r\n[wsl2]\r\nnetworkingMode=nat\r\nmemory=4GB")
        );
        assert_eq!(parse(&changed).unwrap(), ("nat".into(), changed));
        assert!(parse(&[255, 254, 0]).is_err());
        assert!(parse(&vec![b'x'; 1048577]).is_err());
        assert!(status("default".into(), None, Some("D".into()), false).restricted());
    }
    #[test]
    fn effective_overrides_default() {
        assert!(status("default".into(), Some("virtioproxy".into()), None, false).restricted());
        assert!(status("mirrored".into(), Some("nat".into()), None, false).restricted());
        assert!(status("nat".into(), None, None, true).restricted());
        assert!(!status("nat".into(), Some("nat".into()), None, true).restricted());
        assert_eq!(
            status("default".into(), None, Some("A".into()), false).state,
            "stopped"
        );
    }
}
