//! Parse captured Windows probe results without running commands.
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod health;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod initial_password;
pub mod offline;
#[derive(Debug, PartialEq, Eq)]
pub enum Runtime {
    Installed([u32; 3]),
    BootstrapPrompt,
    Unknown,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut parsed = [0; 3];
    for number in &mut parsed {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    match (parts.next(), parts.next()) {
        (None, None) | (Some("0"), None) => Some(parsed),
        _ => None,
    }
}

fn label(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Only an explicit WSL version is evidence of an installed runtime.
/// Unknown output cannot authorize an install or an update.
pub fn classify_version(code: i32, stdout: &str, stderr: &str) -> Runtime {
    let out = stdout.trim_start_matches('\u{feff}').trim();
    if code == 0 {
        if let Some(v) = version(out) {
            return Runtime::Installed(v);
        }
        for line in out.lines() {
            if let Some((key, value)) = line.split_once([':', '：'])
                && matches!(
                    label(key).as_str(),
                    "wsl version"
                        | "wsl 版本"
                        | "wsl版本"
                        | "wsl-version"
                        | "wsl バージョン"
                        | "wsl 버전"
                        | "version wsl"
                        | "version de wsl"
                        | "versión de wsl"
                        | "versão do wsl"
                        | "versione wsl"
                        | "версия wsl"
                )
            {
                return version(value.trim()).map_or(Runtime::Unknown, Runtime::Installed);
            }
        }
    }
    for line in out.lines().chain(stderr.lines()) {
        let text = label(line);
        if let Some((key, value)) = text.split_once([':', '：'])
            && matches!(
                key.trim(),
                "invalid command line option" | "命令行选项无效" | "无效的命令行选项"
            )
            && value.trim() == "--version"
        {
            return Runtime::BootstrapPrompt;
        }
        let mut tokens = text
            .split(|c: char| !c.is_ascii_alphanumeric() && !".-/".contains(c))
            .filter(|s| !s.is_empty())
            .peekable();
        while let Some(word) = tokens.next() {
            if (word == "wsl.exe"
                && matches!(
                    tokens.peek().map(|s| s.trim_end_matches('.')),
                    Some("--install" | "--update")
                ))
                || matches!(
                    word.trim_end_matches('.'),
                    "aka.ms/wslinstall" | "//aka.ms/wslinstall"
                )
            {
                return Runtime::BootstrapPrompt;
            }
        }
    }
    Runtime::Unknown
}

#[cfg(test)]
mod tests {
    use super::{Runtime::*, classify_version};
    #[test]
    fn ltsc_double_cr() {
        for s in [
            "WSL 版本： 3.0.5.0\r\r\n内核版本: 6.1.2",
            "WSL version: 3.0.5\r\r\n",
            "3.0.5.0",
        ] {
            assert_eq!(classify_version(0, s, ""), Installed([3, 0, 5]));
        }
    }
    #[test]
    fn bootstrap_on_either_stream() {
        for s in [
            "命令行选项无效: --version\r\r\n",
            "Run 'wsl.exe --install'.",
            "请运行“wsl.exe --update”",
            "https://aka.ms/wslinstall",
        ] {
            assert_eq!(classify_version(1, s, ""), BootstrapPrompt);
            assert_eq!(classify_version(1, "", s), BootstrapPrompt);
        }
    }
    #[test]
    fn unrelated_versions_are_inconclusive() {
        for s in [
            "WSLg version: 1.2.3",
            "Windows version: 10.0.26100",
            "WSL version: 1.2.3.4",
            "Access denied",
            "wsl.exe --install-other",
        ] {
            assert_eq!(classify_version(0, s, ""), Unknown);
        }
        assert_eq!(classify_version(1, "WSL version: 3.0.5", ""), Unknown);
    }
    #[test]
    fn compatible_releases_are_ordered_before_the_current_version() {
        let mut previous = semver::Version::parse("0.1.0-rc.1").unwrap();
        for entry in wslctl_engine::compatible_releases() {
            let version = semver::Version::parse(entry).unwrap();
            assert!(version.build.is_empty() && version > previous);
            previous = version;
        }
        assert!(previous < semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    }
}

const SNAPSHOT_VERSIONS: [&str; 17] = [
    env!("CARGO_PKG_VERSION"),
    "3.0.0-alpha.11",
    "3.0.0-alpha.12",
    "3.0.0-alpha.13",
    "3.0.0-alpha.14",
    "3.0.0-alpha.15",
    "3.0.0-alpha.16",
    "3.0.0-alpha.17",
    "3.0.0-alpha.18",
    "3.0.0-alpha.19",
    "3.0.0-alpha.20",
    "3.0.0-alpha.21",
    "3.0.0-alpha.22",
    "3.0.0-alpha.23",
    "3.0.0-alpha.24",
    "3.0.0-alpha.25",
    "0.1.0-rc.1",
];

/// Both the CLI parser and the Windows event reader use this allowlist.
pub fn snapshot_versions() -> impl Iterator<Item = &'static str> {
    SNAPSHOT_VERSIONS
        .into_iter()
        .chain(wslctl_engine::compatible_releases())
}

mod deployment;
pub mod i18n;
pub mod library;
pub mod nat;
pub mod network;
pub mod paths;
pub mod runtime;
pub use deployment::{Failure, Result, decode, validate_location};
#[cfg(all(windows, target_arch = "x86_64"))]
mod host;
#[cfg(all(windows, target_arch = "x86_64"))]
mod native;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use host::{
    backup_location, execute_with_distribution, gitea::gitea_initial_password, location,
};

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn gitea_initial_password(_: &str, _: Option<&str>) -> Result<String> {
    Err(Failure::new(
        "host",
        "windows.unsupported",
        "仅支持在 Windows x64 上执行此操作",
    ))
}
#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn location(distro: &str) -> Result<String> {
    Ok(format!(r"%LOCALAPPDATA%\wslctl\instances\{distro}"))
}
#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn execute_with_distribution(
    _: &wslctl_catalog::Catalog,
    _: &str,
    _: Option<wslctl_storage::Target>,
    _: Option<&str>,
    _: Option<&str>,
    _: wslctl_storage::Software,
    _: Option<&str>,
) -> Result<serde_json::Value> {
    Err(Failure::new(
        "host",
        "windows.unsupported",
        "仅支持在 Windows x64 上执行此操作",
    ))
}

pub fn execute(
    c: &wslctl_catalog::Catalog,
    mode: &str,
    target: Option<wslctl_storage::Target>,
    caller: Option<&str>,
    user: Option<&str>,
    software: wslctl_storage::Software,
) -> Result<serde_json::Value> {
    execute_with_distribution(c, mode, target, caller, user, software, None)
}

pub mod progress;

#[cfg(all(windows, target_arch = "x86_64"))]
pub use host::wizard;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod recovery;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod ticket;
pub fn recovery_status(reset: bool, dry_run: bool) -> Result<serde_json::Value> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let status = wizard::inspect_progress()?;
        let mut report = status.report();
        if reset {
            report["dryRun"] = dry_run.into();
            if !dry_run && status.code != "state.idle" {
                let once = wizard::reset_progress(&status.token)?;
                return Ok(
                    serde_json::json!({"reset":true,"dryRun":false,"previous":report,"runOnce":once}),
                );
            } else {
                report["reset"] = false.into();
            }
        }
        Ok(report)
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (reset, dry_run);
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "修复与续装仅支持 Windows x64",
        ))
    }
}

pub fn upgrade_agent(name: &str, expected: Option<&str>) -> Result<serde_json::Value> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        wizard::upgrade_agent(name, expected)
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (name, expected);
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "仅适用于 Windows x64",
        ))
    }
}
pub mod management;

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod diagnostics;

pub fn export_diagnostics() -> Result<serde_json::Value> {
    report(false, None)
}
pub fn report(snapshot: bool, source: Option<&str>) -> Result<serde_json::Value> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        if snapshot {
            return diagnostics::snapshot(source);
        }
        diagnostics::export()
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (snapshot, source);
        Err(Failure::new(
            "diagnostics",
            "windows.unsupported",
            "诊断包仅支持 Windows x64",
        ))
    }
}

pub fn protect(id: &wslctl_engine::GitIdentity) -> Result<Vec<u8>> {
    if !id.valid() {
        return Err(Failure::new(
            "git",
            "git.identity",
            "请手动填写 Git 用户名和有效邮箱",
        ));
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        diagnostics::trace(
            "identity",
            || {
                native::dpapi(&serde_json::to_vec(id).unwrap(), true)
                    .map_err(|_| recovery::failure("git.identity"))
            },
            |_, _| ("finish", 0, ""),
        )
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "需要 Windows x64",
        ))
    }
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod msix;
pub mod preferences;

mod decision;
pub mod mirrors;
pub use decision::{choose_software, request_builtin, with_software_picker};
pub use wslctl_protocol::ComponentIssue;
pub mod accounts;
pub mod ssh;

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub mod credentials;
