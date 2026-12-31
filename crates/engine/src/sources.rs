//! Curated download roots only. A task never supplies an arbitrary executable URL.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fnm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnpm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docker: Option<String>,
}
pub const MIRRORS: [&str; 3] = ["official", "npmmirror", "tencent"];
impl Sources {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn docker_mirror(&self) -> Option<&'static str> {
        match self.docker.as_deref() {
            Some("daocloud") => Some("https://docker.m.daocloud.io"),
            Some("1ms") => Some("https://docker.1ms.run"),
            _ => None,
        }
    }
    pub fn valid(&self) -> bool {
        matches!(
            self.docker.as_deref(),
            None | Some("official" | "daocloud" | "1ms")
        ) && matches!(self.fnm.as_deref(), None | Some("builtin" | "github"))
            && [&self.node, &self.pnpm]
                .iter()
                .all(|v| v.as_deref().is_none_or(|s| MIRRORS.contains(&s)))
    }
    pub fn override_with(&mut self, other: &Self) {
        for (old, new) in [
            (&mut self.fnm, &other.fnm),
            (&mut self.node, &other.node),
            (&mut self.pnpm, &other.pnpm),
            (&mut self.docker, &other.docker),
        ] {
            if new.is_some() {
                old.clone_from(new)
            }
        }
    }
    pub fn node_url(&self) -> &'static str {
        match self.node.as_deref() {
            Some("npmmirror") => "https://npmmirror.com/mirrors/node",
            Some("tencent") => "https://mirrors.cloud.tencent.com/nodejs-release",
            _ => "https://nodejs.org/dist",
        }
    }
    pub fn pnpm_url(&self) -> &'static str {
        match self.pnpm.as_deref() {
            Some("npmmirror") => "https://registry.npmmirror.com",
            Some("tencent") => "https://mirrors.tencent.com/npm",
            _ => "https://registry.npmjs.org",
        }
    }
}
/// All proxy consumers share the same credential-free endpoint grammar.
/// Reject ambiguous IPv4 spellings (for example, an octal loopback address)
/// that URL parsers and native commands might interpret differently.
pub fn valid_proxy(value: &str) -> bool {
    let Some((host, port)) = value
        .split_once("://")
        .filter(|(scheme, _)| matches!(*scheme, "http" | "https" | "socks4" | "socks5"))
        .and_then(|(_, v)| v.rsplit_once(':'))
    else {
        return false;
    };
    !host.is_empty()
        && host.len() <= 253
        && port.bytes().all(|v| v.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p != 0)
        && (host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|ip| ip.parse::<std::net::Ipv6Addr>().is_ok())
            || host.parse::<std::net::Ipv4Addr>().is_ok()
            || !host.rsplit('.').next().is_some_and(|label| {
                label.bytes().all(|b| b.is_ascii_digit())
                    || label
                        .strip_prefix("0x")
                        .or_else(|| label.strip_prefix("0X"))
                        .is_some_and(|v| v.bytes().all(|b| b.is_ascii_hexdigit()))
            }) && host.split('.').all(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
}

#[test]
fn proxy_and_sources_are_closed_sets() {
    for url in [
        "http://127.0.0.1:7890",
        "http://[::1]:3128",
        "http://desk:80",
        "https://office-proxy.example:443",
        "socks4://127.0.0.1:1080",
        "socks5://[::1]:1080",
    ] {
        assert!(valid_proxy(url));
    }
    for url in [
        "socks://x:12",
        "socks4://127.1:1080",
        "https://256.1.1.1:1200",
        "http://0177.00.00.1:1080",
        "http://0x7F000001:1080",
        "socks5://user@host:80",
        "https://host:",
        "socks4://host:1/path",
        "http://x:1/a",
        "http://u:p@x:1",
        "http://x:0",
        "http://x:81\r\n",
        "http://x:65536",
        "http://:80",
    ] {
        assert!(!valid_proxy(url))
    }
    let mut sources = Sources::default();
    assert!(sources.is_empty() && sources.valid());
    sources.node = Some("tencent".into());
    assert!(sources.node_url().ends_with("nodejs-release"));
    assert_eq!(sources.pnpm_url(), "https://registry.npmjs.org");
    sources.fnm = Some("https://other".into());
    assert!(!sources.valid());
}
