//! Non-secret settings shared by the planner, installation record and guest.
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gitea {
    pub lan_host: Option<String>,
    pub web_port: u16,
    pub ssh_port: u16,
}
impl Default for Gitea {
    fn default() -> Self {
        Self {
            lan_host: None,
            web_port: 3000,
            ssh_port: 2222,
        }
    }
}
impl Gitea {
    pub fn valid(&self) -> bool {
        self.web_port != 0
            && self.ssh_port != 0
            && self.web_port != self.ssh_port
            && self.lan_host.as_deref().is_none_or(|host| {
                if let Ok(ip) = host.parse::<Ipv4Addr>() {
                    return ip.is_private();
                }
                host.len() <= 253
                    && !host.eq_ignore_ascii_case("localhost")
                    && host.bytes().any(|b| b.is_ascii_alphabetic())
                    && host.split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
            })
    }
    pub fn url(&self) -> String {
        match &self.lan_host {
            Some(host) => format!("https://{host}:{}/", self.web_port),
            None => format!("http://localhost:{}/", self.web_port),
        }
    }
}

pub fn valid_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Selection, Sources};
    #[test]
    fn service_is_opt_in_and_uses_local_docker() {
        assert!(!Selection::base().has("gitea"));
        let mut s = Selection::parse("gitea").unwrap();
        assert_eq!(s.csv(), "docker,gitea");
        let c = wslctl_catalog::Catalog::embedded().unwrap();
        let items = s.items(&c, false);
        let d = items.iter().find(|v| v.id == "docker").unwrap();
        assert!(d.packages.iter().any(|p| p == "curl"));
        assert!(!d.packages.iter().any(|p| p == "docker-compose"));
        assert_eq!(d.sha256["gitea"].len(), 64);
        s.toggle("docker", false);
        assert!(!s.has("gitea"));
    }
    #[test]
    fn lan_hosts_and_ports_are_bounded() {
        let mut cfg = Gitea::default();
        assert!(cfg.valid());
        assert_eq!(cfg.url(), "http://localhost:3000/");
        for host in [
            "",
            "1.2.3.4",
            "localhost",
            "127.0.0.1",
            "x/y",
            "a:b",
            "x\ny",
            "-a",
            "..",
            "x --yes",
        ] {
            cfg.lan_host = Some(host.into());
            assert!(!cfg.valid());
        }
        for host in ["git.lan", "192.168.0.8"] {
            cfg.lan_host = Some(host.into());
            assert!(cfg.valid());
            assert_eq!(cfg.url(), format!("https://{host}:3000/"));
        }
        cfg.ssh_port = cfg.web_port;
        assert!(!cfg.valid());
        cfg.ssh_port = 0;
        assert!(!cfg.valid());
    }
    #[test]
    fn docker_sources_preserve_order_and_legacy_single_mirrors() {
        let mut s = Sources {
            node: Some("tuna".into()),
            ..Sources::default()
        };
        assert!(s.docker_mirrors().is_empty());
        let expected: &[(&str, &[&str])] = &[
            ("official", &[]),
            (
                "domestic",
                &[
                    "https://docker.m.daocloud.io",
                    "https://docker.1ms.run",
                    "https://docker.xuanyuan.me",
                ],
            ),
            ("daocloud", &["https://docker.m.daocloud.io"]),
            ("1ms", &["https://docker.1ms.run"]),
            ("dockerproxy", &["https://dockerproxy.net"]),
            ("dockerproxy-cool", &["https://dockerproxy.cool"]),
            ("1panel", &["https://hub.1panel.dev"]),
        ];
        for &(source, mirrors) in expected {
            s.override_with(&Sources {
                docker: Some(source.into()),
                ..Default::default()
            });
            assert!(s.valid());
            assert_eq!(s.docker_mirrors(), mirrors);
            assert_eq!(s.node.as_deref(), Some("tuna"));
        }
        s.docker = Some("https://arbitrary".into());
        assert!(!s.valid());
    }
}
