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
    #[serde(default)]
    pub apt_official: bool,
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
    /// Resolve the current Windows setting for this request, never a cached UI value.
    pub fn proxy_for(&self, url: &str) -> Result<Option<String>> {
        self.validate()?;
        match self.mode {
            Mode::Manual => Ok(Some(self.windows.clone())),
            Mode::Direct => Ok(None),
            Mode::System => Ok(match system(Some(url))? {
                Routing::Static(addr) | Routing::Environment(addr) => Some(addr),
                Routing::Script(addr) => addr,
                Routing::Direct => None,
                Routing::Dynamic => return Err(INVALID),
            }),
        }
    }

    /// Native WSL and the Store have no per-request proxy control.
    #[cfg(windows)]
    pub(crate) fn controlled(&self) -> Result<bool> {
        self.validate()?;
        Ok(self.mode != Mode::System || !matches!(system(Some(MANIFEST))?, Routing::Direct))
    }

    pub fn endpoint(&self, guest: bool) -> Result<Option<String>> {
        self.validate()?;
        if guest && self.mode != Mode::Direct && !self.guest.is_empty() {
            return Ok(Some(self.guest.clone()));
        }
        if guest && self.mode == Mode::System {
            // A single Linux environment cannot represent per-target PAC decisions.
            return match system(Some(MANIFEST))? {
                Routing::Script(_) | Routing::Dynamic => Err(NEED_GUEST),
                Routing::Static(addr) | Routing::Environment(addr) => Ok(Some(addr)),
                Routing::Direct => Ok(None),
            };
        }
        self.proxy_for(MANIFEST)
    }

    #[cfg(windows)]
    pub(crate) fn for_guest(&self, guid: &str) -> Result<Option<String>> {
        let endpoint = self.endpoint(true)?;
        if self.guest.is_empty()
            && let Some(port) = endpoint.as_deref().and_then(loopback_port)
        {
            let ip = crate::host::guest_gateway(guid)?;
            return Ok(Some(format!("http://{ip}:{port}")));
        }
        Ok(endpoint)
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
pub(crate) const MANIFEST: &str =
    "https://raw.githubusercontent.com/microsoft/WSL/master/distributions/DistributionInfo.json";
pub(crate) const NEED_GUEST: Failure = Failure::new(
    "network",
    "network.guest-proxy",
    "无法直接沿用系统代理，请在设置中填写 WSL 可访问的代理地址",
);

#[cfg(any(test, windows))]
pub(crate) fn static_proxy(raw: &str) -> Result<Option<String>> {
    let part = if raw.contains('=') {
        let value = |name: &str| {
            raw.split(';').find_map(|part| {
                let (k, v) = part.trim().split_once('=')?;
                k.trim().eq_ignore_ascii_case(name).then_some(v)
            })
        };
        value("https").or_else(|| value("http")).ok_or(INVALID)?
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

#[cfg(any(windows, test))]
fn loopback_port(endpoint: &str) -> Option<&str> {
    let (host, port) = endpoint.strip_prefix("http://")?.rsplit_once(':')?;
    (host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified()))
    .then_some(port)
}

#[cfg(any(windows, test))]
pub(crate) fn gateway(routes: &str) -> Result<std::net::Ipv4Addr> {
    let mut routes = routes.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        fields.next()?;
        if fields.next()? != "00000000" {
            return None;
        }
        let gateway = u32::from_str_radix(fields.next()?, 16).ok()?;
        let flags = u32::from_str_radix(fields.next()?, 16).ok()?;
        let ip = std::net::Ipv4Addr::from(gateway.to_le_bytes());
        (flags & 3 == 3 && ip.is_private()).then_some(ip)
    });
    let first = routes.next().ok_or(NEED_GUEST)?;
    if routes.any(|ip| ip != first) {
        return Err(NEED_GUEST);
    }
    Ok(first)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub enum Routing {
    Static(String),
    Environment(String),
    Script(Option<String>),
    Dynamic,
    Direct,
}
pub fn system_preview(resolve: bool) -> Result<Routing> {
    system(resolve.then_some(MANIFEST))
}
fn system(url: Option<&str>) -> Result<Routing> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        if let Some(route) = crate::native::proxy::route(url)? {
            return Ok(route);
        }
        for key in ["HTTPS_PROXY", "ALL_PROXY", "HTTP_PROXY"] {
            if let Ok(v) = std::env::var(key)
                && !v.trim().is_empty()
            {
                return static_proxy(&v)?.map(Routing::Environment).ok_or(INVALID);
            }
        }
    }
    let _ = url;
    Ok(Routing::Direct)
}
pub fn apt_default() -> wslctl_engine::AptSource {
    if load().is_ok_and(|s| s.apt_official) {
        wslctl_engine::AptSource::Official
    } else {
        wslctl_engine::AptSource::Ustc
    }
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
#[cfg(windows)]
pub fn guest_endpoint(guid: &str) -> Result<Option<String>> {
    load()?.for_guest(guid)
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

#[test]
fn gateway_only_accepts_a_unique_private_default_route() {
    let entry = "eth0 00000000 01001EAC 0003 0 0";
    assert_eq!(gateway(entry).unwrap().to_string(), "172.30.0.1");
    for bad in [
        "",
        "eth0 00000000 0100007F 0003",
        "eth0 00000000 01001EAC 0001",
        &format!("{entry}\neth0 00000000 01021EAC 0003"),
    ] {
        assert!(gateway(bad).is_err());
    }
    assert_eq!(loopback_port("http://127.0.0.1:1080"), Some("1080"));
    assert_eq!(loopback_port("http://[::1]:1081"), Some("1081"));
    assert_eq!(loopback_port("http://172.30.0.1:7890"), None);
    assert_eq!(
        static_proxy("HTTP=127.0.0.1:1080").unwrap().as_deref(),
        Some("http://127.0.0.1:1080")
    );
    let settings: Settings = serde_json::from_str(r#"{"mode":"system"}"#).unwrap();
    assert!(!settings.apt_official);
}
