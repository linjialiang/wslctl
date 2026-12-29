//! Account-local installer preferences. Never persist in an instance or forward credentials.
use crate::{Failure, Result};
use serde::{Deserialize, Serialize};
use wslctl_engine::{Sources, valid_proxy};

pub const INVALID: Failure = Failure::new(
    "network",
    "network.preferences",
    "请检查代理设置，仅支持无账号密码的 http://主机:端口 和内置下载源",
);
#[derive(Clone, Default, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Direct,
    Manual,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Settings {
    pub mode: Mode,
    #[serde(default)]
    pub windows: String,
    #[serde(default)]
    pub guest: String,
    #[serde(default)]
    pub sources: Sources,
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        if !self.sources.valid()
            || (self.mode == Mode::Manual && !valid_proxy(&self.windows))
            || (!self.windows.is_empty() && !valid_proxy(&self.windows))
            || (!self.guest.is_empty() && !valid_proxy(&self.guest))
        {
            Err(INVALID)
        } else {
            Ok(())
        }
    }
    pub fn endpoint(&self, guest: bool) -> Result<Option<String>> {
        self.validate()?;
        if self.mode == Mode::Direct {
            return Ok(None);
        }
        if guest && !self.guest.is_empty() {
            return Ok(Some(self.guest.clone()));
        }
        match self.mode {
            Mode::Manual => Ok(Some(self.windows.clone())),
            Mode::System => system(),
            Mode::Direct => Ok(None),
        }
    }
    pub fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Manual => "manual",
            Mode::System => "system",
            Mode::Direct => "direct",
        }
    }
}
#[cfg(windows)]
const KEY: &str = r"Software\wslctl";
#[cfg(windows)]
fn key() -> winreg::RegKey {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
}
// Reading the UI preference never creates a registry key or touches NetworkV1.
#[cfg(windows)]
pub fn chinese() -> bool {
    key()
        .open_subkey(KEY)
        .and_then(|k| k.get_value::<String, _>("Language"))
        .is_ok_and(|v| v == "zh-CN")
}
#[cfg(windows)]
pub fn save_language(language: crate::i18n::Language) -> std::io::Result<()> {
    let (settings, _) = key().create_subkey(KEY)?;
    settings.set_value("Language", &language.tag())
}
#[cfg(windows)]
pub fn load() -> Result<Settings> {
    let raw: std::io::Result<String> = key()
        .open_subkey(KEY)
        .and_then(|k| k.get_value("NetworkV1"));
    match raw {
        Ok(s) if s.len() <= 4096 => {
            let prefs: Settings = serde_json::from_str(&s).map_err(|_| INVALID)?;
            prefs.validate()?;
            Ok(prefs)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        _ => Err(INVALID),
    }
}
#[cfg(windows)]
pub fn save(prefs: &Settings) -> Result<()> {
    prefs.validate()?;
    let raw = serde_json::to_string(prefs).map_err(|_| INVALID)?;
    key()
        .create_subkey(KEY)
        .and_then(|(k, _)| k.set_value("NetworkV1", &raw))
        .map_err(|_| INVALID)
}
#[cfg(any(test, windows))]
fn static_proxy(raw: &str) -> Result<Option<String>> {
    let part = if raw.contains('=') {
        let Some(p) = raw.split(';').find_map(|s| s.trim().strip_prefix("https=")) else {
            return Ok(None);
        };
        p
    } else {
        raw
    };
    let v = part.trim().trim_end_matches('/');
    let url = if v.contains("://") {
        v.to_owned()
    } else {
        format!("http://{v}")
    };
    valid_proxy(&url).then_some(Some(url)).ok_or(INVALID)
}
#[cfg(windows)]
fn system() -> Result<Option<String>> {
    for key in ["HTTPS_PROXY", "ALL_PROXY", "HTTP_PROXY"] {
        if let Ok(v) = std::env::var(key)
            && !v.trim().is_empty()
        {
            return static_proxy(&v);
        }
    }
    if let Ok(k) = key().open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        && k.get_value::<u32, _>("ProxyEnable").unwrap_or(0) != 0
    {
        let raw: String = k.get_value("ProxyServer").map_err(|_| INVALID)?;
        return static_proxy(&raw);
    }
    Ok(None)
}
#[cfg(not(windows))]
fn system() -> Result<Option<String>> {
    Ok(None)
}
#[cfg(not(windows))]
pub fn load() -> Result<Settings> {
    Ok(Settings::default())
}
#[cfg(not(windows))]
pub fn save(_: &Settings) -> Result<()> {
    Err(Failure::new(
        "host",
        "windows.unsupported",
        "设置仅适用于 Windows x64",
    ))
}
pub fn guest_proxy() -> Result<Option<String>> {
    load()?.endpoint(true)
}
pub fn resolve(overrides: &Sources) -> Result<Sources> {
    let mut sources = load()?.sources;
    if !overrides.valid() {
        return Err(INVALID);
    }
    sources.override_with(overrides);
    Ok(sources)
}
#[test]
fn validate_routes_without_falling_through() {
    let mut s = Settings {
        mode: Mode::Manual,
        windows: "http://host:1234".into(),
        guest: "http://172.30.0.1:1234".into(),
        ..Default::default()
    };
    assert_eq!(
        s.endpoint(true).unwrap().as_deref(),
        Some("http://172.30.0.1:1234")
    );
    assert_eq!(
        s.endpoint(false).unwrap().as_deref(),
        Some("http://host:1234")
    );
    s.mode = Mode::Direct;
    assert!(s.endpoint(true).unwrap().is_none());
    s.guest = "http://password@localhost:80".into();
    assert!(s.validate().is_err());
    assert_eq!(
        static_proxy("http=x:1;https=host:3128").unwrap().as_deref(),
        Some("http://host:3128")
    );
    assert!(static_proxy("http://x:p@host:123").is_err());
}
