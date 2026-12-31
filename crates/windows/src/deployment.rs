#[cfg(any(test, all(windows, target_arch = "x86_64")))]
use crate::runtime::Outcome;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
use wslctl_storage::{Phase, RuntimeUpdate, Task};
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod debian;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod distributions;
#[derive(Debug, Clone, Copy)]
pub struct Failure {
    pub stage: &'static str,
    pub reason: &'static str,
    pub message: &'static str,
    pub code: u8,
}
pub type Result<T> = std::result::Result<T, Failure>;
impl Failure {
    pub const fn new(stage: &'static str, reason: &'static str, message: &'static str) -> Self {
        Self {
            stage,
            reason,
            message,
            code: 1,
        }
    }
}
pub fn decode(bytes: &[u8]) -> String {
    let le = bytes.starts_with(&[255, 254]) || bytes.chunks_exact(2).take(80).any(|s| s[1] == 0);
    let text = if le {
        let body = bytes.strip_prefix(&[255, 254]).unwrap_or(bytes);
        String::from_utf16_lossy(
            &body
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes)).into_owned()
    };
    text.replace("\r\r\n", "\n").replace("\r\n", "\n")
}
pub fn validate_location(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == b":\\"
        && path[3..].split('\\').all(|part| {
            let key = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['<', '>', ':', '"', '/', '|', '?', '*'])
                && !part.chars().any(char::is_control)
                && !matches!(
                    key.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !(key.starts_with("COM") || key.starts_with("LPT"))
                    .then_some(&key)
                    .is_some_and(|k| {
                        k.chars().count() == 4
                            && k.ends_with([
                                '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
                            ])
                    })
        })
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub enum DistributionChoice {
    Select(usize),
    Refresh,
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod flow {
    use super::*;
    use std::time::Duration;

    /// WSL may leave a descendant holding stdout or stderr after the client
    /// exits. Never let that extend a probe deadline or hang a completed job.
    pub(crate) fn output_grace(seconds: u64, elapsed: Duration) -> Duration {
        let cap = Duration::from_secs(5);
        if seconds == 0 {
            cap
        } else {
            Duration::from_secs(seconds)
                .saturating_sub(elapsed)
                .min(cap)
        }
    }

    pub(crate) fn status_only(program: &str, args: &[&str]) -> bool {
        program == "wsl.exe"
            && (matches!(
                args,
                ["--install", "--no-distribution"]
                    | ["--import-in-place", _, _]
                    | [
                        "--install",
                        "--from-file",
                        _,
                        "--name",
                        _,
                        "--location",
                        _,
                        "--version",
                        "2",
                        "--no-launch"
                    ]
            ) || matches!(args, ["--install", "-d", name, "--name", _, "--location", _, "--version", "2", "--no-launch"] if crate::library::official_name(name)))
    }

    pub fn cli_choice(names: &[String], selected: Option<&str>) -> Result<DistributionChoice> {
        let wanted = selected.unwrap_or("Debian");
        names
            .iter()
            .position(|name| name == wanted)
            .map(DistributionChoice::Select)
            .ok_or(debian::UNAVAILABLE)
    }

    pub trait Host {
        fn boot(&self) -> u64;
        fn save(&mut self, task: &Task) -> Result<()>;
        fn vacant(&mut self, task: &Task) -> Result<()>;
        fn features(&mut self) -> Result<bool>;
        fn runtime_matches(&mut self, v: [u32; 3]) -> Result<bool>;
        fn runtime(&mut self) -> Result<Outcome>;
        fn post_boot(&mut self, update: RuntimeUpdate) -> Result<Outcome>;
        fn online_distributions(&mut self) -> Result<Vec<String>>;
        fn choose(&mut self, names: &[String], task: &Task) -> Result<DistributionChoice>;
        fn install_debian(&mut self, task: &Task) -> Result<String>;
        fn verify(&mut self, task: &Task) -> Result<debian::DebianInfo>;
        fn account_available(&mut self, task: &Task, user: &str) -> Result<()>;
    }

    fn reboot(host: &mut impl Host, t: &mut Task) -> Result<()> {
        if !crate::ticket::awaiting_restart(t, host.boot()) {
            t.reboot_boot_time = Some(host.boot());
            t.runtime_update.get_or_insert(RuntimeUpdate::Required);
            host.save(t)?;
        }
        Err(Failure {
            stage: if t.phase == Phase::Features {
                "features"
            } else {
                "runtime"
            },
            reason: "windows.reboot",
            message: "请重启 Windows，再以原账号运行 resume --yes",
            code: 3,
        })
    }

    pub fn deploy(h: &mut impl Host, t: &mut Task) -> Result<()> {
        if t.registration.is_none() {
            h.vacant(t)?;
            if t.reboot_boot_time
                .is_some_and(|old| crate::ticket::same_boot(old, h.boot()))
            {
                return reboot(h, t);
            }
            if t.reboot_boot_time.is_some() {
                t.runtime_update.get_or_insert(RuntimeUpdate::Required);
            }
            if t.phase == Phase::Features && t.runtime_update.is_none() {
                h.save(t)?;
            }
            // Recheck prerequisites without rewinding the saved phase.
            if h.features()? {
                t.phase = Phase::Features;
                t.runtime_update = Some(RuntimeUpdate::Required);
                return reboot(h, t);
            }
            // Check this *before* runtime_matches. The inbox WSL stub can
            // request interactive installation even on read-only commands.
            let result = match (t.runtime_update, t.runtime) {
                (Some(update), _) => {
                    t.phase = Phase::Runtime;
                    h.post_boot(update)
                }
                (None, Some(v))
                    if matches!(t.phase, Phase::Import | Phase::Runtime)
                        && h.runtime_matches(v)? =>
                {
                    Ok(Outcome::Ready(v))
                }
                _ => {
                    t.phase = Phase::Runtime;
                    t.runtime = None;
                    h.save(t)?;
                    h.runtime()
                }
            };
            match result {
                Ok(Outcome::Ready(v)) => {
                    t.runtime = Some(v);
                    t.runtime_update = None;
                    t.reboot_boot_time = None;
                }
                Ok(Outcome::Restart(msi)) => {
                    t.runtime_update = Some(RuntimeUpdate::Required);
                    t.runtime = msi;
                    return reboot(h, t);
                }
                Ok(Outcome::UpdateRestart) => {
                    t.runtime_update = Some(RuntimeUpdate::Verify);
                    t.runtime = None;
                    return reboot(h, t);
                }
                Err(e) => {
                    if crate::runtime::save_update_retry(t.runtime_update, e) {
                        t.runtime_update = Some(RuntimeUpdate::Retry);
                        h.save(t)?;
                    }
                    return Err(e);
                }
            }
            t.phase = Phase::Import;
            h.save(t)?;
            h.vacant(t)?;
            // Never use a saved name as evidence of current availability.
            loop {
                let names = match h.online_distributions() {
                    Err(e) if e.reason == crate::runtime::PROMPT.reason => {
                        // A seemingly compatible runtime can still request an
                        // interactive update in the online catalog command.
                        t.phase = Phase::Runtime;
                        t.runtime_update = Some(RuntimeUpdate::Required);
                        h.save(t)?;
                        return Err(e);
                    }
                    result => result?,
                };
                let DistributionChoice::Select(index) = h.choose(&names, t)? else {
                    continue;
                };
                let selected = names
                    .get(index)
                    .filter(|n| wslctl_storage::valid_distribution(n))
                    .ok_or(debian::CHOICE)?;
                t.distribution = Some(selected.clone());
                h.save(t)?;
                break;
            }
            h.vacant(t)?;
            t.registration = Some(h.install_debian(t)?);
            // Save the GUID before the first guest command or pause. A failed
            // OS probe must never cause the installer to register Debian twice.
            t.phase = Phase::Inspect;
            h.save(t)?;
        }
        let os = h.verify(t)?;
        if t.phase == Phase::Inspect {
            t.codename = Some(os.codename);
            t.version_id = Some(os.version_id);
            t.phase = Phase::Verify;
            h.save(t)?;
        }
        if t.base_user.is_some() && t.codename.as_deref() != Some("trixie") && !t.release_confirmed
        {
            return Err(Failure::new(
                "verify",
                "windows.release-confirm",
                "检测到其他 Debian 版本，请到修复与续装核对版本和代号后确认继续。",
            ));
        }
        if t.guest_step.is_none()
            && let Some(user) = t.base_user.as_deref()
        {
            h.account_available(t, user)?;
        }
        t.phase = Phase::Complete;
        Ok(())
    }
}
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) use flow::*;

#[cfg(test)]
mod tests {
    use super::*;
    use wslctl_storage::Target;
    #[test]
    fn updates_have_fixed_console_commands_and_never_use_null_handles() {
        use crate::runtime::UpdateCommand;
        for (command, args, stage) in [
            (
                UpdateCommand::Native,
                vec!["--update"],
                "执行 wsl.exe --update 更新平台",
            ),
            (
                UpdateCommand::Web,
                vec!["--update", "--web-download"],
                "通过 Web 下载更新 WSL",
            ),
        ] {
            assert_eq!(command.stage(), stage);
            let mut parts = command.command_line().split_ascii_whitespace();
            assert_eq!(parts.next(), Some("wsl.exe"));
            assert!(parts.eq(args.iter().copied()));
            assert!(!status_only("wsl.exe", &args));
        }
    }
    #[test]
    fn a_descendant_cannot_delay_registration_or_extend_probe_timeout() {
        use std::time::Duration;
        let target = Target {
            distro: "dev".into(),
            location: r"D:\dev".into(),
        };
        let args = debian::install_args(&target, "Debian-13");
        assert!(status_only("wsl.exe", &args));
        assert!(status_only("wsl.exe", &["--install", "--no-distribution"]));
        assert!(!status_only("wsl.exe", &["--install"]));
        assert!(!status_only("wsl.exe", &["--version"]));
        assert!(!status_only(
            "wsl.exe",
            &["--exec", "/bin/cat", "/etc/os-release"]
        ));
        assert!(!status_only("dism.exe", &args));
        assert_eq!(
            output_grace(0, Duration::from_secs(500)),
            Duration::from_secs(5)
        );
        assert_eq!(
            output_grace(90, Duration::from_secs(10)),
            Duration::from_secs(5)
        );
        assert_eq!(
            output_grace(30, Duration::from_secs(29)),
            Duration::from_secs(1)
        );
        assert_eq!(output_grace(30, Duration::from_secs(31)), Duration::ZERO);
    }
    #[test]
    fn output() {
        let bytes = "WSL 版本： 3.0.5.0\r\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(decode(&bytes), "WSL 版本： 3.0.5.0\n");
        assert_eq!(decode(b"abc\r\r\n"), "abc\n");
    }
    #[test]
    fn paths() {
        for p in [
            r"C:\",
            r"C:\tmp\..\x",
            r"C:\a\CON.txt",
            r"\\server\d",
            r"C:\a:b",
            r"C:\foo.",
            r"C:\COM1",
        ] {
            assert!(!validate_location(p), "{p}")
        }
        assert!(validate_location(r"D:\虚拟 机\debian"));
    }
    #[derive(Default)]
    struct Mock {
        boot: u64,
        restart: bool,
        runtime_restart: bool,
        update_restart: bool,
        update_fail: bool,
        updates: Vec<RuntimeUpdate>,
        probes: u8,
        conflict: bool,
        fail_verify: bool,
        signature_error: bool,
        install_error: bool,
        failed_checkpoint: bool,
        imports: u8,
        queries: u8,
        list_failure: Option<Failure>,
        refresh: bool,
        other_release: bool,
        account_conflict: bool,
        saves: Vec<Task>,
    }
    impl Host for Mock {
        fn boot(&self) -> u64 {
            self.boot
        }
        fn save(&mut self, t: &Task) -> Result<()> {
            if t.phase == Phase::Inspect && self.failed_checkpoint {
                return Err(Failure::new("state", "state.write", ""));
            }
            self.saves.push(t.clone());
            Ok(())
        }
        fn vacant(&mut self, _: &Task) -> Result<()> {
            if self.conflict {
                Err(Failure::new("host", "conflict", ""))
            } else {
                Ok(())
            }
        }
        fn features(&mut self) -> Result<bool> {
            Ok(std::mem::take(&mut self.restart))
        }
        fn runtime_matches(&mut self, v: [u32; 3]) -> Result<bool> {
            self.probes += 1;
            Ok(v == [3, 0, 5])
        }
        fn post_boot(&mut self, update: RuntimeUpdate) -> Result<Outcome> {
            self.updates.push(update);
            if self.update_fail {
                return Err(crate::runtime::UPDATE_FAILED);
            }
            Ok(if std::mem::take(&mut self.update_restart) {
                Outcome::UpdateRestart
            } else {
                Outcome::Ready([3, 0, 5])
            })
        }
        fn runtime(&mut self) -> Result<Outcome> {
            if self.signature_error {
                return Err(Failure::new("runtime", "signature", ""));
            }
            Ok(if std::mem::take(&mut self.runtime_restart) {
                Outcome::Restart(Some([3, 0, 5]))
            } else {
                Outcome::Ready([3, 0, 5])
            })
        }
        fn online_distributions(&mut self) -> Result<Vec<String>> {
            self.queries += 1;
            if let Some(err) = self.list_failure {
                return Err(err);
            }
            Ok(vec!["Debian".into(), "Debian-13".into()])
        }
        fn choose(&mut self, names: &[String], task: &Task) -> Result<DistributionChoice> {
            if std::mem::take(&mut self.refresh) {
                return Ok(DistributionChoice::Refresh);
            }
            cli_choice(names, task.distribution.as_deref())
        }
        fn install_debian(&mut self, _: &Task) -> Result<String> {
            self.imports += 1;
            if self.install_error {
                return Err(Failure::new("import", "windows.install-debian", ""));
            }
            Ok("id".into())
        }
        fn verify(&mut self, _: &Task) -> Result<debian::DebianInfo> {
            if self.fail_verify {
                Err(Failure::new("verify", "mismatch", ""))
            } else {
                Ok(debian::DebianInfo {
                    version_id: if self.other_release { "12" } else { "13" }.into(),
                    codename: if self.other_release {
                        "bookworm"
                    } else {
                        "trixie"
                    }
                    .into(),
                })
            }
        }
        fn account_available(&mut self, _: &Task, _: &str) -> Result<()> {
            if self.account_conflict {
                Err(Failure::new("guest", "account.taken", ""))
            } else {
                Ok(())
            }
        }
    }
    fn task() -> Task {
        Task::new(
            Target {
                distro: "Test".into(),
                location: r"D:\Test".into(),
            },
            "owner".into(),
        )
    }
    #[test]
    fn compatible_runtime_after_reboot_requires_a_successful_update_before_catalog() {
        let mut h = Mock {
            runtime_restart: true,
            update_fail: true,
            ..Default::default()
        };
        let mut t = task();
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        assert_eq!(t.runtime, Some([3, 0, 5]));
        h.boot = 100;
        assert_eq!(
            deploy(&mut h, &mut t).unwrap_err().reason,
            "windows.wsl-update"
        );
        assert_eq!(h.updates, [RuntimeUpdate::Required]);
        assert_eq!((h.probes, h.queries, h.imports), (0, 0, 0));
        let mut t = h.saves.last().unwrap().clone();
        t.validate("owner").unwrap();
        assert_eq!(t.runtime_update, Some(RuntimeUpdate::Retry));
        h.update_fail = false;
        deploy(&mut h, &mut t).unwrap();
        assert_eq!(h.updates, [RuntimeUpdate::Required, RuntimeUpdate::Retry]);
        assert_eq!((h.probes, h.queries, h.imports), (0, 1, 1));
        assert_eq!((t.reboot_boot_time, t.runtime_update), (None, None));
    }
    #[test]
    fn update_requested_restart_verifies_only_and_does_not_loop() {
        let mut h = Mock {
            restart: true,
            update_restart: true,
            ..Default::default()
        };
        let mut t = task();
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        h.boot = 100;
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        assert_eq!(h.updates, [RuntimeUpdate::Required]);
        assert_eq!(h.queries, 0);
        h.boot = 200;
        let mut t = h.saves.last().unwrap().clone();
        t.validate("owner").unwrap();
        deploy(&mut h, &mut t).unwrap();
        assert_eq!(h.updates, [RuntimeUpdate::Required, RuntimeUpdate::Verify]);
        assert_eq!((h.queries, h.imports), (1, 1));
    }
    #[test]
    fn update_prompt_during_catalog_requires_update_before_the_next_query() {
        let mut h = Mock {
            list_failure: Some(crate::runtime::PROMPT),
            ..Default::default()
        };
        let mut t = task();
        assert_eq!(
            deploy(&mut h, &mut t).unwrap_err().reason,
            crate::runtime::PROMPT.reason
        );
        assert_eq!((h.queries, h.imports), (1, 0));
        let mut saved = h.saves.last().unwrap().clone();
        saved.validate("owner").unwrap();
        assert_eq!(saved.phase, Phase::Runtime);
        assert_eq!(saved.runtime_update, Some(RuntimeUpdate::Required));
        assert_eq!(saved.reboot_boot_time, None);
        h.list_failure = None;
        deploy(&mut h, &mut saved).unwrap();
        assert_eq!(h.updates, [RuntimeUpdate::Required]);
        assert_eq!((h.probes, h.queries, h.imports), (0, 2, 1));
    }
    #[test]
    fn online_failure_never_dispatches_even_on_resume() {
        let mut t = task();
        t.distribution = Some("Debian-13".into());
        let mut h = Mock::default();
        for e in [
            debian::TIMEOUT,
            debian::FAILED,
            debian::INVALID,
            debian::EMPTY,
            debian::CHOICE,
        ] {
            h.list_failure = Some(e);
            assert_eq!(deploy(&mut h, &mut t).unwrap_err().reason, e.reason);
            assert_eq!(h.imports, 0);
            assert_eq!(h.saves.last().unwrap().phase, Phase::Import);
        }
        h.list_failure = None;
        t.distribution = Some("Debian-99".into());
        assert_eq!(
            deploy(&mut h, &mut t).unwrap_err().reason,
            debian::UNAVAILABLE.reason
        );
        assert_eq!(h.imports, 0);
        t.distribution = Some("Debian-13".into());
        h.refresh = true;
        deploy(&mut h, &mut t).unwrap();
        assert_eq!((h.queries, h.imports), (8, 1));
        assert_eq!(
            h.saves
                .iter()
                .rev()
                .find(|t| t.phase == Phase::Import)
                .unwrap()
                .distribution
                .as_deref(),
            Some("Debian-13")
        );
    }
    #[test]
    fn resume_and_verify_once() {
        let mut h = Mock {
            restart: true,
            fail_verify: true,
            ..Default::default()
        };
        let mut t = task();
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().code, 3);
        assert_eq!(h.imports, 0);
        h.boot = 50;
        assert!(deploy(&mut h, &mut t).is_err());
        assert_eq!(t.phase, Phase::Inspect);
        assert!(t.codename.is_none() && t.version_id.is_none());
        let stage = h.saves.last().unwrap();
        assert_eq!(stage.registration.as_deref(), Some("id"));
        stage.validate("owner").unwrap();
        let mut t = stage.clone();
        h.fail_verify = false;
        h.list_failure = Some(debian::TIMEOUT);
        h.account_conflict = true; // Import-only plans never provision an account.
        deploy(&mut h, &mut t).unwrap();
        assert_eq!(h.imports, 1);
        assert_eq!(t.phase, Phase::Complete);
        assert_eq!(t.version_id.as_deref(), Some("13"));
        assert_eq!(t.codename.as_deref(), Some("trixie"));
    }
    #[test]
    fn other_release_waits_for_confirmation_without_registering_twice() {
        let mut h = Mock {
            other_release: true,
            ..Default::default()
        };
        let mut t = task();
        t.base_user = Some("dev".into());
        assert_eq!(
            deploy(&mut h, &mut t).unwrap_err().reason,
            "windows.release-confirm"
        );
        let mut saved = h.saves.last().unwrap().clone();
        assert_eq!(saved.phase, Phase::Verify);
        saved.release_confirmed = true;
        deploy(&mut h, &mut saved).unwrap();
        assert_eq!(h.imports, 1);
    }
    #[test]
    fn name_conflict_keeps_verified_registration_and_does_not_rerun_install() {
        let mut h = Mock {
            account_conflict: true,
            ..Default::default()
        };
        let mut t = task();
        t.base_user = Some("taken".to_owned());
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().reason, "account.taken");
        let saved = h.saves.last().unwrap();
        assert_eq!(saved.phase, Phase::Verify);
        assert!(saved.guest_step.is_none());
        let mut retry = saved.revised(None, Some("dev")).unwrap();
        h.account_conflict = false;
        deploy(&mut h, &mut retry).unwrap();
        assert_eq!(h.imports, 1);
        assert_eq!(retry.phase, Phase::Complete);
    }
    #[test]
    fn native_install_never_retries_or_claims_a_registration_after_a_failed_checkpoint() {
        let mut h = Mock {
            install_error: true,
            ..Default::default()
        };
        let mut t = task();
        assert_eq!(
            deploy(&mut h, &mut t).unwrap_err().reason,
            "windows.install-debian"
        );
        assert_eq!(h.imports, 1);
        assert_eq!(h.saves.last().unwrap().phase, Phase::Import);
        // Only a new explicit dispatch on an empty target can retry.
        h.install_error = false;
        h.failed_checkpoint = true;
        assert_eq!(deploy(&mut h, &mut t).unwrap_err().reason, "state.write");
        assert_eq!(h.imports, 2);
        let mut saved = h.saves.last().unwrap().clone();
        assert!(saved.registration.is_none());
        h.conflict = true;
        assert!(deploy(&mut h, &mut saved).is_err());
        assert_eq!(h.imports, 2);
    }
    #[test]
    fn msi_reboot_requires_a_new_boot() {
        let mut h = Mock {
            runtime_restart: true,
            ..Default::default()
        };
        let mut t = task();
        let reason = deploy(&mut h, &mut t).unwrap_err();
        assert_eq!((reason.code, reason.stage), (3, "runtime"));
        assert_eq!(h.imports, 0);
        h.boot = 99;
        deploy(&mut h, &mut t).unwrap();
        assert_eq!(h.imports, 1);
    }
    #[test]
    fn resume_import_rechecks_runtime_without_network_when_matching() {
        let mut h = Mock {
            signature_error: true,
            ..Default::default()
        };
        let mut t = task();
        t.phase = Phase::Import;
        t.runtime = Some([3, 0, 4]);
        assert!(deploy(&mut h, &mut t).is_err());
        assert_eq!(h.imports, 0);
        t.phase = Phase::Import;
        t.runtime = Some([3, 0, 5]);
        deploy(&mut h, &mut t).unwrap();
        assert_eq!(h.imports, 1);
    }
    #[test]
    fn blockers() {
        for mut h in [
            Mock {
                conflict: true,
                ..Default::default()
            },
            Mock {
                signature_error: true,
                ..Default::default()
            },
        ] {
            assert!(deploy(&mut h, &mut task()).is_err());
            assert_eq!(h.imports, 0);
        }
    }
}
