use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use wslctl_catalog::{Catalog, Component};

/// Report-only evidence. Never use a package name to grant a retry or skip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AptAttempt {
    pub targets: Vec<String>,
    pub failed_package: Option<String>,
    pub reason: String,
}

impl AptAttempt {
    pub fn valid(&self) -> bool {
        static PACKAGES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
        let known = PACKAGES.get_or_init(|| {
            Catalog::embedded()
                .map(|c| c.base.items.into_iter().flat_map(|i| i.packages).collect())
                .unwrap_or_default()
        });
        self.targets.len() <= 32
            && self.targets.iter().collect::<BTreeSet<_>>().len() == self.targets.len()
            && self
                .targets
                .iter()
                .chain(&self.failed_package)
                .all(|p| known.contains(p))
            && matches!(
                self.reason.as_str(),
                "apt-missing"
                    | "apt-network"
                    | "apt-mirror"
                    | "apt-cache"
                    | "apt-timeout"
                    | "apt-removal"
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Development,
    Utilities,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct OptionSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub description: &'static str,
    pub recommended: bool,
}
// Keep the legacy list of (id, label) pairs and richer metadata in sync.
macro_rules! options {
    ($($group:ident { $(($id:literal, $name:literal, $hint:literal, $recommended:literal)),+ $(,)? })+) => {
        pub const OPTIONS: &[(&str,&str)] = &[$($(($id,$name),)+)+];
        pub const SOFTWARE: &[OptionSpec] = &[$($(OptionSpec{id:$id,name:$name,group:Group::$group,description:$hint,recommended:$recommended},)+)+];
    }
}
options! {
    Development {
        ("git","Git","版本控制，需要提交身份",true),
        ("zsh","Zsh","交互式命令行环境",true),
        ("ohmyzsh","Oh My Zsh","Zsh 框架，依赖 Git 和 Zsh",true),
        ("autosuggestions","Zsh 自动建议","依据历史补全命令，只需 Zsh",true),
        ("highlighting","Zsh 语法高亮","标记命令与语法，只需 Zsh",true),
        ("ssh","SSH 服务","启用实例内的远程登录服务",false),
        ("docker","Docker Engine","运行容器，授予高权限",false),
        ("gitea","Gitea","自托管 Git 服务，依赖 Docker",false),
        ("compose","Docker Compose","编排多容器，依赖 Docker",false),
        ("buildx","Docker Buildx","构建镜像，依赖 Docker",false),
        ("fnm","fnm","管理 Node.js 版本",false),
        ("node","Node.js LTS","运行 JavaScript，依赖 fnm",false),
        ("pnpm","pnpm","管理依赖，需 Node.js LTS",false),
        ("upgrade","完整升级 Debian","升级系统中已安装的软件包",false),
    }
    Utilities {
        ("curl","curl","请求网络资源与 API",true),
        ("vim","Vim","终端文本编辑器",true),
        ("eza","eza","增强文件列表",true),
        ("bat","bat","高亮查看文件",true),
        ("htop","htop","查看负载与进程",true),
        ("unzip","unzip","解压 ZIP 文件",true),
        ("pigz","pigz","并行 gzip 压缩",false),
        ("pixz","pixz","并行 xz 压缩",false),
        ("joe","joe","轻量文本编辑器",false),
        ("wget","wget","网络文件下载",false),
        ("tar","tar","文件归档和解包",false),
        ("gzip","gzip","处理 .gz 文件",false),
        ("bzip2","bzip2","处理 .bz2 文件",false),
        ("xz-utils","xz-utils","处理 .xz 文件",false),
        ("zip","zip","创建 ZIP 文件",false),
        ("lrzsz","lrzsz","终端文件传输",false),
        ("proxychains4","proxychains4","为命令设置代理",false),
        ("inetutils-telnet","telnet","检查 TCP 端口，明文协议",false),
    }
}
const REQUIRES: &[(&str, &str)] = &[
    ("ohmyzsh", "git"),
    ("ohmyzsh", "zsh"),
    ("autosuggestions", "zsh"),
    ("highlighting", "zsh"),
    ("gitea", "docker"),
    ("compose", "docker"),
    ("buildx", "docker"),
    ("pnpm", "node"),
    ("node", "fnm"),
];
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Selection(BTreeSet<String>);
impl Selection {
    pub fn has(&self, id: &str) -> bool {
        self.0.contains(id)
    }
    pub fn csv(&self) -> String {
        self.0.iter().cloned().collect::<Vec<_>>().join(",")
    }
    pub fn parse(s: &str) -> Result<Self, &'static str> {
        let mut v = Self::default();
        if s == "none" {
            return Ok(v);
        }
        for i in s.split(',') {
            if !OPTIONS.iter().any(|(id, _)| *id == i) {
                return Err("未知组件，请使用 list 查看");
            }
            v.toggle(i, true)
        }
        Ok(v)
    }
    pub fn valid(&self) -> bool {
        self.0.is_empty() || Self::parse(&self.csv()).as_ref() == Ok(self)
    }
    /// A server must never be added silently when extending the catalog.
    pub fn base() -> Self {
        let mut selected = Self::full();
        selected.toggle("gitea", false);
        selected
    }
    pub fn full() -> Self {
        Self(OPTIONS.iter().map(|(s, _)| s.to_string()).collect())
    }
    pub fn merge(&mut self, v: &Self) {
        self.0.extend(v.0.iter().cloned())
    }
    /// Keep the requested set intact. A deferred Git stays in the dependency
    /// graph until the caller chooses whether to install bundled Oh My Zsh.
    /// The pending flag excludes Git itself from the executable item list.
    pub fn effective(&self, deferred: &BTreeSet<String>) -> Self {
        let mut selected = self.clone();
        for id in deferred {
            if id != "git" {
                selected.toggle(id, false);
            }
            if matches!(id.as_str(), "curl" | "unzip") {
                selected.toggle("fnm", false);
            }
            if matches!(id.as_str(), "tar" | "gzip") {
                selected.toggle("node", false);
            }
        }
        selected
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
    pub fn toggle(&mut self, id: &str, on: bool) {
        if on {
            self.0.insert(id.into());
        } else {
            self.0.remove(id);
        }
        for &(child, parent) in REQUIRES {
            if on && id == child {
                self.toggle(parent, true)
            }
            if !on && id == parent {
                self.toggle(child, false)
            }
        }
    }
    pub fn items(&self, c: &Catalog, pending: bool) -> Vec<Component> {
        c.base
            .items
            .iter()
            .filter(|i| {
                matches!(i.id.as_str(), "apt" | "user" | "wsl")
                    || self.has(&i.id) && !(pending && i.id == "git")
            })
            .cloned()
            .map(|mut i| {
                i.packages.retain(|p| match i.id.as_str() {
                    "apt" => {
                        matches!(p.as_str(), "sudo" | "adduser" | "ca-certificates")
                            || p != "git" && self.has(p)
                    }
                    "git" => p == "git",
                    "fnm" if matches!(p.as_str(), "tar" | "gzip" | "libatomic1") => {
                        self.has("node")
                    }
                    "zsh" => match p.as_str() {
                        "zsh" | "zsh-common" => true,
                        "zsh-autosuggestions" => self.has("autosuggestions"),
                        "zsh-syntax-highlighting" => self.has("highlighting"),
                        _ => false,
                    },
                    "docker" => match p.as_str() {
                        "curl" => self.has("gitea"),
                        "docker-compose" => self.has("compose"),
                        "docker-buildx" => self.has("buildx"),
                        _ => true,
                    },
                    _ => true,
                });
                if i.id == "docker" && !self.has("gitea") {
                    i.versions.remove("gitea");
                    i.sha256.remove("gitea");
                    i.sha256.remove("giteaImage");
                }
                i
            })
            .collect()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
}
impl GitIdentity {
    pub fn valid(&self) -> bool {
        let clean = |s: &str| {
            !s.is_empty()
                && s == s.trim()
                && s.len() <= 254
                && !s.contains(['<', '>'])
                && !s.chars().any(char::is_control)
        };
        clean(&self.name)
            && clean(&self.email)
            && !self.email.chars().any(char::is_whitespace)
            && self
                .email
                .split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@'))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependency_closure() {
        let mut v = Selection::parse("pnpm,ohmyzsh,compose").unwrap();
        assert_eq!(v.csv(), "compose,docker,fnm,git,node,ohmyzsh,pnpm,zsh");
        v.toggle("git", false);
        v.toggle("fnm", false);
        assert_eq!(v.csv(), "compose,docker,zsh");
        assert!(Selection::parse("sudo,-x").is_err());
    }
    #[test]
    fn minimal_and_shell() {
        let c = Catalog::embedded().unwrap();
        assert_eq!(Selection::default().items(&c, false).len(), 3);
        for s in ["zsh", "ohmyzsh"] {
            let items = Selection::parse(s).unwrap().items(&c, true);
            assert_eq!(items.len(), 4);
            assert!(
                !items
                    .iter()
                    .flat_map(|c| &c.packages)
                    .any(|p| p == "git" || p == "eza")
            );
        }
    }
    #[test]
    fn identity() {
        for (name, email, ok) in [
            ("张 三", "a@example.org", true),
            ("a\nb", "x@y", false),
            ("a", "a@@x", false),
            ("", "a@b", false),
        ] {
            assert_eq!(
                GitIdentity {
                    name: name.into(),
                    email: email.into()
                }
                .valid(),
                ok
            )
        }
    }
}

/// Only explicit choices are editable. Recompute implicit dependencies on
/// every edit so unchecking a dependent never removes a manual choice.
#[derive(Default)]
pub struct SoftwareDraft {
    pub installed: Selection,
    pub git_pending: bool,
    missing: BTreeSet<String>,
    requested: Selection,
}
#[derive(Clone, Copy)]
pub enum Preset {
    Recommended,
    All,
    Clear,
}
impl SoftwareDraft {
    pub fn for_instance(mut installed: Selection, git_pending: bool) -> Self {
        let mut requested = Selection::default();
        // Oh My Zsh can be installed from the bundle while Git is deferred.
        if git_pending {
            installed.0.remove("git");
            requested.toggle("git", true);
        }
        Self {
            installed,
            git_pending,
            missing: requested.0.clone(),
            requested,
        }
    }
    pub fn with_missing(mut installed: Selection, missing: &BTreeSet<String>) -> Self {
        let mut requested = Selection::default();
        for id in missing {
            if installed.0.remove(id) {
                requested.0.insert(id.clone());
            }
        }
        Self {
            installed,
            git_pending: requested.has("git"),
            missing: requested.0.clone(),
            requested,
        }
    }
    pub fn pending(&self, id: &str) -> bool {
        self.missing.contains(id)
    }
    pub fn select(&mut self, id: &str, on: bool) {
        if self.installed.has(id) || !OPTIONS.iter().any(|(key, _)| *key == id) {
            return;
        }
        if on {
            self.requested.0.insert(id.into());
        } else {
            self.requested.toggle(id, false);
        }
    }
    pub fn apply(&mut self, group: Group, preset: Preset) {
        for entry in SOFTWARE.iter().filter(|e| e.group == group) {
            self.requested.0.remove(entry.id);
            if matches!(preset, Preset::All)
                || (matches!(preset, Preset::Recommended) && entry.recommended)
            {
                self.select(entry.id, true);
            }
        }
    }
    pub fn additions(&self) -> Selection {
        let mut v = Selection::default();
        for id in &self.requested.0 {
            v.toggle(id, true);
        }
        v
    }
    pub fn explicitly_selected(&self, id: &str) -> bool {
        self.requested.has(id)
    }
    pub fn needs_git(&self) -> bool {
        !self.installed.has("git") && self.additions().has("git")
    }
}
#[cfg(test)]
mod draft_tests {
    use super::*;
    #[test]
    fn presets_do_not_modify_the_other_tab() {
        let mut d = SoftwareDraft::default();
        d.apply(Group::Development, Preset::Recommended);
        assert_eq!(
            d.additions().csv(),
            "autosuggestions,git,highlighting,ohmyzsh,zsh"
        );
        d.apply(Group::Utilities, Preset::Recommended);
        assert_eq!(
            d.additions().csv(),
            "autosuggestions,bat,curl,eza,git,highlighting,htop,ohmyzsh,unzip,vim,zsh"
        );
        d.apply(Group::Development, Preset::All);
        d.apply(Group::Utilities, Preset::All);
        assert_eq!(d.additions(), Selection::full());
        d.apply(Group::Development, Preset::Clear);
        assert_eq!(d.additions().0.len(), 18);
        assert!(!d.needs_git());
        d.apply(Group::Utilities, Preset::Clear);
        assert_eq!(d.additions(), Selection::default());
    }
    #[test]
    fn manual_and_implicit_choices_are_distinct() {
        let mut d = SoftwareDraft::default();
        d.select("highlighting", true);
        assert!(d.additions().has("zsh") && !d.explicitly_selected("zsh") && !d.needs_git());
        d.select("ohmyzsh", true);
        assert!(d.needs_git());
        d.select("git", false);
        assert!(!d.additions().has("ohmyzsh"));
        assert!(d.additions().has("zsh"));
        d.select("highlighting", false);
        assert_eq!(d.additions(), Selection::default());
        d.select("fnm", true);
        d.select("pnpm", true);
        d.select("node", false);
        assert_eq!(d.additions().csv(), "fnm");
    }
    #[test]
    fn installed_and_pending_are_distinct() {
        let mut d = SoftwareDraft::for_instance(Selection::parse("ohmyzsh").unwrap(), true);
        assert!(d.installed.has("ohmyzsh") && d.needs_git());
        d.apply(Group::Development, Preset::Clear);
        assert!(d.installed.has("ohmyzsh") && !d.needs_git());
        let mut d = SoftwareDraft::for_instance(Selection::parse("git").unwrap(), false);
        d.select("ohmyzsh", true);
        assert!(!d.needs_git());
        assert!(d.additions().valid());
        d.select("git", false);
        assert!(d.additions().has("ohmyzsh"));
    }
}

#[cfg(test)]
mod deferral_tests {
    use super::*;
    #[test]
    fn rendered_packages_omit_only_deferred_components() {
        let c = Catalog::embedded().unwrap();
        let s = Selection::parse("eza,vim,htop,buildx,compose,pnpm,autosuggestions,highlighting")
            .unwrap();
        let omitted = BTreeSet::from(["eza", "compose", "node", "highlighting"].map(str::to_owned));
        let active = s.effective(&omitted);
        assert!(active.valid() && active.has("fnm") && !active.has("pnpm"));
        let packages = active
            .items(&c, false)
            .into_iter()
            .flat_map(|c| c.packages)
            .collect::<BTreeSet<_>>();
        for p in [
            "docker-buildx",
            "zsh-autosuggestions",
            "vim",
            "htop",
            "ca-certificates",
        ] {
            assert!(packages.contains(p));
        }
        for p in [
            "docker-compose",
            "zsh-syntax-highlighting",
            "eza",
            "libatomic1",
        ] {
            assert!(!packages.contains(p));
        }
    }
}
