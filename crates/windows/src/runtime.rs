//! Runtime installation policy. No choice grants permission to skip the
//! post-install check or to replace a compatible local runtime.
use crate::{Failure, Result};

pub fn offline_version() -> [u32; 3] {
    wslctl_download::bundled_msi().version
}

pub const MINIMUM: [u32; 3] = [2, 5, 9];

/// A read-only platform check. Only explicit preparation can apply this action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Reuse([u32; 3]),
    Install,
    Update([u32; 3]),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Native,
    Web,
    Github,
    Local(String),
}
impl Source {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "github" => Ok(Self::Github),
            path if crate::validate_location(path)
                && (path.to_ascii_lowercase().ends_with(".msi")
                    || (crate::offline::available()
                        && path.to_ascii_lowercase().ends_with(".msixbundle"))) =>
            {
                Ok(Self::Local(path.to_owned()))
            }
            _ => Err(Failure::new(
                "runtime",
                "windows.msi-path",
                "请填写本地磁盘上的完整 .msi 文件路径，或指定 github",
            )),
        }
    }
}

type Picker = dyn Fn(Failure) -> Result<Source>;
thread_local! {
    static OPTIONS: std::cell::RefCell<(Source, Option<Box<Picker>>)> = const {
        std::cell::RefCell::new((Source::Native, None))
    };
}
/// Scope the choice to a single invocation on the current installation
/// worker. Never persist an MSI path or a retry decision in a task.
pub fn with_options<T>(source: Source, picker: Option<Box<Picker>>, run: impl FnOnce() -> T) -> T {
    struct Restore((Source, Option<Box<Picker>>));
    impl Drop for Restore {
        fn drop(&mut self) {
            OPTIONS.set(std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(OPTIONS.replace((source, picker)));
    run()
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod policy {
    use super::*;
    use crate::Runtime;

    pub(crate) fn selected() -> Source {
        OPTIONS.with_borrow(|o| o.0.clone())
    }
    pub(crate) fn recover(e: Failure) -> Result<Source> {
        OPTIONS.with_borrow(|o| o.1.as_ref().ok_or(e)?(e))
    }
    pub(crate) const NATIVE_FAILED: Failure = Failure::new(
        "runtime",
        "windows.wsl-native",
        "微软原生 WSL 安装或更新未完成。请检查网络和 Microsoft Store 服务，重试或使用 resume --yes --wsl-msi github 或本地 MSI 路径。",
    );
    pub(crate) const UPDATE_REQUIRED: Failure = Failure::new(
        "runtime",
        "library.update-required",
        "重启后需先运行 wsl.exe --update 并核实版本。请在「安装实例」中继续更新，或在管理员终端执行 prepare-wsl --update --yes。已有安装任务请继续原任务。",
    );
    pub(crate) const UPDATE_FAILED: Failure = Failure::new(
        "runtime",
        "windows.wsl-update",
        "WSL 更新或版本核验未完成，尚未查询发行版。请检查网络和 Microsoft Store，可重试、选择 Web 下载或用官方 MSI 修复。",
    );
    /// Only these two fixed argument lists can request a private WSL console.
    /// CreateProcessW receives the absolute application path separately.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum UpdateCommand {
        Native,
        Web,
    }
    impl UpdateCommand {
        pub(crate) fn command_line(self) -> &'static str {
            match self {
                Self::Native => "wsl.exe --update",
                Self::Web => "wsl.exe --update --web-download",
            }
        }
        pub(crate) fn stage(self) -> &'static str {
            match self {
                Self::Native => "执行 wsl.exe --update 更新平台",
                Self::Web => "通过 Web 下载更新 WSL",
            }
        }
    }
    pub(crate) const UNKNOWN: Failure = Failure::new(
        "runtime",
        "windows.wsl-version",
        "无法确认 WSL 运行时状态，已停止安装。请核对 WSL 服务和版本，导出报告后再继续。",
    );
    pub(crate) const DIGEST: Failure = Failure::new(
        "runtime",
        "windows.digest",
        "MSI 大小或 SHA-256 不匹配。请使用微软发布的 WSL 3.0.5 x64 原包或可在线核验的最新稳定版。",
    );
    pub(crate) const BUSY: Failure = Failure::new(
        "runtime",
        "windows.msi-busy",
        "Windows Installer 正在执行其他安装。请等待安装结束，重启后再继续本任务。",
    );
    pub(crate) fn plan(runtime: Runtime) -> Result<Action> {
        match runtime {
            Runtime::Installed(v) if v >= MINIMUM => Ok(Action::Reuse(v)),
            Runtime::Installed([0, ..]) | Runtime::Unknown => Err(UNKNOWN),
            Runtime::Installed(v) => Ok(Action::Update(v)),
            Runtime::BootstrapPrompt => Ok(Action::Install),
        }
    }
    pub(crate) fn describe(runtime: Runtime) -> (String, &'static str) {
        let version = match runtime {
            Runtime::Installed([a, b, c]) => format!("{a}.{b}.{c}"),
            Runtime::BootstrapPrompt => "bootstrap".to_owned(),
            Runtime::Unknown => "unknown".to_owned(),
        };
        let action = match plan(runtime) {
            Ok(Action::Reuse(_)) => "ready",
            Ok(Action::Install) => "install",
            Ok(Action::Update(_)) => "update",
            Err(_) => "unknown",
        };
        (version, action)
    }

    #[test]
    fn previews_identify_the_action_without_running_windows_commands() {
        assert_eq!(
            describe(Runtime::Installed([2, 5, 8])),
            ("2.5.8".into(), "update")
        );
        assert_eq!(
            describe(Runtime::Installed(MINIMUM)),
            ("2.5.9".into(), "ready")
        );
        assert_eq!(
            describe(Runtime::BootstrapPrompt),
            ("bootstrap".into(), "install")
        );
        assert_eq!(describe(Runtime::Unknown), ("unknown".into(), "unknown"));
    }

    pub(crate) const MISSING: Failure = Failure::new(
        "runtime",
        "library.runtime-missing",
        "未检测到可用的 WSL 运行时。请在「安装实例」中以管理员身份安装 WSL 平台，完成后再获取发行版。",
    );
    pub(crate) const OUTDATED: Failure = Failure::new(
        "runtime",
        "library.runtime-update",
        "已检测到旧版 WSL。请在「安装实例」中以管理员身份更新 WSL 至 2.5.9 或更高版本，再获取发行版。",
    );
    pub(crate) const PROMPT: Failure = Failure::new(
        "runtime",
        "windows.wsl-bootstrap",
        "WSL 要求更新，未取得发行版列表。请在「安装实例」选择「更新 WSL 并重新查询」。已有安装任务请继续原任务。",
    );
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) const RESTART: Failure = Failure::new(
        "runtime",
        "library.restart",
        "WSL 平台正在等待 Windows 重启。保存工作并重启后，请用原账号重新打开「安装实例」。",
    );

    // The inbox prompt mentions --update and waits for a key. Never feed a
    // response or treat a regular "wsl.exe --install <Distro>" example as one.
    pub(crate) fn check_list_output(out: &str, err: &str) -> Result<()> {
        if [out, err].iter().any(|text| {
            let text = text.to_ascii_lowercase();
            text.contains("aka.ms/wslinstall")
                || text.contains("wsl.exe --update")
                || text.contains("按任意键安装适用于 linux 的 windows 子系统")
                || text.contains("press any key to install windows subsystem for linux")
        }) {
            return Err(PROMPT);
        }
        Ok(())
    }

    #[test]
    fn ltsc_bootstrap_prompt_is_not_an_empty_catalog_or_network_error() {
        let prompt = "适用于 Linux 的 Windows 子系统必须更新到最新版本才能继续。可通过运行 “wsl.exe --update” 进行更新。\r\r\n有关详细信息，请访问 https://aka.ms/wslinstall\r\n按任意键安装适用于 Linux 的 Windows 子系统。按 ESC 或 CTRL-C 取消。此提示将在 60 秒后超时。";
        for (stdout, stderr) in [(prompt, ""), ("", prompt)] {
            assert_eq!(
                crate::classify_version(1, stdout, stderr),
                Runtime::BootstrapPrompt
            );
            assert_eq!(
                check_list_output(stdout, stderr).unwrap_err().reason,
                PROMPT.reason
            );
        }
        assert!(
            check_list_output(
                "使用 wsl.exe --install <Distro> 安装。\n名称  显示名称\nDebian Debian GNU/Linux",
                ""
            )
            .is_ok()
        );
    }

    pub(crate) fn require_ready(runtime: Runtime, notify: impl FnOnce(Action)) -> Result<()> {
        let action = plan(runtime)?;
        notify(action);
        match action {
            Action::Reuse(_) => Ok(()),
            Action::Install => Err(MISSING),
            Action::Update(_) => Err(OUTDATED),
        }
    }

    #[test]
    fn only_compatible_runtimes_allow_discovery() {
        for (runtime, expected, reason) in [
            (
                Runtime::BootstrapPrompt,
                Some(Action::Install),
                Some(MISSING.reason),
            ),
            (
                Runtime::Installed([2, 5, 8]),
                Some(Action::Update([2, 5, 8])),
                Some(OUTDATED.reason),
            ),
            (Runtime::Unknown, None, Some(UNKNOWN.reason)),
            (
                Runtime::Installed(MINIMUM),
                Some(Action::Reuse(MINIMUM)),
                None,
            ),
            (
                Runtime::Installed([3, 0, 5]),
                Some(Action::Reuse([3, 0, 5])),
                None,
            ),
        ] {
            let mut seen = None;
            let result = require_ready(runtime, |a| seen = Some(a));
            assert_eq!(seen, expected);
            assert_eq!(result.err().map(|e| e.reason), reason);
        }
    }
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum Outcome {
        Ready([u32; 3]),
        Restart(Option<[u32; 3]>),
        UpdateRestart,
    }
    /// Also remember a failed upgrade of an outdated runtime discovered
    /// without a pre-existing checkpoint. Cancellation leaves the task intact.
    pub(crate) fn save_update_retry(
        pending: Option<wslctl_storage::RuntimeUpdate>,
        error: Failure,
    ) -> bool {
        error.code != 130 && (pending.is_some() || error.reason == UPDATE_FAILED.reason)
    }
    #[test]
    fn only_update_failures_create_an_update_checkpoint() {
        use wslctl_storage::RuntimeUpdate;
        assert!(save_update_retry(None, UPDATE_FAILED));
        for failure in [NATIVE_FAILED, DIGEST, UNKNOWN] {
            assert!(!save_update_retry(None, failure));
        }
        assert!(save_update_retry(Some(RuntimeUpdate::Required), BUSY));
        let cancel = update_result(0xc000013a, || panic!("must not probe")).unwrap_err();
        assert!(!save_update_retry(Some(RuntimeUpdate::Verify), cancel));
    }
    pub(crate) fn update_result(
        code: u32,
        probe: impl FnOnce() -> Result<Runtime>,
    ) -> Result<Outcome> {
        match code {
            3010 | 0x80070bc2 => Ok(Outcome::UpdateRestart),
            1618 | 0x80070652 => Err(BUSY),
            // The update console may be closed independently of the wizard.
            0xc000013a | 1223 | 0x800704c7 | 1602 | 0x80070642 => Err(Failure {
                stage: "runtime",
                reason: "windows.cancelled",
                message: "WSL 更新已取消，尚未查询发行版。请在原任务中重试。",
                code: 130,
            }),
            0 => match probe()? {
                Runtime::Installed(v) if v >= MINIMUM => Ok(Outcome::Ready(v)),
                _ => Err(UPDATE_FAILED),
            },
            _ => Err(UPDATE_FAILED),
        }
    }
    #[test]
    fn required_update_never_uses_an_old_compatible_version_after_failure() {
        assert_eq!(UPDATE_REQUIRED.reason, "library.update-required");
        for (code, reason) in [
            (1, UPDATE_FAILED.reason),
            (u32::MAX, UPDATE_FAILED.reason),
            (1618, BUSY.reason),
            (0x80070652, BUSY.reason),
        ] {
            assert_eq!(
                update_result(code, || panic!("must not probe"))
                    .unwrap_err()
                    .reason,
                reason
            );
        }
        for code in [3010, 0x80070bc2] {
            assert_eq!(
                update_result(code, || panic!("must not probe")).unwrap(),
                Outcome::UpdateRestart
            );
        }
        for code in [0xc000013a, 1223, 0x800704c7, 1602, 0x80070642] {
            let failure = update_result(code, || panic!("must not probe")).unwrap_err();
            assert_eq!((failure.reason, failure.code), ("windows.cancelled", 130));
        }
        for value in [
            Runtime::Installed([2, 5, 8]),
            Runtime::Unknown,
            Runtime::BootstrapPrompt,
        ] {
            assert!(update_result(0, || Ok(value)).is_err());
        }
        assert_eq!(
            update_result(0, || Ok(Runtime::Installed(MINIMUM))).unwrap(),
            Outcome::Ready(MINIMUM)
        );
    }

    /// Do not probe during a pending reboot or another install transaction.
    /// A successful process exit alone never authorizes Debian registration.
    pub(crate) fn native_result(
        code: u32,
        probe: impl FnOnce() -> Result<Runtime>,
    ) -> Result<Outcome> {
        match code {
            3010 | 0x80070bc2 => return Ok(Outcome::Restart(None)),
            1618 | 0x80070652 => return Err(BUSY),
            _ => (),
        }
        match plan(probe()?)? {
            Action::Reuse(v) => Ok(Outcome::Ready(v)),
            _ => Err(NATIVE_FAILED),
        }
    }

    #[test]
    fn native_write_is_rechecked_except_on_reboot_or_busy() {
        for code in [3010, 0x80070bc2] {
            assert_eq!(
                native_result(code, || panic!("unexpected probe")).unwrap(),
                Outcome::Restart(None)
            );
        }
        for code in [1618, 0x80070652] {
            assert_eq!(
                native_result(code, || panic!("unexpected probe"))
                    .unwrap_err()
                    .reason,
                BUSY.reason
            );
        }
        for code in [0, u32::MAX] {
            assert_eq!(
                native_result(code, || Ok(Runtime::BootstrapPrompt))
                    .unwrap_err()
                    .reason,
                NATIVE_FAILED.reason
            );
            assert_eq!(
                native_result(code, || Ok(Runtime::Unknown))
                    .unwrap_err()
                    .reason,
                UNKNOWN.reason
            );
            assert_eq!(
                native_result(code, || Ok(Runtime::Installed(MINIMUM))).unwrap(),
                Outcome::Ready(MINIMUM)
            );
        }
    }

    #[test]
    fn local_first_and_unknown_never_permits_replacement() {
        for v in [MINIMUM, [3, 0, 5], [4, 0, 0]] {
            assert_eq!(plan(Runtime::Installed(v)).unwrap(), Action::Reuse(v));
        }
        assert_eq!(
            plan(Runtime::Installed([2, 5, 8])).unwrap(),
            Action::Update([2, 5, 8])
        );
        assert_eq!(plan(Runtime::BootstrapPrompt).unwrap(), Action::Install);
        assert!(plan(Runtime::Unknown).is_err());
        assert!(plan(Runtime::Installed([0, 0, 0])).is_err());
    }
    #[test]
    fn explicit_sources_are_local_and_ephemeral() {
        for path in [
            r"\\host\x.msi",
            r"C:\..\x.msi",
            r"C:\temp\x.exe",
            r#"C:\a"b.msi"#,
            "file.msi",
        ] {
            assert!(Source::parse(path).is_err());
        }
        let local = Source::parse(r"D:\下载\WSL test.msi").unwrap();
        with_options(
            local.clone(),
            Some(Box::new(|_| Ok(Source::Github))),
            || {
                assert_eq!(selected(), local);
                assert_eq!(recover(NATIVE_FAILED).unwrap(), Source::Github);
            },
        );
        assert_eq!(selected(), Source::Native);
        assert!(recover(NATIVE_FAILED).is_err());
    }
}
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) use policy::*;
