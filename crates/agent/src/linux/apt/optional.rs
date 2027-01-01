//! Isolate package acquisition from dpkg changes. Only failures before dpkg
//! starts, when the package database is still healthy, may offer deferral.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn healthy(scope: &Scope) -> Result<()> {
    // Preserve the original download evidence only when the health checks
    // pass. A subsequent lock or dependency failure has its own cause.
    let original = failure();
    let audit = command("root", &["/usr/bin/dpkg", "--audit"])
        .stderr(Stdio::piped())
        .output()?;
    if !audit.status.success() || !audit.stdout.is_empty() || !audit.stderr.is_empty() {
        return Err(io::Error::other(AptIssue::Interrupted));
    }
    scope.run(APT_CHECK)?;
    FAILURE.replace(original);
    Ok(())
}

fn recoverable(issue: AptIssue, info: Option<&AptResult>) -> bool {
    matches!(
        issue,
        AptIssue::Network
            | AptIssue::Mirror
            | AptIssue::Timeout
            | AptIssue::GitMissing
            | AptIssue::PackageMissing
    ) && match info {
        // A cache miss does not invoke apt install.
        None => issue == AptIssue::PackageMissing,
        Some(r) => {
            (issue == AptIssue::PackageMissing && r.missing_candidate())
                || r.acquisition_failure(AptOperation::Install)
        }
    }
}

pub(in crate::linux) fn upgrade(req: &Request) -> Result<()> {
    let scope = Scope::active(req);
    failure();
    // Only an explicit removal requirement during a simulation can be
    // deferred. Changes between simulation and application still fail closed.
    if let Err(err) = scope.run(&["--simulate", "--no-remove", "full-upgrade"]) {
        if issue(&err) != Some(AptIssue::RemovalRequired)
            || !FAILURE.with_borrow(|r| r.as_ref().is_some_and(AptResult::removal_plan))
        {
            return Err(err);
        }
        healthy(&scope)?;
        return Err(io::Error::other(ComponentIssue::new(
            "upgrade",
            "apt-removal",
            false,
        )));
    }
    if let Err(err) = scope.run(&["-y", "--no-remove", "--download-only", "full-upgrade"]) {
        let reason = match issue(&err) {
            Some(AptIssue::Network) => "apt-network",
            Some(AptIssue::Mirror) => "apt-mirror",
            Some(AptIssue::Timeout) => "apt-timeout",
            _ => return Err(err),
        };
        if !FAILURE.with_borrow(|f| {
            f.as_ref()
                .is_some_and(|i| i.acquisition_failure(AptOperation::DistUpgrade))
        }) {
            return Err(err);
        }
        healthy(&scope)?;
        return Err(io::Error::other(ComponentIssue::new(
            "upgrade", reason, false,
        )));
    }
    scope.run(&["-y", "--no-remove", "--no-download", "full-upgrade"])
}

fn archive(line: &str) -> Option<(&str, u64)> {
    let mut cols = line.split_ascii_whitespace();
    let url = cols.next()?.strip_prefix('\'')?.strip_suffix('\'')?;
    let name = cols.next()?;
    let len = cols.next()?.parse().ok()?;
    (url.starts_with("https://")
        && name.ends_with(".deb")
        && name.contains('_')
        && len > 0
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+_-~%:".contains(&b)))
    .then_some((name, len))
}

fn matches_hash(text: &str, hash: &str) -> bool {
    text.lines()
        .filter_map(|s| s.strip_prefix("SHA256: "))
        .any(|s| s == hash)
}

// Enumerate the full dependency closure without using the existing cache to
// satisfy the query. Only regular root-owned archives whose digests match the
// authenticated APT index can be offered. Never invoke dpkg -i on local paths.
fn cached(scope: &Scope, names: &[&str]) -> Result<bool> {
    let empty = tempfile::tempdir_in("/var/lib/wslctl")?;
    let out = scope
        .cmd("/usr/bin/apt")?
        .args([
            "-o",
            &format!("Dir::Cache::archives={}", empty.path().display()),
            // apt maps quiet=2 (-qq) back to level 1 and prints a human
            // summary. Level 3 leaves only the --print-uris records.
            "-o",
            "quiet=3",
            "--print-uris",
            "--download-only",
            "--no-install-recommends",
            "--no-remove",
            "install",
        ])
        .args(names)
        .output()?;
    let lines = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || lines.trim().is_empty() {
        return Ok(false);
    }
    for line in lines.lines() {
        let Some((name, len)) = archive(line) else {
            return Ok(false);
        };
        let path = Path::new("/var/cache/apt/archives").join(name);
        if !regular(&path)? || path.metadata()?.len() != len {
            return Ok(false);
        }
        let mut hash = Sha256::new();
        let mut file = fs::File::open(path)?;
        io::copy(&mut file, &mut hash)?;
        let digest = format!("{:x}", hash.finalize());
        let pkg = name.split_once('_').unwrap().0;
        if pkg.is_empty() || !pkg.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            return Ok(false);
        }
        let info = scope
            .cmd("apt-cache")?
            .args(["show", "--no-all-versions", pkg])
            .output()?;
        if !info.status.success() || !matches_hash(&String::from_utf8_lossy(&info.stdout), &digest)
        {
            return Err(io::Error::other(AptIssue::Integrity));
        }
    }
    Ok(true)
}
pub(in crate::linux) fn optional(
    id: &str,
    names: &[&str],
    req: &Request,
    user: &str,
) -> Result<()> {
    let scope = Scope::active(req);
    failure();
    let offline = req.cached_packages.contains(id);
    let flags = ["-y", "--no-remove", "--no-install-recommends"];
    let mut args = flags.to_vec();
    args.extend(["--download-only", "install"]);
    args.extend_from_slice(names);
    let acquire = if offline {
        if cached(&scope, names)? {
            Ok(())
        } else {
            Err(io::Error::other(AptIssue::PackageMissing))
        }
    } else if id == "git" {
        install(&args, true, req)
    } else if let Some(p) = scope.missing(names)? {
        candidate_failure(p);
        Err(io::Error::other(AptIssue::PackageMissing))
    } else {
        scope.run(&args)
    };
    if let Err(err) = acquire {
        let Some(cause) = issue(&err) else {
            return Err(err);
        };
        if !FAILURE.with_borrow(|f| recoverable(cause, f.as_ref())) {
            return Err(err);
        }
        healthy(&scope)?;
        let reason = if offline {
            "apt-cache"
        } else {
            match cause {
                AptIssue::GitMissing | AptIssue::PackageMissing => "apt-missing",
                AptIssue::Network => "apt-network",
                AptIssue::Timeout => "apt-timeout",
                _ => "apt-mirror",
            }
        };
        let mut issue = ComponentIssue::new(id, reason, !offline && cached(&scope, names)?);
        issue.packages = names.iter().map(|s| (*s).to_string()).collect();
        return Err(io::Error::other(issue));
    }
    // APT still authenticates the files. No retry/skip after dpkg may have run.
    if id == "docker" {
        // Deferring an unavailable package must never grant ownership of a
        // Docker installation the user might independently add later.
        verify_docker_owner(user, true)?;
        managed(Path::new(DOCKER), user, true)?;
    }
    failure();
    let mut args = flags.to_vec();
    args.extend(["--no-download", "install"]);
    args.extend_from_slice(names);
    scope.run(&args)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_offer_untrusted_archives_or_incomplete_package_transactions() {
        let valid = "'https://mirror.example/debian/pool/p.deb' p_1_amd64.deb 42 MD5Sum:x";
        assert_eq!(archive(valid), Some(("p_1_amd64.deb", 42)));
        assert_eq!(archive(&valid.replace("p_1", "../p_1")), None);
        assert_eq!(archive(&valid.replace("https", "http")), None);
        assert!(matches_hash("SHA256: abc\n", "abc"));
        assert!(!matches_hash("SHA256: abcd\n", "abc"));
        let mut result = AptResult {
            frontend: AptFrontend::Apt,
            phase: Some(AptPhase::Download),
            cause: None,
            script_exit_code: None,
            script_failure: None,
            operation: AptOperation::Install,
            stage: AptStage::Download,
            exit_code: Some(100),
            dpkg_exit_code: None,
            elapsed_ms: 1,
            failed_package: None,
            retries_allowed: 2,
            output_truncated: false,
        };
        assert!(recoverable(AptIssue::Network, Some(&result)));
        assert!(!recoverable(AptIssue::Network, None));
        result.exit_code = None;
        assert!(!recoverable(AptIssue::Network, Some(&result)));
        result.exit_code = Some(100);
        assert!(!recoverable(AptIssue::Integrity, Some(&result)));
        result.stage = AptStage::Unpack;
        assert!(!recoverable(AptIssue::Mirror, Some(&result)));
        result.stage = AptStage::Start;
        result.operation = AptOperation::Update;
        assert!(!recoverable(AptIssue::Network, Some(&result)));
        assert!(!recoverable(AptIssue::Lock, None));
    }
}
