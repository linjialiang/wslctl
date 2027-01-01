//! APT marks its status descriptor close-on-exec before launching dpkg.
//! Using stdout or stderr here would close a standard stream in scripts when
//! Dpkg::Use-Pty is off. Map a separate anonymous pipe only in the APT child.
use super::*;
use command_fds::{CommandFdExt, FdMapping};
use std::process::ExitStatus;

pub(super) const STATUS_FD: i32 = 3;

pub(super) struct Output {
    pub exit: ExitStatus,
    pub stderr: Vec<u8>,
    pub truncated: bool,
    pub progress: (AptStage, Option<String>, Evidence),
}

pub(super) fn apt_command(scope: &Scope, args: &[&str]) -> Result<Command> {
    let mut cmd = scope.cmd("/usr/bin/apt")?;
    cmd.arg("-o")
        .arg(format!("APT::Status-Fd={STATUS_FD}"))
        .args(["-o", "Acquire::Retries=2"])
        .args(args);
    Ok(cmd)
}

pub(super) fn run(mut cmd: Command, allowed: &[&str], index: bool) -> Result<Output> {
    let (status, writer) = io::pipe()?;
    cmd.fd_mappings(vec![FdMapping {
        parent_fd: writer.into(),
        child_fd: STATUS_FD,
    }])
    .map_err(io::Error::other)?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Command owns the parent's copy of the writer until it is dropped.
    drop(cmd);
    let mut stdout = child.stdout.take().expect("piped apt stdout");
    let stderr = child.stderr.take().expect("piped apt stderr");
    std::thread::scope(|scope| {
        // Discard human output, including any text resembling status records.
        let discard = scope.spawn(move || io::copy(&mut stdout, &mut io::sink()));
        let warnings = scope.spawn(move || bounded(stderr));
        let progress = progress_lines(status, allowed, index);
        let exit = child.wait()?;
        discard
            .join()
            .map_err(|_| io::Error::other(AptIssue::Local))??;
        let (stderr, truncated) = warnings
            .join()
            .map_err(|_| io::Error::other(AptIssue::Local))??;
        Ok(Output {
            exit,
            stderr,
            truncated,
            progress: progress?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::io::{FdFlags, fcntl_setfd};
    use std::{io::Write, sync::mpsc, time::Duration};

    const FIXTURE: &str = "WSLCTL_APT_TEST_FIXTURE";
    const ALLOWED: &[&str] = &["ca-certificates", "curl"];

    // Re-execute just this test in a child with disposable standard streams.
    // Never run apt, dpkg, a shell, or a real maintainer script.
    #[test]
    fn apt_fixture() {
        let Ok(mode) = std::env::var(FIXTURE) else {
            return;
        };
        let mut status = fs::OpenOptions::new()
            .write(true)
            .open("/proc/self/fd/3")
            .unwrap();
        assert_ne!(
            fs::read_link("/proc/self/fd/3").unwrap(),
            fs::read_link("/proc/self/fd/1").unwrap()
        );
        assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
        // Reproduce APT's StartDpkg close-on-exec behavior. In the legacy
        // case the status descriptor was stdout itself.
        if mode == "legacy" {
            fcntl_setfd(io::stdout(), FdFlags::CLOEXEC).unwrap();
        } else {
            fcntl_setfd(&status, FdFlags::CLOEXEC).unwrap();
        }
        let script = Command::new("/usr/bin/printf")
            .arg("pmerror:curl:amd64:1:private ordinary output\n")
            .status()
            .unwrap();
        if mode == "legacy" {
            std::process::exit(if script.success() { 0 } else { 100 });
        }
        assert!(script.success());
        writeln!(
            status,
            "pmstatus:apt:amd64:10:Unpacking apt (3.0.4) over (3.0.3)"
        )
        .unwrap();
        writeln!(
            status,
            "pmstatus:ca-certificates:amd64:20:Configuring ca-certificates"
        )
        .unwrap();
        if mode == "large" {
            io::stdout().write_all(&vec![b'x'; 256 * 1024]).unwrap();
            io::stderr().write_all(&vec![b'y'; 256 * 1024]).unwrap();
            status.write_all(&vec![b'z'; 256 * 1024]).unwrap();
            writeln!(status, "pmerror:curl:amd64:50:oversized continuation").unwrap();
            return;
        }
        writeln!(status, "pmerror:ca-certificates:amd64:30:installed ca-certificates package post-installation script subprocess returned error exit status 1").unwrap();
        writeln!(
            status,
            "pmerror:curl:amd64:40:pre-installation script returned error exit status 4"
        )
        .unwrap();
        eprintln!("debconf: DbDriver \"config\": /private/path is locked");
        eprintln!("dpkg: error processing package ca-certificates (--configure):");
        eprintln!(
            " installed ca-certificates package post-installation script subprocess returned error exit status 1"
        );
        eprintln!("dpkg: error processing package curl (--configure):");
        eprintln!(" pre-installation script returned error exit status 4");
        eprintln!("Error: Sub-process /usr/bin/dpkg returned an error code (1)");
        std::process::exit(100);
    }

    fn fixture(mode: &'static str) -> Output {
        let _guard = crate::TEST_FORK_BARRIER.write().unwrap();
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        let module = module_path!().split_once("::").unwrap().1;
        cmd.env_clear()
            .env(FIXTURE, mode)
            .arg("--exact")
            .arg(format!("{module}::apt_fixture"))
            .arg("--nocapture");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(run(cmd, ALLOWED, false)).unwrap());
        rx.recv_timeout(Duration::from_secs(10))
            .expect("APT pipes did not reach EOF")
            .unwrap()
    }

    #[test]
    fn status_pipe_preserves_script_stdout_and_drains_all_streams() {
        let scope = Scope::active(&Request::default());
        for args in [
            &["update"][..],
            &["install", "ca-certificates"],
            &["--no-download", "full-upgrade"],
        ] {
            let cmd = apt_command(&scope, args).unwrap();
            let opts: Vec<_> = cmd
                .get_args()
                .filter_map(|arg| arg.to_str())
                .filter(|arg| arg.starts_with("APT::Status-Fd="))
                .collect();
            assert_eq!(opts, ["APT::Status-Fd=3"]);
        }
        let legacy = fixture("legacy");
        assert_eq!(legacy.exit.code(), Some(100));
        let output = fixture("large");
        assert!(output.exit.success());
        assert_eq!(
            output.progress,
            (AptStage::Configure, None, Evidence::default())
        );
        assert!(output.truncated && output.stderr.len() <= 131073);
        assert!(
            Scope::check_output(output, &["full-upgrade"], ALLOWED, 10)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn upgrade_and_resume_retain_only_the_first_script_failure() {
        for (args, op) in [
            (["--no-download", "full-upgrade"], AptOperation::DistUpgrade),
            (["install", "ca-certificates"], AptOperation::Install),
        ] {
            let error = Scope::check_output(fixture("postinst"), &args, ALLOWED, 3021)
                .unwrap()
                .unwrap();
            assert_eq!(classify(&error), AptIssue::Configure);
            let info = failure().unwrap();
            assert!(info.valid());
            assert_eq!(info.operation, op);
            assert_eq!(info.phase, Some(AptPhase::Apply));
            assert_eq!(info.stage, AptStage::PackageError);
            assert_eq!(info.failed_package.as_deref(), Some("ca-certificates"));
            assert_eq!(info.cause, Some(AptCause::PostInstall));
            assert_eq!(info.script_failure, Some(AptScriptFailure::Debconf));
            assert_eq!(
                (info.exit_code, info.dpkg_exit_code, info.script_exit_code),
                (Some(100), Some(1), Some(1))
            );
            assert!(!serde_json::to_string(&info).unwrap().contains("private"));
            assert!(!info.summary().contains("private"));
        }
    }
}
