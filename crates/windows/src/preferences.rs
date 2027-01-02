//! Account-local installer preferences. Never persist in an instance or forward credentials.
use crate::{Failure, Result};
use serde::{Deserialize, Serialize};
use wslctl_engine::{Sources, valid_proxy};

#[cfg(windows)]
pub(crate) const APT_PROXY: Failure = Failure::new(
    "network",
    "network.apt-proxy",
    "APT 不支持 SOCKS V4 代理。请为 WSL 选择 HTTP、HTTPS 或 SOCKS V5 代理。",
);
pub const INVALID: Failure = Failure::new(
    "network",
    "network.preferences",
    "请完整填写代理协议、主机或 IP 和端口（1–65535）。支持 HTTP、HTTPS、SOCKS V4 和 SOCKS V5，不支持账号密码。",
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apt_source: Option<wslctl_engine::AptSource>,
}
impl Settings {
    /// Only migrate account defaults. Tasks and installed instances retain
    /// their exact sources until the user selects a different registry.
    pub fn normalize_docker_default(&mut self) {
        if self
            .sources
            .docker
            .as_deref()
            .is_some_and(|id| wslctl_engine::LEGACY_DOCKER_SOURCES.contains(&id))
        {
            self.sources.docker = Some("domestic".into());
        }
    }
    pub fn apt(&self) -> wslctl_engine::AptSource {
        self.apt_source.unwrap_or(if self.apt_official {
            wslctl_engine::AptSource::Official
        } else {
            wslctl_engine::AptSource::Ustc
        })
    }
    pub fn edition_default() -> Self {
        Settings::default().select_edition(None, crate::offline::available())
    }
    fn select_edition(mut self, offline_sources: Option<Sources>, offline: bool) -> Self {
        if offline {
            let docker = self.sources.docker.take();
            self.sources = offline_sources.unwrap_or_else(|| Sources {
                fnm: Some("builtin".into()),
                ohmyzsh: Some("builtin".into()),
                node: Some("builtin".into()),
                pnpm: Some("builtin".into()),
                docker: None,
            });
            self.sources.docker = docker;
        }
        self
    }
    pub fn validate(&self) -> Result<()> {
        if self.apt() == wslctl_engine::AptSource::Keep
            || !self.sources.valid()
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
        self.guest_route(
            || crate::host::network_mode(guid),
            || crate::host::guest_gateway(guid),
        )
    }

    #[cfg(any(windows, test))]
    fn guest_route(
        &self,
        mode: impl FnOnce() -> Result<String>,
        gateway: impl FnOnce() -> Result<std::net::Ipv4Addr>,
    ) -> Result<Option<String>> {
        let endpoint = self.endpoint(true)?;
        // An explicit WSL endpoint is already in the guest's address space.
        // Only NAT has a host gateway that we can safely substitute for localhost.
        if self.guest.is_empty()
            && let Some((protocol, port)) = endpoint.as_deref().and_then(loopback)
            && mode().is_ok_and(|current| current == "nat")
        {
            return Ok(Some(format!("{protocol}://{}:{port}", gateway()?)));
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
impl wslctl_download::https::Route for Settings {
    fn proxy(&self, url: &str) -> std::result::Result<Option<String>, wslctl_download::Transfer> {
        self.proxy_for(url)
            .map_err(|_| wslctl_download::Transfer::new(wslctl_download::Cause::Proxy))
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
// Preserve the existing V1 payload while keeping offline preferences separate.
// Both editions share the same atomic registry value, including proxy and Docker.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[cfg(any(windows, test))]
struct Profiles {
    online: Settings,
    #[serde(default)]
    offline: Option<Sources>,
}
#[cfg(any(windows, test))]
impl Profiles {
    fn parse(raw: &str) -> Result<Self> {
        let mut p: Self = serde_json::from_str(raw)
            .or_else(|_| {
                serde_json::from_str::<Settings>(raw).map(|online| Self {
                    online,
                    offline: None,
                })
            })
            .map_err(|_| INVALID)?;
        p.online.validate()?;
        if p.offline.as_ref().is_some_and(|s| !s.valid()) {
            return Err(INVALID);
        }
        p.online.normalize_docker_default();
        // Legacy V1 exposed fnm builtin to all users. Keep that preference for
        // the full program only. Existing recorded tasks retain their own pins.
        for choice in [
            &mut p.online.sources.fnm,
            &mut p.online.sources.ohmyzsh,
            &mut p.online.sources.node,
            &mut p.online.sources.pnpm,
        ] {
            if choice.as_deref() == Some("builtin") {
                *choice = None;
            }
        }
        Ok(p)
    }
    fn update(&mut self, s: &Settings, offline: bool) {
        let mut next = s.clone();
        if offline {
            self.offline = Some(Sources {
                docker: None,
                ..s.sources.clone()
            });
            next.sources = Sources {
                docker: s.sources.docker.clone(),
                ..self.online.sources.clone()
            };
        }
        next.normalize_docker_default();
        self.online = next;
    }
}
#[test]
fn shared_network_keeps_source_choices_independent_across_editions() {
    let mut p = Profiles::parse(
        r#"{"mode":"system","aptOfficial":true,"sources":{"fnm":"builtin","node":"tuna"}}"#,
    )
    .unwrap();
    assert_eq!(p.online.apt(), wslctl_engine::AptSource::Official);
    assert_eq!(p.online.sources.fnm, None);
    assert_eq!(p.online.sources.node.as_deref(), Some("tuna"));
    let mut full = p.online.clone().select_edition(None, true);
    for source in [
        &full.sources.fnm,
        &full.sources.ohmyzsh,
        &full.sources.node,
        &full.sources.pnpm,
    ] {
        assert_eq!(source.as_deref(), Some("builtin"));
    }
    full.sources.docker = Some("domestic".into());
    full.sources.node = Some("official".into());
    full.mode = Mode::Direct;
    p.update(&full, true);
    let mut p = Profiles::parse(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.online.sources.node.as_deref(), Some("tuna"));
    assert_eq!(p.online.sources.docker, full.sources.docker);
    assert!(p.online.mode == Mode::Direct);
    let mut slim = p.online.clone();
    slim.sources.pnpm = Some("tencent".into());
    slim.sources.docker = None;
    p.update(&slim, false);
    let restored = p.online.select_edition(p.offline, true);
    assert_eq!(restored.sources.docker, None);
    assert_eq!(restored.sources.node, full.sources.node);
    assert_eq!(restored.sources.pnpm, full.sources.pnpm);
}

#[test]
fn legacy_docker_defaults_migrate_across_editions_and_profile_formats() {
    for id in wslctl_engine::LEGACY_DOCKER_SOURCES {
        let mut settings = Settings::default();
        settings.sources.docker = Some(id.to_owned());
        let raw = serde_json::to_string(&settings).unwrap();
        for data in [raw.clone(), format!(r#"{{"online":{raw}}}"#)] {
            let p = Profiles::parse(&data).unwrap();
            assert_eq!(p.online.sources.docker.as_deref(), Some("domestic"));
            let full = p.online.select_edition(p.offline, true);
            assert_eq!(full.sources.docker.as_deref(), Some("domestic"));
        }
        for offline in [true, false] {
            let mut p = Profiles::default();
            p.update(&settings, offline);
            assert_eq!(p.online.sources.docker.as_deref(), Some("domestic"));
            assert_eq!(settings.sources.docker.as_deref(), Some(id));
        }
    }
    let mut s = Settings::default();
    s.normalize_docker_default();
    assert_eq!(s.sources.docker, None);
    s.sources.docker = Some("official".into());
    s.normalize_docker_default();
    assert_eq!(s.sources.docker.as_deref(), Some("official"));
    s.sources.docker = Some("unrecognized".into());
    assert!(Profiles::parse(&serde_json::to_string(&s).unwrap()).is_err());
}

#[cfg(windows)]
fn profiles() -> Result<Profiles> {
    let raw: std::io::Result<String> = key()
        .open_subkey(KEY)
        .and_then(|k| k.get_value("NetworkV1"));
    match raw {
        Ok(s) if s.len() <= 4096 => Profiles::parse(&s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Profiles::default()),
        _ => Err(INVALID),
    }
}
#[cfg(windows)]
pub fn load() -> Result<Settings> {
    let p = profiles()?;
    Ok(p.online
        .select_edition(p.offline, crate::offline::available()))
}
#[cfg(windows)]
pub fn save(prefs: &Settings) -> Result<()> {
    prefs.validate()?;
    let mut p = profiles()?;
    p.update(prefs, crate::offline::available());
    let raw = serde_json::to_string(&p).map_err(|_| INVALID)?;
    if raw.len() > 4096 {
        return Err(INVALID);
    }
    let (settings, _) = key().create_subkey(KEY).map_err(|_| INVALID)?;
    settings.set_value("NetworkV1", &raw).map_err(|_| INVALID)?;
    if settings
        .get_value::<String, _>("NetworkV1")
        .map_err(|_| INVALID)?
        != raw
    {
        return Err(INVALID);
    }
    Ok(())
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

/// Windows exceptions support semicolon-separated host globs and <local>.
/// NO_PROXY additionally matches an entire domain suffix at a label boundary.
#[cfg(any(windows, test))]
pub(crate) fn bypasses(url: &str, list: &str, environment: bool) -> bool {
    let Some((scheme, target)) = url.split_once("://") else {
        return false;
    };
    let authority = target.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !authority.ends_with(']') => (host, port),
        _ => (authority, if scheme == "https" { "443" } else { "80" }),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    list.split([';', ',', ' ', '\t'])
        .filter(|v| !v.is_empty())
        .any(|item| {
            let pattern = item.to_ascii_lowercase();
            let mut rule = pattern.as_str();
            if let Some((protocol, value)) = rule.split_once("://") {
                if protocol != scheme {
                    return false;
                }
                rule = value;
            }
            if let Some((name, required)) = rule.rsplit_once(':')
                && !rule.ends_with(']')
                && (name.ends_with(']') || !name.contains(':'))
            {
                if port != required {
                    return false;
                }
                rule = name;
            }
            if rule == "<local>" {
                return !host.contains(['.', ':']);
            }
            if rule.contains('*') {
                let glob = regex::escape(rule).replace(r"\*", ".*");
                return regex::Regex::new(&format!("^{glob}$")).is_ok_and(|re| re.is_match(&host));
            }
            if environment {
                let domain = rule.trim_start_matches('.');
                return host == domain
                    || host.strip_suffix(domain).is_some_and(|s| s.ends_with('.'));
            }
            host == rule
        })
}

#[cfg(any(windows, test))]
fn loopback(endpoint: &str) -> Option<(&str, &str)> {
    let (protocol, address) = endpoint.split_once("://")?;
    let (host, port) = address.rsplit_once(':')?;
    (host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified()))
    .then_some((protocol, port))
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
                if let Some(url) = url
                    && ["NO_PROXY", "no_proxy"]
                        .iter()
                        .any(|key| std::env::var(key).is_ok_and(|v| bypasses(url, &v, true)))
                {
                    return Ok(Routing::Script(None));
                }
                return static_proxy(&v)?.map(Routing::Environment).ok_or(INVALID);
            }
        }
    }
    let _ = url;
    Ok(Routing::Direct)
}
pub fn apt_default() -> wslctl_engine::AptSource {
    load()
        .map(|s| s.apt())
        .unwrap_or(wslctl_engine::AptSource::Ustc)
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
    assert_eq!(loopback("http://127.0.0.1:1080"), Some(("http", "1080")));
    assert_eq!(loopback("socks4://[::1]:1081"), Some(("socks4", "1081")));
    assert_eq!(loopback("http://172.30.0.1:7890"), None);
    assert_eq!(
        static_proxy("HTTP=127.0.0.1:1080").unwrap().as_deref(),
        Some("http://127.0.0.1:1080")
    );
    let settings: Settings = serde_json::from_str(r#"{"mode":"system"}"#).unwrap();
    assert!(!settings.apt_official);
}

#[test]
fn inherited_route_is_mode_aware_and_explicit_override_never_probes() {
    for scheme in ["http", "https", "socks4", "socks5"] {
        let mut s = Settings {
            mode: Mode::Manual,
            windows: format!("{scheme}://127.0.0.1:1080"),
            ..Default::default()
        };
        for mode in ["mirrored", "none", "virtioproxy", "bridged"] {
            let endpoint = s.guest_route(|| Ok(mode.into()), || panic!()).unwrap();
            assert_eq!(endpoint.as_ref(), Some(&s.windows));
        }
        assert_eq!(
            s.guest_route(|| Err(crate::nat::BLOCKED), || panic!())
                .unwrap()
                .as_ref(),
            Some(&s.windows)
        );
        let nat = s
            .guest_route(|| Ok("nat".into()), || Ok([172, 20, 0, 1].into()))
            .unwrap();
        assert_eq!(nat, Some(format!("{scheme}://172.20.0.1:1080")));
        assert!(
            s.guest_route(|| Ok("nat".into()), || Err(NEED_GUEST))
                .is_err()
        );
        s.guest = format!("{scheme}://localhost:2080");
        assert_eq!(
            s.guest_route(|| panic!(), || panic!()).unwrap().as_ref(),
            Some(&s.guest)
        );
        s.mode = Mode::Direct;
        assert_eq!(s.guest_route(|| panic!(), || panic!()).unwrap(), None);
    }
}

#[test]
fn honor_windows_exceptions_and_no_proxy_only_at_the_requested_destination() {
    let rules = "*.example.net;example.org:443;[::1];<local>";
    for url in [
        "https://A.example.net/a",
        "https://example.org/",
        "https://[::1]:4567/",
        "https://intranet",
    ] {
        assert!(bypasses(url, rules, false));
    }
    for url in [
        "https://example.net",
        "https://example.org:8080",
        "https://external.org/a.example.net",
        "https://unrelated.org",
    ] {
        assert!(!bypasses(url, rules, false));
    }
    assert!(bypasses(
        "https://cdn.example.com/a",
        ".example.com,localhost",
        true
    ));
    assert!(!bypasses("https://otherexample.com/", "example.com", true));
}
