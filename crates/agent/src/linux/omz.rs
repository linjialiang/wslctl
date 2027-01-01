use super::*;
use sha2::{Digest, Sha256};
const HASH: &str = include_str!("../../../../assets/ohmyzsh/sha256");
const URL: &str = "https://github.com/ohmyzsh/ohmyzsh.git";
const LIVE: &str = "/opt/wslctl-ohmyzsh";
fn extract(root: &Path, bytes: &[u8]) -> Result<()> {
    require(format!("{:x}", Sha256::digest(bytes)) == HASH.trim())?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for file in archive.entries()? {
        let mut file = file?;
        require(file.header().entry_type().is_file() && file.unpack_in(root)?)?;
    }
    Ok(())
}
fn network(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    if [
        "certificate",
        "signature",
        "corrupt",
        "bad object",
        "no space left",
        "permission denied",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return false;
    }
    [
        "Could not resolve host",
        "Failed to connect",
        "Connection timed out",
        "Connection reset by peer",
        "Could not resolve proxy",
        "Network is unreachable",
        "Connection refused",
        "Operation too slow",
        "returned error: 403",
        "returned error: 407",
        "returned error: 408",
        "returned error: 429",
        "returned error: 500",
        "Operation timed out",
        "returned error: 503",
        "returned error: 502",
        "returned error: 504",
    ]
    .iter()
    .any(|s| msg.contains(s))
}
/// Apply the same settings to clone and any lazy fetch during sparse checkout.
/// The global configuration of both root and the daily user stays untouched.
fn git_command(proxy: Option<&str>) -> Result<Command> {
    require(proxy.is_none_or(wslctl_engine::valid_proxy))?;
    Ok(command(
        "root",
        &[
            "GIT_CONFIG_NOSYSTEM=1",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "git",
            "-c",
            &format!("http.proxy={}", proxy.unwrap_or("")),
            "-c",
            "credential.helper=",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=100",
        ],
    ))
}
fn fetch(root: &Path, proxy: Option<&str>) -> Result<Option<String>> {
    detail("omz-github");
    let dir = root.to_str().unwrap();
    let read = |args: &[&str]| -> Result<String> {
        let out = git_command(proxy)?.args(["-C", dir]).args(args).output()?;
        require(out.status.success())?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let git = |args: &[&str]| -> Result<bool> {
        let out = git_command(proxy)?
            .args(args)
            .stderr(Stdio::piped())
            .output()?;
        if out.status.success() {
            return Ok(true);
        }
        require(network(&String::from_utf8_lossy(&out.stderr)))?;
        Ok(false)
    };
    if !git(&[
        "clone",
        "--depth=1",
        "--single-branch",
        "--no-tags",
        "--filter=blob:none",
        "--no-checkout",
        URL,
        dir,
    ])? {
        return Ok(None);
    }
    require(read(&["remote", "get-url", "origin"])? == URL)?;
    if !git(&[
        "-C",
        dir,
        "sparse-checkout",
        "set",
        "--no-cone",
        "/LICENSE.txt",
        "/oh-my-zsh.sh",
        "/lib/",
        "/tools/",
        "/functions/",
        "/completions/",
        "/plugins/git/",
        "/plugins/z/",
        "/plugins/colored-man-pages/",
        "!*.md",
        "!*.gif",
    ])? {
        return Ok(None);
    }
    if !git(&["-C", dir, "checkout", "--detach", "HEAD"])? {
        return Ok(None);
    }
    let rev = read(&["rev-parse", "HEAD"])?;
    require(valid_rev(&rev))?;
    // No repository hooks, remotes or writable metadata in the shared installation.
    fs::remove_dir_all(root.join(".git"))?;
    Ok(Some(rev))
}
fn valid_rev(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn verify(root: &Path) -> Result<()> {
    fn tree(p: &Path) -> Result<()> {
        let m = p.symlink_metadata()?;
        require(m.uid() == 0 && m.mode() & 0o022 == 0 && (m.is_file() || m.is_dir()))?;
        if m.is_dir() {
            for e in fs::read_dir(p)? {
                tree(&e?.path())?
            }
        }
        Ok(())
    }
    tree(root)?;
    for name in [
        "oh-my-zsh.sh",
        "lib/git.zsh",
        "tools/check_for_upgrade.sh",
        "plugins/git/git.plugin.zsh",
        "plugins/z/z.plugin.zsh",
        "plugins/colored-man-pages/colored-man-pages.plugin.zsh",
    ] {
        require(regular(&root.join(name))?)?;
    }
    Ok(())
}
pub(super) fn status() -> Result<String> {
    let path = fs::read_link(LIVE)?;
    require(path.parent() == Some(Path::new("/opt")))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("wslctl-omz-"))
        .ok_or_else(|| io::Error::other("source"))?;
    let (source, rev) = name
        .split_once('-')
        .ok_or_else(|| io::Error::other("revision"))?;
    require(matches!(source, "github" | "builtin") && valid_rev(rev))?;
    verify(&path)?;
    Ok(format!("{source}:{rev}"))
}
pub(super) fn install(revision: &str, write: bool, req: &Request) -> Result<()> {
    let exists = match fs::symlink_metadata(LIVE) {
        Ok(_) => {
            status()?;
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if exists && !(write && req.update) {
        return Ok(());
    }
    require(write && valid_rev(revision) && (!req.update || exists && !req.pending))?;
    let stage = tempfile::tempdir_in("/opt")?;
    let repo = stage.path().join("repo");
    let builtin = req.builtin("ohmyzsh");
    let online = if builtin || req.pending {
        None
    } else {
        fetch(&repo, req.proxy.as_deref())?
    };
    let (source, rev, tree) = if let Some(r) = online {
        ("github", r, repo)
    } else {
        if !builtin {
            require(!req.update)?;
            return Err(io::Error::other(ComponentIssue::new(
                "ohmyzsh",
                if req.pending { "no-git" } else { "network" },
                true,
            )));
        }
        detail("omz-builtin");
        let root = stage.path().join("fallback");
        fs::create_dir(&root)?;
        let snapshot = bundle::path(req, "ohmyzsh.tgz")?;
        require(snapshot.metadata()?.len() <= 2 << 20)?;
        extract(&root, &fs::read(snapshot)?).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => {
                io::Error::other(ComponentIssue::new("ohmyzsh", "builtin", false))
            }
            _ => e,
        })?;
        ("builtin", revision.to_owned(), root)
    };
    verify(&tree)?;
    let syntax = command(
        "root",
        &["zsh", "-fn", tree.join("oh-my-zsh.sh").to_str().unwrap()],
    )
    .stdout(Stdio::null())
    .status()?;
    if builtin && !syntax.success() {
        return Err(io::Error::other(ComponentIssue::new(
            "ohmyzsh", "builtin", false,
        )));
    }
    require(syntax.success())?;
    let dest = format!("/opt/wslctl-omz-{source}-{rev}");
    if exists && fs::read_link(LIVE)? == Path::new(&dest) {
        return Ok(());
    }
    match fs::symlink_metadata(&dest) {
        Ok(_) => {
            verify(Path::new(&dest))?;
            // Returning to a previously verified revision never replaces an
            // existing tree. Compare its entire contents with fresh inputs.
            require(
                command(
                    "root",
                    &["/usr/bin/diff", "-qr", tree.to_str().unwrap(), &dest],
                )
                .stdout(Stdio::null())
                .status()?
                .success(),
            )?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(tree, &dest)?,
        Err(e) => return Err(e),
    }
    let link = stage.path().join("link");
    std::os::unix::fs::symlink(dest, &link)?;
    fs::rename(link, LIVE)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin() {
        let dir = tempfile::tempdir().unwrap();
        extract(
            dir.path(),
            include_bytes!("../../../../assets/ohmyzsh/snapshot.tar.gz"),
        )
        .unwrap();
        for name in [
            "LICENSE.txt",
            "oh-my-zsh.sh",
            "lib/git.zsh",
            "plugins/z/z.plugin.zsh",
        ] {
            assert!(dir.path().join(name).is_file())
        }
    }
    #[test]
    fn git_uses_the_selected_route_and_ignores_user_configuration() {
        let _guard = crate::TEST_FORK_BARRIER.write().unwrap();
        let dir = tempfile::tempdir().unwrap();
        for proxy in [
            None,
            Some("http://host:1080"),
            Some("https://host:1080"),
            Some("socks4://host:1080"),
            Some("socks5://host:1080"),
        ] {
            let mut cmd = git_command(proxy).unwrap();
            let value = cmd
                .current_dir(dir.path())
                .args(["config", "--get", "http.proxy"])
                .output()
                .unwrap();
            assert!(value.status.success());
            assert_eq!(
                value.stdout,
                format!("{}\n", proxy.unwrap_or("")).as_bytes()
            );
            assert!(cmd.get_args().any(|v| v == "GIT_CONFIG_GLOBAL=/dev/null"));
        }
        assert!(git_command(Some("ssh://host:80")).is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn transport_only() {
        assert!(network("Could not resolve host: github.com"));
        assert!(network(
            "Operation too slow. Less than 1 bytes/sec transferred"
        ));
        assert!(!network("SSL certificate problem\nConnection timed out"));
        assert!(!network("SSL certificate problem"));
        assert!(!network("fatal: corrupt object"));
    }
}
