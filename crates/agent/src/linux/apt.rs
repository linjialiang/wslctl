use super::*;
use wslctl_engine::AptSource;
use wslctl_protocol::{
    APT_CHECK, AptCause, AptFrontend, AptIssue, AptOperation, AptPhase, AptResult,
    AptScriptFailure, AptStage,
};
thread_local! {
    static FAILURE:std::cell::RefCell<Option<AptResult>>=const{std::cell::RefCell::new(None)};
}
pub(super) fn failure() -> Option<AptResult> {
    FAILURE.take()
}

/// Existing account management also serves non-Debian apt-get guests. Keep
/// their repositories intact and collect only the two approved SSH packages.
pub(super) fn ssh_job(args: &[&str], proxy: Option<&str>) -> Result<()> {
    const SSH: &[&str] = &["openssh-server", "iproute2"];
    let index = args == ["update"];
    check_routes()?;
    let mut cmd = command("root", &["apt-get"]);
    cmd.args(wslctl_protocol::APT_ARGS)
        .args(wslctl_protocol::apt_proxy_args(proxy).map_err(io::Error::other)?)
        .arg("-o")
        .arg(format!("APT::Status-Fd={}", process::STATUS_FD))
        .args(args);
    if !index {
        package_event("apt-install", SSH);
    }
    let started = std::time::Instant::now();
    let output = process::run(cmd, SSH, index)?;
    let outcome = Scope::check_output(output, args, SSH, started.elapsed().as_millis() as u64);
    FAILURE.with_borrow_mut(|last| {
        if let Some(r) = last {
            r.frontend = AptFrontend::AptGet;
            r.script_failure = None;
            r.retries_allowed = 0;
        }
    });
    require(outcome?.is_none())
}

fn candidate_failure(p: &str) {
    // A missing candidate has no apt process exit. Preserve the confirmed
    // name in the typed receipt independently of any progress messages.
    FAILURE.replace(Some(AptResult {
        frontend: AptFrontend::AptCache,
        operation: AptOperation::Policy,
        phase: Some(AptPhase::Query),
        stage: AptStage::Start,
        failed_package: Some(p.to_owned()),
        exit_code: None,
        dpkg_exit_code: None,
        cause: None,
        script_exit_code: None,
        script_failure: None,
        elapsed_ms: 0,
        retries_allowed: 0,
        output_truncated: false,
    }));
    package_event("apt-error", &[p]);
}

fn operation(args: &[&str]) -> AptOperation {
    if args.contains(&"update") {
        AptOperation::Update
    } else if args.contains(&"full-upgrade") {
        AptOperation::DistUpgrade
    } else if args == APT_CHECK {
        AptOperation::Check
    } else {
        AptOperation::Install
    }
}
fn phase(op: AptOperation, args: &[&str]) -> AptPhase {
    if args.contains(&"--simulate") {
        return AptPhase::Simulate;
    }
    if args.contains(&"--download-only") || op == AptOperation::Update {
        return AptPhase::Download;
    }
    AptPhase::Apply
}

// Restrict evidence to the first package error. A later script may concern
// an entirely different package. Never return a raw line or filename.
#[derive(Default, Debug, PartialEq, Eq)]
struct Evidence {
    cause: Option<AptCause>,
    script_exit: Option<u8>,
}
fn evidence(text: &str) -> Evidence {
    for line in text.lines() {
        let cause = if line.contains("end of file on stdin at conffile prompt")
            || line.contains("end of file on stdin at configuration file prompt")
        {
            AptCause::ConfigurationPrompt
        } else if line.contains("post-installation script") {
            AptCause::PostInstall
        } else if line.contains("pre-installation script") {
            AptCause::PreInstall
        } else if line.contains("pre-removal script") {
            AptCause::PreRemove
        } else if line.contains("post-removal script") {
            AptCause::PostRemove
        } else if line.contains("triggers looping")
            || line.contains("triggers cycle")
            || line.contains("trigger processing")
        {
            AptCause::Trigger
        } else {
            continue;
        };
        let script_exit = line
            .split_once("returned error exit status ")
            .and_then(|(_, s)| s.split_ascii_whitespace().next()?.parse::<u8>().ok())
            .filter(|n| *n > 0);
        return Evidence {
            cause: Some(cause),
            script_exit: cause.script().then_some(script_exit).flatten(),
        };
    }
    Evidence::default()
}

// Only the diagnostic immediately before the first dpkg error is eligible.
// A later error, a warning, or a message about a different package is not
// evidence about this script. Raw text stays inside the guest process.
fn script_evidence(
    stderr: &str,
    failed: Option<&str>,
    details: &mut Evidence,
    truncated: bool,
    phase: AptPhase,
) -> Option<AptScriptFailure> {
    let Some((before, block)) = stderr.split_once("dpkg: error processing package ") else {
        if details.cause.is_none() {
            *details = evidence(stderr);
        }
        return None;
    };
    if !before.is_empty() && !before.ends_with('\n') {
        return None;
    }
    let mut lines = block.lines();
    let pkg = lines
        .next()?
        .split_ascii_whitespace()
        .next()?
        .split(':')
        .next()?;
    if failed.is_some_and(|name| name != pkg) {
        return None;
    }
    let first = evidence(lines.next()?);
    if details.cause.is_none() {
        *details = first;
    } else if details.cause != first.cause
        || matches!((details.script_exit, first.script_exit), (Some(a), Some(b)) if a != b)
    {
        return None;
    }
    let cause = details.cause?;
    if truncated || phase != AptPhase::Apply || failed.is_none() || !cause.script() {
        return None;
    }
    let line = before.lines().next_back()?.trim();
    let (program, message) = line.split_once(':')?;
    let program = program.rsplit('/').next()?;
    let cert = pkg == "ca-certificates" && program == "update-ca-certificates";
    let debconf = matches!(program, "debconf" | "confmodule" | "dpkg-preconfigure");
    let suffix = match cause {
        AptCause::PostInstall | AptCause::Trigger => ".postinst",
        AptCause::PreInstall => ".preinst",
        AptCause::PostRemove => ".postrm",
        AptCause::PreRemove => ".prerm",
        _ => return None,
    };
    let script = program.strip_suffix(suffix) == Some(pkg);
    let msg = message.trim().to_ascii_lowercase();
    if msg.starts_with("warning:") || msg.starts_with("warning ") {
        return None;
    }
    if (cert || debconf || script || matches!(program, "echo" | "printf" | "dpkg"))
        && (msg.ends_with("bad file descriptor") || msg.ends_with("i/o error"))
        && (msg.contains("stdout")
            || msg.contains("standard output")
            || msg.contains("echo: ")
            || msg.contains("printf: ")
            || matches!(program, "echo" | "printf") && msg.starts_with("write error:"))
    {
        return Some(AptScriptFailure::Stdout);
    }
    if debconf
        && (msg.starts_with("error:")
            || msg.starts_with("fatal:")
            || msg.starts_with("dbdriver ")
                && (msg.contains("is locked") || msg.contains("failed")))
    {
        return Some(AptScriptFailure::Debconf);
    }
    if cert
        && (msg.starts_with("error:")
            || msg.starts_with("failed ")
            || msg.contains(": cannot create ")
            || msg.ends_with("permission denied")
            || msg.ends_with("read-only file system"))
    {
        return Some(AptScriptFailure::CertificateUpdate);
    }
    None
}
fn removal_required(text: &str) -> bool {
    let mut found = false;
    for line in text
        .lines()
        .filter_map(|l| l.strip_prefix("E: ").or_else(|| l.strip_prefix("Error: ")))
    {
        if line.trim() != "Packages need to be removed but remove is disabled." {
            return false;
        }
        found = true;
    }
    found
}
fn dpkg_code(output: &str) -> Option<u8> {
    output.lines().rev().find_map(|l| {
        let (_, code) = l.split_once("/dpkg returned an error code (")?;
        code.trim().strip_suffix(')')?.parse().ok()
    })
}
// Preserve both summary and cause, while draining the pipe even on huge errors.
fn bounded(mut input: impl Read) -> Result<(Vec<u8>, bool)> {
    const N: usize = 64 * 1024;
    let mut bytes = Vec::new();
    input.by_ref().take(N as u64).read_to_end(&mut bytes)?;
    let mut tail = Vec::new();
    let mut buf = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > N {
            truncated = true;
            tail.drain(..tail.len() - N);
        }
    }
    if truncated {
        bytes.push(b'\n');
    }
    bytes.extend(tail);
    Ok((bytes, truncated))
}
use std::io::{BufRead, BufReader, Read};
mod optional;
mod policy;
mod process;
pub(super) use optional::{optional, upgrade};
mod sources;
mod transaction;
use policy::Scope;
pub(super) use policy::{prepare, resume};

// Keep APT output local. It can contain proxy credentials and private mirror URLs.
fn classify(stderr: &str) -> AptIssue {
    let text = stderr.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|s| text.contains(s));
    if has(&[
        "hash sum mismatch",
        "signature",
        "no_pubkey",
        "not signed",
        "not authenticated",
        "cannot be authenticated",
        "unauthenticated",
        "certificate verification",
        "certificate verify",
        "unexpected size",
        "clearsigned file",
        "is expired",
        "not valid yet",
        "invalid since",
        "weak security",
        "provides only weak security",
        "does not have a valid signature",
        "invalid signature",
        "signed-by",
        "signature verification failed",
    ]) {
        AptIssue::Integrity
    } else if has(&[
        "could not get lock",
        "unable to acquire",
        "unable to lock",
        "lock is held by",
    ]) {
        AptIssue::Lock
    } else if has(&[
        "no space left",
        "not enough free space",
        "disk quota exceeded",
        "insufficient space",
    ]) {
        AptIssue::Disk
    } else if has(&["dpkg was interrupted", "dpkg --configure -a"]) {
        AptIssue::Interrupted
    } else if has(&[
        "unmet dependencies",
        "held broken packages",
        "dependency problems",
        "dependencies prevent",
        "unsatisfied dependencies",
        "unable to correct problems",
    ]) {
        AptIssue::Dependency
    } else if has(&[
        "post-installation script",
        "pre-installation script",
        "dpkg: error processing",
        "sub-process /usr/bin/dpkg",
        "pmerror:",
    ]) {
        AptIssue::Configure
    } else if removal_required(stderr) {
        AptIssue::RemovalRequired
    } else if has(&["timed out", "timeout was reached", "timeout exceeded"]) {
        AptIssue::Timeout
    } else if has(&[
        "resolving ",
        "resolve host",
        "could not connect",
        "unable to connect",
        "connection failed",
        "connection timed out",
        "network is unreachable",
        "connection refused",
        "connection reset",
        "proxy authentication",
        "temporary failure in name resolution",
    ]) {
        AptIssue::Network
    } else if has(&[
        "release file",
        "malformed entry",
        "conflicting values",
        "sources.list",
        "failed to fetch",
        "unable to locate package",
        "has no installation candidate",
        "404  not found",
        "failed to download",
    ]) {
        AptIssue::Mirror
    } else {
        AptIssue::Unknown
    }
}

// Only fixed status identifiers leave the guest. Ignore translated strings, repository
// names, versions and package names absent from the embedded catalog.
fn status(line: &str, allowed: &[&str]) -> Option<(&'static str, Option<String>)> {
    let line = line.trim_end();
    if line.starts_with("dlstatus:") {
        return Some(("apt-fetch", None));
    }
    let failure = line.starts_with("pmerror:");
    let status = line
        .strip_prefix("pmstatus:")
        .or_else(|| line.strip_prefix("pmerror:"))?;
    let (pkg, rest) = status.split_once(':')?;
    let kind = if failure {
        "apt-error"
    } else if rest.contains(":Unpacking ") {
        "apt-unpack"
    } else if rest.contains(":Configuring ") || rest.contains(":Setting up ") {
        "apt-configure"
    } else {
        return None;
    };
    let pkg = allowed.contains(&pkg).then(|| format!("pkg-{pkg}"));
    Some((kind, pkg))
}

fn failed_package<'a>(stderr: &str, allowed: &[&'a str]) -> Option<&'a str> {
    let name = stderr.lines().find_map(|line| {
        let reason = line
            .strip_prefix("E: ")
            .or_else(|| line.strip_prefix("Error: "));
        if let Some(name) = reason.and_then(|s| {
            s.strip_prefix("Unable to locate package ").or_else(|| {
                s.strip_prefix("Package '")?
                    .strip_suffix("' has no installation candidate")
            })
        }) {
            return Some(name);
        }
        if let Some(pkg) = line.strip_prefix("dpkg: error processing package ") {
            return pkg.split_ascii_whitespace().next()?.split(':').next();
        }
        let url = line
            .strip_prefix("E: Failed to fetch ")
            .or_else(|| line.strip_prefix("Error: Failed to fetch "))?
            .split_ascii_whitespace()
            .next()?;
        let filename = url.rsplit('/').next()?.strip_suffix(".deb")?;
        Some(filename.split_once('_')?.0)
    })?;
    allowed.iter().copied().find(|id| *id == name)
}

fn package_event(stage: &str, names: &[&str]) {
    if !names.is_empty() {
        eprintln!("wslctl:apt:{stage}:{}", names.join(","));
    }
}

fn progress_lines(
    status_pipe: impl Read,
    allowed: &[&str],
    index: bool,
) -> Result<(AptStage, Option<String>, Evidence)> {
    let mut cause = Evidence::default();
    let mut stage = AptStage::Start;
    let mut failed = None;
    let mut lines = BufReader::new(status_pipe);
    let mut buf = Vec::new();
    let mut previous = None;
    loop {
        buf.clear();
        if lines.by_ref().take(8192).read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        // A continuation of an oversized record must never look like a new one.
        if buf.len() == 8192 && !buf.ends_with(b"\n") {
            lines.skip_until(b'\n')?;
            continue;
        }
        if let Ok(line) = std::str::from_utf8(&buf)
            && let Some(current) = status(line, allowed)
            && previous.as_ref() != Some(&current)
        {
            if stage != AptStage::PackageError {
                stage = match current.0 {
                    "apt-fetch" => AptStage::Download,
                    "apt-configure" => AptStage::Configure,
                    "apt-unpack" => AptStage::Unpack,
                    _ => AptStage::PackageError,
                };
                if stage == AptStage::PackageError {
                    cause = evidence(line);
                    failed = current
                        .1
                        .as_ref()
                        .and_then(|s| s.strip_prefix("pkg-"))
                        .map(str::to_owned);
                }
            }
            if let Some(pkg) = current.1.as_deref().and_then(|id| id.strip_prefix("pkg-")) {
                package_event(current.0, &[pkg]);
            } else if index && current.0 == "apt-fetch" {
                detail("apt-refresh");
            } else if current.0 != "apt-fetch" {
                // dlstatus is only a percentage. Keep the known request group
                // visible instead of deriving an archive name from a URL.
                detail(current.0);
            }
            previous = Some(current);
        }
    }
    Ok((stage, failed, cause))
}

pub(super) fn check_routes() -> Result<()> {
    let keys = run(&["/usr/bin/apt-config", "dump", "--format", "%f%n"])?;
    if !wslctl_protocol::apt_routes_supported(&keys) {
        return Err(io::Error::other(AptIssue::SourceConflict));
    }
    Ok(())
}

impl Scope {
    fn attempt(&self, args: &[&str]) -> Result<Option<String>> {
        let catalog = Catalog::embedded().map_err(io::Error::other)?;
        let allowed: Vec<_> = catalog
            .base
            .items
            .iter()
            .flat_map(|c| c.packages.iter().map(String::as_str))
            .collect();
        let op = operation(args);
        let started = std::time::Instant::now();
        if op == AptOperation::Install {
            let targets: Vec<_> = args
                .iter()
                .skip_while(|&&v| v != "install")
                .skip(1)
                .filter(|name| allowed.contains(name))
                .copied()
                .collect();
            package_event(
                if args.contains(&"--download-only") {
                    "apt-fetch"
                } else {
                    "apt-install"
                },
                &targets,
            );
        }
        if !args.contains(&"--simulate") && !args.contains(&"--no-download") {
            check_routes()?;
        }
        let cmd = process::apt_command(self, args)?;
        let output = process::run(cmd, &allowed, op == AptOperation::Update)
            .map_err(|_| io::Error::other(AptIssue::Local))?;
        Self::check_output(output, args, &allowed, started.elapsed().as_millis() as u64)
    }
    fn check_output(
        output: process::Output,
        args: &[&str],
        allowed: &[&str],
        elapsed_ms: u64,
    ) -> Result<Option<String>> {
        let op = operation(args);
        let process::Output {
            exit,
            stderr: bytes,
            truncated,
            progress: (stage, pkg, mut details),
        } = output;
        if exit.success() {
            return Ok(None);
        }
        let mut error = String::from_utf8_lossy(&bytes).into_owned();
        policy::failed_repo(&error);
        let failed = if stage == AptStage::PackageError {
            pkg
        } else {
            failed_package(&error, allowed).map(str::to_owned)
        };
        if let Some(name) = &failed {
            package_event("apt-error", &[name]);
        }
        if stage == AptStage::PackageError {
            error.push_str("\npmerror:");
        }
        let dpkg_exit_code = dpkg_code(&error);
        let phase = phase(op, args);
        let script_failure =
            script_evidence(&error, failed.as_deref(), &mut details, truncated, phase);
        if details.cause.is_none() {
            if stage == AptStage::PackageError || dpkg_exit_code.is_some() {
                details.cause = Some(AptCause::Dpkg);
            } else if stage == AptStage::Start && classify(&error) == AptIssue::RemovalRequired {
                details.cause = Some(AptCause::RemovalRequired);
            }
        }
        FAILURE.replace(Some(AptResult {
            frontend: AptFrontend::Apt,
            phase: Some(phase),
            cause: details.cause,
            script_exit_code: details.script_exit,
            script_failure,
            operation: op,
            stage,
            failed_package: failed,
            exit_code: exit.code(),
            dpkg_exit_code,
            elapsed_ms,
            retries_allowed: if args.contains(&"--simulate") || args.contains(&"--no-download") {
                0
            } else {
                2
            },
            output_truncated: truncated,
        }));
        if truncated {
            let issue = classify(&error);
            return Err(io::Error::other(if issue == AptIssue::Mirror {
                AptIssue::Unknown
            } else {
                issue
            }));
        }
        Ok(Some(error))
    }
    fn run(&self, args: &[&str]) -> Result<()> {
        if let Some(stderr) = self.attempt(args)? {
            return Err(io::Error::other(classify(&stderr)));
        }
        Ok(())
    }
}

pub(super) fn issue(e: &io::Error) -> Option<AptIssue> {
    e.get_ref()?.downcast_ref::<AptIssue>().copied()
}

// Only a missing Git candidate or a missing Git archive can be deferred.
// A successful index refresh alone does not prove package downloads work.
fn git_missing(stderr: &str) -> bool {
    let mut found = false;
    for line in stderr
        .lines()
        .filter_map(|l| l.strip_prefix("E: ").or_else(|| l.strip_prefix("Error: ")))
    {
        if line == "Unable to locate package git"
            || line == "Package 'git' has no installation candidate"
            || line.strip_prefix("Failed to fetch ").is_some_and(|msg| {
                let mut fields = msg.split_whitespace();
                fields
                    .next()
                    .and_then(|url| url.rsplit('/').next())
                    .is_some_and(|file| file.starts_with("git_") && file.ends_with(".deb"))
                    && fields.next() == Some("404")
            })
        {
            found = true;
        } else if !line.starts_with("Unable to fetch some archives") {
            return false;
        }
    }
    found && classify(stderr) == AptIssue::Mirror
}

pub(super) fn install(args: &[&str], git: bool, req: &Request) -> Result<()> {
    let active = Scope::active(req);
    if !git {
        return active.run(args);
    }
    install_git(
        || active.attempt(args),
        || active.refresh(req),
        || optional::healthy(&active),
    )
}
fn install_git(
    mut attempt: impl FnMut() -> Result<Option<String>>,
    refresh: impl FnOnce() -> Result<()>,
    health: impl Fn() -> Result<()>,
) -> Result<()> {
    let Some(first) = attempt()? else {
        return Ok(());
    };
    let issue = classify(&first);
    if issue != AptIssue::Mirror {
        return Err(io::Error::other(issue));
    }
    health()?;
    refresh()?;
    let Some(second) = attempt()? else {
        return Ok(());
    };
    if !git_missing(&second) {
        return Err(io::Error::other(classify(&second)));
    }
    health()?;
    Err(io::Error::other(AptIssue::GitMissing))
}

#[cfg(test)]
mod tests {
    use super::*;
    const MISSING: &str = "E: Failed to fetch https://mirror.invalid/pool/main/g/git/git_1_amd64.deb  404  Not Found\nE: Unable to fetch some archives";
    #[test]
    fn status_fd_only_reports_catalog_ids() {
        assert_eq!(failed_package(MISSING, &["git"]), Some("git"));
        assert_eq!(failed_package(MISSING, &["curl"]), None);
        assert_eq!(
            status("dlstatus:1:25.4:fetch secret.example", &[]),
            Some(("apt-fetch", None))
        );
        assert_eq!(
            status("pmstatus:curl:30:Unpacking curl (123)", &["curl"]),
            Some(("apt-unpack", Some("pkg-curl".to_owned())))
        );
        assert_eq!(
            status("pmstatus:private:55:Configuring private", &["curl"]),
            Some(("apt-configure", None))
        );
        assert!(status("debug secret", &[]).is_none());
        assert_eq!(classify("Release file is expired"), AptIssue::Integrity);
    }
    #[test]
    fn candidate_failure_has_its_own_evidence_without_an_install_exit() {
        candidate_failure("sudo");
        let info = failure().unwrap();
        assert!(info.valid() && info.missing_candidate());
        assert_eq!(info.failed_package.as_deref(), Some("sudo"));
        assert!(info.summary().contains("apt-cache policy"));
        assert!(failure().is_none());
    }

    #[test]
    fn failed_package_is_not_last_progress() {
        for msg in [
            "E: Unable to locate package git",
            "Error: Package 'git' has no installation candidate",
        ] {
            assert_eq!(failed_package(msg, &["git"]), Some("git"));
            assert_eq!(failed_package(msg, &["curl"]), None);
        }
        assert_eq!(
            failed_package(
                "dpkg: error processing package curl:amd64 (--configure):",
                &["curl"]
            ),
            Some("curl")
        );
        assert_eq!(
            failed_package(
                "dpkg: error processing package confidential (--configure):",
                &["curl"]
            ),
            None
        );

        let log = b"pmstatus:ca-certificates:amd64:54:Configuring ca-certificates\n";
        assert_eq!(
            progress_lines(&log[..], &["ca-certificates"], false).unwrap(),
            (AptStage::Configure, None, Evidence::default())
        );
        let log = b"pmerror:curl:amd64:59:secret\npmstatus:ca-certificates:60:Unpacking secret\n";
        assert_eq!(
            progress_lines(&log[..], &["curl"], false).unwrap(),
            (
                AptStage::PackageError,
                Some("curl".into()),
                Evidence::default()
            )
        );
        assert_eq!(
            failed_package(
                "Error: Failed to fetch https://foo/curl_1_amd64.deb 404",
                &["curl"]
            ),
            Some("curl")
        );
        assert_eq!(
            dpkg_code("Error: Sub-process /usr/bin/dpkg returned an error code (2)"),
            Some(2)
        );
    }
    #[test]
    fn only_adjacent_confirmed_script_diagnostics_are_classified() {
        let inspect = |line: &str, pkg: &str, truncated: bool| {
            let text = format!(
                "{line}\ndpkg: error processing package ca-certificates:amd64 (--configure):\n installed ca-certificates package post-installation script subprocess returned error exit status 1\n"
            );
            script_evidence(
                &text,
                Some(pkg),
                &mut Evidence::default(),
                truncated,
                AptPhase::Apply,
            )
        };
        for (line, expected) in [
            (
                "/usr/sbin/update-ca-certificates: 45: echo: echo: I/O error",
                AptScriptFailure::Stdout,
            ),
            (
                "/var/lib/dpkg/info/ca-certificates.postinst: writing to standard output: Bad file descriptor",
                AptScriptFailure::Stdout,
            ),
            (
                "debconf: DbDriver \"config\": /private/path is locked by another process",
                AptScriptFailure::Debconf,
            ),
            (
                "update-ca-certificates: error: private detail",
                AptScriptFailure::CertificateUpdate,
            ),
        ] {
            assert_eq!(inspect(line, "ca-certificates", false), Some(expected));
            assert_eq!(inspect(line, "curl", false), None);
            assert_eq!(inspect(line, "ca-certificates", true), None);
        }
        for line in [
            "debconf: unable to initialize frontend: Dialog",
            "debconf: delaying package configuration, since apt-utils is not installed",
            "update-ca-certificates: warning: skipping private certificate",
            "update-ca-certificates: error: unrelated\nSetting up ca-certificates",
            "/var/lib/dpkg/info/curl.postinst: writing to stdout: Bad file descriptor",
            "bad file descriptor",
            "Updating certificates in /etc/ssl/certs...",
        ] {
            assert_eq!(inspect(line, "ca-certificates", false), None);
        }
    }
    #[test]
    fn local_causes_and_large_stderr_are_distinct() {
        for (s, t) in [
            ("dpkg was interrupted", AptIssue::Interrupted),
            ("unmet dependencies", AptIssue::Dependency),
            ("Could not get lock", AptIssue::Lock),
            ("No space left on device", AptIssue::Disk),
            ("connection timed out", AptIssue::Timeout),
            ("post-installation script", AptIssue::Configure),
            ("unknown", AptIssue::Unknown),
        ] {
            assert_eq!(classify(s), t);
        }
        let l = format!("{}\nNo space left on device", "a".repeat(260000));
        let (data, truncated) = bounded(l.as_bytes()).unwrap();
        assert!(truncated && data.len() <= 131073);
        assert_eq!(classify(&String::from_utf8(data).unwrap()), AptIssue::Disk);
    }
    #[test]
    fn no_fallback_for_shared_failures() {
        for (message, expected) in [
            (
                "E: Failed to fetch https://host Temporary failure resolving 'host'",
                AptIssue::Network,
            ),
            (
                "E: Failed to fetch https://host Hash Sum mismatch",
                AptIssue::Integrity,
            ),
            (
                "E: The repository does not have a Release file.",
                AptIssue::Mirror,
            ),
            ("E: Could not get lock /var/lib/dpkg/lock", AptIssue::Lock),
            (
                "E: Failed to fetch /git-man_1.deb 404 Not Found",
                AptIssue::Mirror,
            ),
            ("unexpected", AptIssue::Unknown),
        ] {
            let e = install_git(|| Ok(Some(message.into())), || Ok(()), || Ok(())).unwrap_err();
            assert_eq!(issue(&e), Some(expected));
        }
        assert!(!git_missing(
            "E: Failed to fetch /git_404.deb 503 Service Unavailable"
        ));
        assert!(!git_missing(&format!(
            "{MISSING}\nE: Failed to fetch /other.deb 404"
        )));
    }
    #[test]
    fn stale_index_recovers_once() {
        let mut steps = [Some(MISSING.into()), None].into_iter();
        install_git(|| Ok(steps.next().unwrap()), || Ok(()), || Ok(())).unwrap();
        assert!(steps.next().is_none());
    }
    #[test]
    fn only_defer_after_healthy_refresh() {
        for msg in [
            MISSING,
            "E: Unable to locate package git",
            "E: Package 'git' has no installation candidate",
        ] {
            let attempt = || Ok(Some(msg.into()));
            let e = install_git(attempt, || Ok(()), || Ok(())).unwrap_err();
            assert_eq!(issue(&e), Some(AptIssue::GitMissing));
            let e = install_git(
                attempt,
                || Err(io::Error::other(AptIssue::Network)),
                || Ok(()),
            )
            .unwrap_err();
            assert_eq!(issue(&e), Some(AptIssue::Network));
            let e = install_git(
                attempt,
                || panic!(),
                || Err(io::Error::other(AptIssue::Local)),
            )
            .unwrap_err();
            assert_eq!(issue(&e), Some(AptIssue::Local));
        }
    }
}

#[test]
fn scripts_prompts_and_simulated_removal_are_distinct() {
    let log=b"pmerror:ca-certificates:amd64:54:installed ca-certificates package post-installation script subprocess returned error exit status 2\npmstatus:curl:amd64:55:Configuring curl\n";
    let (stage, pkg, detail) =
        progress_lines(&log[..], &["ca-certificates", "curl"], false).unwrap();
    assert_eq!(stage, AptStage::PackageError);
    assert_eq!(pkg.as_deref(), Some("ca-certificates"));
    assert_eq!(detail.cause, Some(AptCause::PostInstall));
    assert_eq!(detail.script_exit, Some(2));
    assert_eq!(
        evidence("end of file on stdin at conffile prompt").cause,
        Some(AptCause::ConfigurationPrompt)
    );
    assert_eq!(
        evidence("dpkg: triggers looping, abandoned").cause,
        Some(AptCause::Trigger)
    );
    assert_eq!(evidence("private cache output"), Evidence::default());
    let denied = "Error: Packages need to be removed but remove is disabled.";
    assert_eq!(classify(denied), AptIssue::RemovalRequired);
    assert_ne!(
        classify("The following packages were automatically installed and are no longer required:"),
        AptIssue::RemovalRequired
    );
    assert_ne!(
        classify(&format!("{denied}\nE: unsigned signature")),
        AptIssue::RemovalRequired
    );
    assert_eq!(
        classify("dpkg: error processing package curl (--configure):\n timed out"),
        AptIssue::Configure
    );
    assert_eq!(operation(APT_CHECK), AptOperation::Check);
    assert_eq!(
        operation(&["--simulate", "--no-remove", "full-upgrade"]),
        AptOperation::DistUpgrade
    );
}
