//! Verify the proposed repositories in a fresh APT lists directory before touching
//! persistent sources. Every install, Git retry and policy lookup uses the same scope.
use super::*;
use AptIssue::{Integrity, PackageMissing, SourceConflict, Suite};
use std::{collections::BTreeSet, path::PathBuf};
use wslctl_protocol::AptKeyring;

const SOURCE: &str = "/etc/apt/sources.list.d/wslctl.sources";
const REPOS: [(&str, &str); 3] = [
    ("", "apt-main"),
    ("-updates", "apt-updates"),
    ("-security", "apt-security"),
];

pub(super) struct Scope {
    file: Option<PathBuf>,
    lists: Option<PathBuf>,
    proxy: Option<String>,
}

fn codename(text: &str, expected: Option<&str>) -> Result<String> {
    let mut values = text
        .lines()
        .filter_map(|s| s.strip_prefix("VERSION_CODENAME="));
    let code = values.next().unwrap_or_default().trim_matches(['\'', '"']);
    if values.next().is_some()
        || code.is_empty()
        || code.len() > 48
        || !code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || !code.as_bytes()[0].is_ascii_lowercase()
        || expected != Some(code)
    {
        return Err(io::Error::other(Suite));
    }
    Ok(code.to_owned())
}
fn release(req: &Request) -> Result<String> {
    codename(
        &fs::read_to_string("/etc/os-release")?,
        req.codename.as_deref(),
    )
}

fn check_index(text: &str, suite: &str, expiring: bool) -> Result<()> {
    // APT has already checked this InRelease against the Debian archive keyring,
    // including the signed dates. Never trust a bare or differently named Release.
    if !text.starts_with("-----BEGIN PGP SIGNED MESSAGE-----")
        || !text.contains("-----BEGIN PGP SIGNATURE-----")
        || !text.lines().any(|l| l.starts_with("Date: "))
        || (expiring && !text.lines().any(|l| l.starts_with("Valid-Until: ")))
    {
        return Err(io::Error::other(Integrity));
    }
    let codename = format!("Codename: {suite}");
    if !text.lines().any(|l| l == "Origin: Debian")
        || !text.lines().any(|l| l == codename)
        || !text
            .lines()
            .filter_map(|l| l.strip_prefix("Architectures: "))
            .any(|s| s.split_whitespace().any(|a| a == "amd64"))
    {
        return Err(io::Error::other(Suite));
    }
    Ok(())
}

pub(super) fn failed_repo(output: &str) {
    // Emit only the failing repository's identifier, never APT's URL or raw stderr.
    if let Some(line) = output.lines().find(|l| {
        matches!(l.as_bytes().first(), Some(b'E' | b'W'))
            && (l.contains("InRelease") || l.contains("/dists/"))
    }) {
        if line.contains("-security") {
            detail("apt-security");
        } else if line.contains("-updates") {
            detail("apt-updates");
        } else if line.contains("/debian") {
            detail("apt-main");
        }
    }
}

fn candidate(output: &str, name: &str) -> bool {
    let mut active = false;
    for line in output.lines() {
        if !line.starts_with(' ') {
            active = line.strip_suffix(':').and_then(|s| s.split(':').next()) == Some(name);
        } else if active && let Some(value) = line.trim().strip_prefix("Candidate: ") {
            if value == "(none)" || value.is_empty() {
                return false;
            }
            if name == "docker-compose" {
                return value
                    .rsplit(':')
                    .next()
                    .and_then(|s| s.split('.').next())
                    .and_then(|s| s.parse::<u32>().ok())
                    .is_some_and(|n| n >= 2);
            }
            return true;
        }
    }
    false
}

impl Scope {
    pub(super) fn active(req: &Request) -> Self {
        Self {
            file: (req.apt_source != AptSource::Keep).then(|| SOURCE.into()),
            lists: None,
            proxy: req.proxy.clone(),
        }
    }
    pub(super) fn cmd(&self, tool: &str) -> Result<Command> {
        let mut c = command("root", &[tool]);
        if tool == "/usr/bin/apt" {
            c.args(wslctl_protocol::APT_ARGS);
        }
        c.args([
            "-o",
            "Acquire::AllowInsecureRepositories=false",
            "-o",
            "Acquire::AllowDowngradeToInsecureRepositories=false",
            "-o",
            "APT::Get::AllowUnauthenticated=false",
            "-o",
            "Acquire::Check-Date=true",
            "-o",
            "Acquire::Check-Valid-Until=true",
            "-o",
            "Acquire::http::Timeout=30",
            "-o",
            "Acquire::https::Timeout=30",
            "-o",
            "Acquire::https::Verify-Peer=true",
            "-o",
            "Acquire::https::Verify-Host=true",
        ]);
        // Each APT invocation is isolated, including preflight, bootstrap, retry and upgrades.
        c.args(wslctl_protocol::apt_proxy_args(self.proxy.as_deref()).map_err(io::Error::other)?);
        if let Some(file) = &self.file {
            c.arg("-o")
                .arg(format!("Dir::Etc::sourcelist={}", file.display()))
                .args([
                    "-o",
                    "Dir::Etc::sourceparts=-",
                    "-o",
                    "APT::Get::List-Cleanup=false",
                    "-o",
                    "Dir::Cache::pkgcache=",
                    "-o",
                    "Dir::Cache::srcpkgcache=",
                ]);
        }
        if let Some(dir) = &self.lists {
            c.arg("-o")
                .arg(format!("Dir::State::lists={}", dir.display()));
        }
        Ok(c)
    }
    fn policy(&self, names: &[&str]) -> Result<String> {
        let start = std::time::Instant::now();
        let out = self.cmd("apt-cache")?.arg("policy").args(names).output()?;
        if !out.status.success() {
            FAILURE.replace(Some(AptResult {
                frontend: AptFrontend::AptCache,
                phase: Some(AptPhase::Query),
                cause: None,
                script_exit_code: None,
                script_failure: None,
                operation: AptOperation::Policy,
                stage: AptStage::Start,
                exit_code: out.status.code(),
                dpkg_exit_code: None,
                elapsed_ms: start.elapsed().as_millis() as u64,
                failed_package: None,
                retries_allowed: 0,
                output_truncated: false,
            }));
            return Err(io::Error::other(classify(&String::from_utf8_lossy(
                &out.stderr,
            ))));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
    pub(super) fn missing<'a>(&self, names: &[&'a str]) -> Result<Option<&'a str>> {
        let text = self.policy(names)?;
        Ok(names.iter().copied().find(|name| !candidate(&text, name)))
    }
    fn indices(&self, req: &Request) -> Result<()> {
        let code = release(req)?;
        if !same_suite(&self.policy(&[])?, &code) {
            return Err(io::Error::other(Suite));
        }
        if self.file.is_none() {
            return Ok(());
        }
        let lists = self
            .lists
            .as_deref()
            .unwrap_or_else(|| Path::new("/var/lib/apt/lists"));
        for (suffix, label) in REPOS {
            detail(label);
            let (host, repo) = match (req.apt_source, suffix) {
                (AptSource::Ustc, "-security") => ("mirrors.ustc.edu.cn", "debian-security"),
                (AptSource::Ustc, _) => ("mirrors.ustc.edu.cn", "debian"),
                (AptSource::Official, "-security") => ("security.debian.org", "debian-security"),
                (AptSource::Official, _) => ("deb.debian.org", "debian"),
                _ => return Err(io::Error::other(SourceConflict)),
            };
            let suite = format!("{code}{suffix}");
            let index = lists.join(format!("{host}_{repo}_dists_{suite}_InRelease"));
            if !regular(&index)? {
                return Err(io::Error::other(Integrity));
            }
            check_index(&fs::read_to_string(index)?, &suite, !suffix.is_empty())?;
        }
        Ok(())
    }
    pub(super) fn refresh(&self, req: &Request) -> Result<()> {
        detail("apt-refresh");
        self.run(&["-o", "APT::Update::Error-Mode=any", "update"])?;
        self.indices(req)
    }
    fn candidates(&self, req: &Request) -> Result<()> {
        detail("apt-candidates");
        let catalog = Catalog::embedded().map_err(io::Error::other)?;
        let items = req.selection.items(&catalog, req.pending);
        let names = items
            .iter()
            .flat_map(|c| {
                c.packages
                    .iter()
                    .filter(|p| wslctl_protocol::package_owner(&c.id, p).is_none())
                    .map(String::as_str)
            })
            .filter(|p| !installed(p))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if names.is_empty() {
            return Ok(());
        }
        let policy = self.policy(&names)?;
        for name in &names {
            // Only missing essentials can block the repository transaction.
            // Check optional candidates immediately before their own install.
            if !candidate(&policy, name) {
                detail(&format!("pkg-{name}"));
                return Err(io::Error::other(PackageMissing));
            }
        }
        Ok(())
    }
}

fn preflight(req: &Request, text: &str, bootstrap: bool) -> Result<()> {
    let dir = tempfile::tempdir_in("/var/lib/wslctl")?;
    let file = dir.path().join(sources::MANAGED);
    let lists = dir.path().join("lists");
    fs::create_dir(&lists)?;
    fs::write(&file, text)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755))?;
    let isolated = Scope {
        file: Some(file),
        lists: Some(lists),
        proxy: req.proxy.clone(),
    };
    isolated.refresh(req)?;
    if bootstrap {
        detail("pkg-ca-certificates");
        isolated.run(&[
            "-y",
            "--no-remove",
            "--no-install-recommends",
            "install",
            "ca-certificates",
        ])?;
        if !ca_available()? {
            return Err(io::Error::other(Integrity));
        }
        detail("installed-ca-certificates");
        Ok(())
    } else {
        isolated.candidates(req)
    }
}

// Debian 13 ships a compatibility link from .gpg to the canonical .pgp.
// Only the archive keyring can use this exact alias in the same trusted directory.
fn archive_keyring(dir: &Path, uid: u32) -> Result<AptKeyring> {
    let trusted = |m: &fs::Metadata| m.uid() == uid && m.mode() & 0o022 == 0;
    let bad = || io::Error::other(Integrity);
    let folder = dir.symlink_metadata().map_err(|_| bad())?;
    if !folder.is_dir() || !trusted(&folder) {
        return Err(bad());
    }
    let canonical = Path::new("debian-archive-keyring.pgp");
    let valid = |m: &fs::Metadata| m.is_file() && trusted(m) && m.len() > 0;
    let pgp = match dir.join(canonical).symlink_metadata() {
        Ok(file) if valid(&file) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        _ => return Err(bad()),
    };
    let legacy = dir.join("debian-archive-keyring.gpg");
    match legacy.symlink_metadata() {
        Ok(m) if m.is_symlink() && m.uid() == uid && pgp => {
            let target = fs::read_link(legacy).map_err(|_| bad())?;
            if target != canonical && target != dir.join(canonical) {
                return Err(bad());
            }
        }
        Ok(m) if valid(&m) => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound && pgp => (),
        _ => return Err(bad()),
    }
    Ok(if pgp {
        AptKeyring::Pgp
    } else {
        AptKeyring::Gpg
    })
}

fn keyring() -> Result<AptKeyring> {
    let ring = archive_keyring(Path::new("/usr/share/keyrings"), 0)?;
    detail(match ring {
        AptKeyring::Pgp => "apt-keyring-pgp",
        AptKeyring::Gpg => "apt-keyring-gpg",
    });
    Ok(ring)
}

// Check the combined configuration for parse / Signed-By conflicts without
// downloading third-party indexes or using them as package candidates.
fn check_combined_sources() -> Result<()> {
    let status = command(
        "root",
        &[
            "apt-cache",
            "-o",
            "Dir::Cache::pkgcache=",
            "-o",
            "Dir::Cache::srcpkgcache=",
            "policy",
        ],
    )
    .stdout(Stdio::null())
    .status()?;
    if !status.success() {
        return Err(io::Error::other(SourceConflict));
    }
    Ok(())
}

fn ca_available() -> Result<bool> {
    let ca = Path::new("/etc/ssl/certs/ca-certificates.crt");
    Ok(regular(ca)? && ca.metadata()?.len() > 0)
}

pub(in crate::linux) fn prepare(req: &Request, components: &[String]) -> Result<()> {
    let code = release(req)?;
    let active = Scope::active(req);
    if req.apt_source == AptSource::Keep {
        if transaction::pending()? {
            return Err(io::Error::other(AptIssue::SourceRollback));
        }
        active.refresh(req)?;
        return active.candidates(req);
    }
    detail("apt-preflight");
    let plan = transaction::Plan::system();
    let ring = keyring()?;
    let target = sources::render(req.apt_source, &code, components, false, ring)?;
    plan.commit(
        0,
        &code,
        components,
        &target,
        || {
            if !ca_available()? {
                // Only a bare image can take this path. Never retry HTTPS errors over HTTP.
                if installed("ca-certificates") {
                    return Err(io::Error::other(Integrity));
                }
                preflight(
                    req,
                    &sources::render(req.apt_source, &code, components, true, ring)?,
                    true,
                )?;
            }
            preflight(req, &target, false)
        },
        || {
            check_combined_sources()?;
            active.refresh(req)?;
            active.candidates(req)
        },
    )
}

pub(in crate::linux) fn resume(req: &Request, components: &[String]) -> Result<()> {
    let code = release(req)?;
    let active = Scope::active(req);
    if req.apt_source == AptSource::Keep {
        if transaction::pending()? {
            return Err(io::Error::other(AptIssue::SourceRollback));
        }
    } else {
        let target = sources::render(req.apt_source, &code, components, false, keyring()?)?;
        if transaction::Plan::system().needs_reconcile(
            0,
            &code,
            components,
            req.apt_source,
            &target,
        )? {
            return prepare(req, components);
        }
        detail("apt-default-absent");
    }
    if req.refresh {
        active.refresh(req)?;
    } else {
        active.indices(req)?;
    }
    active.candidates(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_archive_keyring_alias_is_accepted() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let uid = path.metadata().unwrap().uid();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let old = path.join("debian-archive-keyring.gpg");
        let current = path.join("debian-archive-keyring.pgp");
        fs::write(&old, b"fixture").unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(archive_keyring(path, uid).unwrap(), AptKeyring::Gpg);
        fs::remove_file(&old).unwrap();
        fs::write(&current, b"fixture").unwrap();
        fs::set_permissions(&current, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(archive_keyring(path, uid).unwrap(), AptKeyring::Pgp);
        symlink("debian-archive-keyring.pgp", &old).unwrap();
        assert_eq!(archive_keyring(path, uid).unwrap(), AptKeyring::Pgp);
        assert!(archive_keyring(path, uid.wrapping_add(1)).is_err());
        fs::set_permissions(&current, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(archive_keyring(path, uid).is_err());
        fs::remove_file(&old).unwrap();
        fs::write(path.join("other.pgp"), b"fixture").unwrap();
        symlink("other.pgp", &old).unwrap();
        assert!(archive_keyring(path, uid).is_err());
    }
    #[test]
    fn guarded_codename_and_per_repository_signatures() {
        for code in ["bookworm", "trixie"] {
            let text = format!("ID=debian\nVERSION_CODENAME=\"{code}\"");
            assert_eq!(codename(&text, Some(code)).unwrap(), code);
            assert!(codename(&text, Some("other")).is_err());
            let base = format!(
                "-----BEGIN PGP SIGNED MESSAGE-----\nDate: now\nOrigin: Debian\nCodename: {code}\nArchitectures: amd64 all\n-----BEGIN PGP SIGNATURE-----\n"
            );
            check_index(&base, code, false).unwrap();
            assert!(check_index(&base, code, true).is_err());
            assert!(check_index(&base, "different", false).is_err());
            assert!(check_index("Codename: trixie", code, false).is_err());
        }
        assert!(codename("VERSION_CODENAME=../bad", Some("../bad")).is_err());
    }
    #[test]
    fn unavailable_or_incompatible_packages_are_distinct() {
        let out = "git:\n  Candidate: (none)\ndocker-compose:\n  Candidate: 2:1.9.0\ncurl:amd64:\n  Candidate: 8.4\n";
        assert!(!candidate(out, "git"));
        assert!(!candidate(out, "docker-compose"));
        assert!(!candidate(out, "eza"));
        assert!(candidate(out, "curl"));
        assert!(candidate(
            "docker-compose:\n  Candidate: 2.36.0",
            "docker-compose"
        ));
    }
    #[test]
    fn all_apt_processes_share_the_selected_source() {
        let mut req = Request::default();
        for source in [AptSource::Keep, AptSource::Ustc, AptSource::Official] {
            req.apt_source = source;
            let cmd = Scope::active(&req).cmd("/usr/bin/apt").unwrap();
            for flag in [
                "/usr/bin/apt",
                "APT::Keep-Downloaded-Packages=true",
                "Dpkg::Options::=--force-confold",
                "DEBIAN_FRONTEND=noninteractive",
                "LC_ALL=C",
            ] {
                assert!(cmd.get_args().any(|s| s == flag));
            }
            assert_eq!(
                cmd.get_args().any(|s| s == "Dir::Etc::sourceparts=-"),
                source != AptSource::Keep
            );
            assert!(
                cmd.get_args()
                    .any(|s| s == "Acquire::Check-Valid-Until=true")
            );
        }
    }
}

#[test]
fn routes_are_explicit_and_never_inherited() {
    for proxy in [None, Some("http://172.25.80.1:1080")] {
        let req = Request {
            proxy: proxy.map(str::to_owned),
            ..Default::default()
        };
        let cmd = Scope::active(&req).cmd("/usr/bin/apt").unwrap();
        for proto in ["http", "https"] {
            let flag = format!("Acquire::{proto}::Proxy={}", proxy.unwrap_or("DIRECT"));
            assert!(cmd.get_args().any(|arg| arg == flag.as_str()));
        }
    }
}
