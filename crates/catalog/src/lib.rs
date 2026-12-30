//! Versioned, embedded data shared by the Windows and Debian planners.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalog {
    pub windows: Section<WindowsDefaults>,
    pub base: Section<BaseDefaults>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Section<D> {
    schema_version: u32,
    kind: String,
    pub defaults: D,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    profiles: BTreeMap<String, Vec<String>>,
    pub items: Vec<Component>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowsDefaults {
    pub distro: String,
    pub wsl_version: u8,
    pub minimum_build: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BaseDefaults {
    pub git_credential_store: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: String,
    pub title: String,
    order: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sha256: BTreeMap<String, String>,
    /// Subresource Integrity values from npm for the bundled version baseline.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub integrity: BTreeMap<String, String>,
}

impl Catalog {
    pub fn embedded() -> Result<Self, String> {
        Self::parse(
            include_str!("../../../catalog/windows.json"),
            include_str!("../../../catalog/base.json"),
        )
    }

    fn parse(windows: &str, base: &str) -> Result<Self, String> {
        let catalog = Self {
            windows: serde_json::from_str(windows).map_err(|e| format!("windows.json: {e}"))?,
            base: serde_json::from_str(base).map_err(|e| format!("base.json: {e}"))?,
        };
        catalog.windows.validate("windows")?;
        catalog.base.validate("base")?;
        let ids: Vec<_> = catalog
            .base
            .items
            .iter()
            .map(|item| item.id.clone())
            .collect();
        if catalog.base.profiles.get("base") != Some(&ids)
            || !ids
                .iter()
                .map(String::as_str)
                .eq(["apt", "user", "wsl", "git", "zsh", "ssh", "docker", "fnm"])
            || !catalog
                .windows
                .items
                .iter()
                .map(|item| item.id.as_str())
                .eq(["features", "runtime", "import", "configure"])
        {
            return Err("基础安装清单缺项或顺序错误".into());
        }
        if catalog.windows.defaults.wsl_version != 2
            || !catalog.base.defaults.git_credential_store
            || !catalog.base.items[6].versions.contains_key("gitea")
            || ["gitea", "giteaImage"].iter().any(|id| {
                !catalog.base.items[6]
                    .sha256
                    .get(*id)
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            || catalog.windows.sources.len() != 1
            || catalog
                .windows
                .sources
                .get("wslRelease")
                .map(String::as_str)
                != Some("https://api.github.com/repos/microsoft/WSL/releases/latest")
        {
            return Err("安装默认值或下载来源无效".into());
        }
        Ok(catalog)
    }
}

impl<D> Section<D> {
    fn validate(&self, kind: &str) -> Result<(), String> {
        if self.kind != kind
            || self.schema_version != 1
            || self.items.iter().any(|c| c.title.trim().is_empty())
            || self
                .items
                .windows(2)
                .any(|pair| pair[0].order >= pair[1].order)
        {
            return Err(format!("{kind} 清单格式或顺序错误"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regression_node_runtime_dependency() {
        let catalog = Catalog::embedded().unwrap();
        let node = catalog
            .base
            .items
            .iter()
            .find(|item| item.id == "fnm")
            .unwrap();
        assert!(node.packages.iter().any(|p| p == "libatomic1"));
        assert_eq!(node.sha256["linux"].len(), 64);
    }

    #[test]
    fn reject_drift_and_unsafe_defaults() {
        let windows = include_str!("../../../catalog/windows.json");
        let base = include_str!("../../../catalog/base.json");
        assert!(Catalog::parse(windows, &base.replacen("\"fnm\"", "\"git\"", 1)).is_err());
        assert!(Catalog::parse(windows, &base.replace("true", "false")).is_err());
        assert!(Catalog::parse(&windows.replace("https:", "http:"), base).is_err());
        assert!(
            Catalog::parse(&windows.replace("api.github.com", "example.invalid"), base).is_err()
        );
        assert!(Catalog::parse(&windows.replace("wslRelease", "anotherSource"), base).is_err());
    }
}
