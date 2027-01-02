//! Pure planning: no access to processes, disks or the network.
use serde::Serialize;
use std::collections::BTreeSet;
use wslctl_catalog::{Catalog, Component};

/// Earlier releases sharing the current completed receipt, marker and event
/// formats. Pending tasks and protocol messages still require their own checks.
pub fn compatible_releases() -> impl Iterator<Item = &'static str> {
    include_str!("compatible-releases.txt").lines()
}

pub fn compatible_previous_release(version: &str) -> bool {
    !version.is_empty()
        && version != env!("CARGO_PKG_VERSION")
        && compatible_releases().any(|known| known == version)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan<'a> {
    pub distro: &'a str,
    pub user: Option<&'a str>,
    pub profile: &'static str,
    pub architecture: &'static str,
    pub minimum_build: u32,
    pub wsl_version: u8,
    pub windows: &'a [Component],
    pub base: &'a [Component],
    pub packages: BTreeSet<&'a str>,
    pub git_credential_store: bool,
    pub notices: Vec<&'static str>,
}

fn instance_syntax(distro: &str) -> Result<(), &'static str> {
    if !(1..=64).contains(&distro.len())
        || !distro.as_bytes()[0].is_ascii_alphanumeric()
        || !distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(
            "实例名须以英文字母或数字开头，仅允许字母、数字、点、连字符和下划线，最多 64 位",
        );
    }
    if distro.ends_with('.') {
        return Err("实例名不能以点结尾");
    }
    Ok(())
}

pub fn protected_instance(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "docker-desktop",
        "rancher-desktop",
        "podman-machine",
        "podman-default",
        "wslg",
        "wsl-vpnkit",
        "k8s-desktop",
    ]
    .iter()
    .any(|p| n.starts_with(p))
}
/// New names also become Windows directory names. Existing receipts keep
/// their original identities even if a new restriction is introduced.
pub fn validate_new_instance(name: &str) -> Result<(), &'static str> {
    instance_syntax(name)?;
    let key = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if protected_instance(name)
        || name.eq_ignore_ascii_case("Legacy")
        || matches!(key.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (key.starts_with("COM") || key.starts_with("LPT"))
            && key.len() == 4
            && key.as_bytes()[3].is_ascii_digit()
    {
        return Err("该实例名由 Windows 或 WSL 保留，请更换名称");
    }
    Ok(())
}

pub fn plan<'a>(
    catalog: &'a Catalog,
    distro: Option<&'a str>,
    user: Option<&'a str>,
) -> Result<Plan<'a>, &'static str> {
    let host = &catalog.windows.defaults;
    let distro = distro.unwrap_or(&host.distro);
    instance_syntax(distro)?;
    if let Some(name) = user {
        validate_user_syntax(name)?;
    }
    let base = &catalog.base.items;
    let mut notices = vec![
        "仅预览，无主机探测。实际安装需要管理员授权，可能需要重启 Windows。",
        "仅新建独立实例，遇到同名实例停止。默认不部署业务服务。",
        "仅配置实例内 SSH 服务。日常用户密码锁定，加入 sudo 与 docker 组，Docker 权限等同 root。",
    ];
    if user.is_none() {
        notices.push("实际安装前需确认 Debian 日常用户名。");
    }
    Ok(Plan {
        distro,
        user,
        profile: "base",
        architecture: "x64",
        minimum_build: host.minimum_build,
        wsl_version: host.wsl_version,
        windows: &catalog.windows.items,
        base,
        packages: base
            .iter()
            .flat_map(|c| c.packages.iter().map(String::as_str))
            .collect(),
        git_credential_store: catalog.base.defaults.git_credential_store,
        notices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_instance_names_respect_windows_and_wsl() {
        for n in ["alpha.01", "wslctl_2-1", "9", &"x".repeat(64)] {
            assert!(validate_new_instance(n).is_ok(), "{n}");
        }
        for n in [
            "",
            "debian.",
            ".hidden",
            "-",
            "../a",
            "a b",
            "测试",
            "cOn.txt",
            "aux",
            "com1.2",
            "LPT9",
            "Legacy",
            "Docker-Desktop-data",
            "WSLG",
            &"a".repeat(65),
        ] {
            assert!(validate_new_instance(n).is_err(), "{n}");
        }
    }
    #[test]
    fn invalid_identities() {
        let c = Catalog::embedded().unwrap();
        for name in ["", "root", "-u", "Test", "user name", "user;id", "a/../b"] {
            assert!(plan(&c, None, Some(name)).is_err());
        }
        for name in ["", "--help", "../foo", "my distro", "a:b"] {
            assert!(plan(&c, Some(name), None).is_err());
        }
    }
    #[test]
    fn deterministic_base() {
        let c = Catalog::embedded().unwrap();
        let p = plan(&c, None, None).unwrap();
        assert_eq!(p.distro, "Debian-wslctl");
        assert_eq!(p.user, None);
        assert_eq!(p.base.len(), 8);
        assert!(p.packages.contains("libatomic1"));
        assert!(!p.packages.contains("python3"));
        assert!(p.git_credential_store);
    }
}
mod selection;
pub use selection::*;

mod account;
pub use account::*;

mod gitea;
pub use gitea::{Gitea, valid_fingerprint};
mod sources;
pub use sources::{
    DOCKER_DOMESTIC_MIRRORS, DOCKER_SOURCES, LEGACY_DOCKER_SOURCES, MIRRORS, PNPM_MIRRORS, Sources,
    valid_proxy,
};
