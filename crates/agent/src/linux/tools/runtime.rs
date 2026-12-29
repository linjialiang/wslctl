//! Installation is split at the fnm, Node and pnpm boundaries. No upstream
//! install script or user configuration determines what is downloaded.
use super::*;
use metadata::Pin;
use std::{fs::File, path::PathBuf};
use wslctl_protocol::ComponentIssue;
mod metadata;
mod transfer;
mod unpack;

const BINARY: &str = "/usr/local/bin/fnm";
const CACHE: &str = "/var/lib/wslctl/developer";
const BUILTIN: &[u8] = include_bytes!("../../../../../assets/fnm/fnm-linux.zip");
// Legacy installs did not record an extracted binary digest.
const LEGACY_BINARY: &str = "2b8810b610654de6914a17e3235d3948fbd5c7d4712815ac45724c3f06e8966f";
const LEGACY_PNPM: &str = "11.24.0";

fn issue(id: &str, reason: &str, offline: bool) -> io::Error {
    io::Error::other(ComponentIssue::new(id, reason, offline))
}
fn integrity(id: &str) -> io::Error {
    issue(id, "integrity", false)
}

// Errors in a private staging directory can be retried or deferred. Once
// published, a missing/changed executable fails verification instead.
fn staged_failure(id: &str, offline: bool) -> io::Error {
    let reason = match (id, offline) {
        ("fnm", true) => "builtin",
        (_, true) => "cache",
        _ => "install",
    };
    issue(id, reason, !offline)
}

fn staged_error(id: &str, offline: bool) -> impl FnOnce(io::Error) -> io::Error + '_ {
    move |e| {
        if e.kind() == io::ErrorKind::Other {
            staged_failure(id, offline)
        } else {
            e
        }
    }
}

fn announce(id: &str, version: &str) {
    eprintln!("wslctl:version:{id}:{version}");
}

fn builtin_pin(c: &Component) -> Result<Pin> {
    let pin = metadata::bundled(c, "fnm")?;
    if !pin.valid("fnm", "")
        || pin.size != Some(BUILTIN.len() as u64)
        || pin.digest != format!("{:x}", Sha256::digest(BUILTIN))
    {
        return Err(integrity("fnm"));
    }
    Ok(pin)
}

fn ensure_cache(write: bool) -> Result<()> {
    let path = Path::new(CACHE);
    if !path.try_exists()? {
        if !write {
            return Ok(());
        }
        fs::create_dir(path)?;
    }
    let m = path.symlink_metadata()?;
    require(m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0)
}

fn stored_pin(id: &str, node: &str) -> Result<Option<Pin>> {
    let path = Path::new(CACHE).join(format!("{id}.json"));
    if !regular(&path)? {
        return Ok(None);
    }
    require(path.metadata()?.len() <= 4096)?;
    let pin: Pin = serde_json::from_slice(&fs::read(path)?).map_err(|_| integrity(id))?;
    if !pin.valid(id, node) {
        return Err(integrity(id));
    }
    Ok(Some(pin))
}

// Write the lock before starting the archive download. Changing mirrors or
// resuming a stopped install must never implicitly pick a different release.
fn pin(c: &Component, req: &Request, id: &str, node: &str) -> Result<Pin> {
    if let Some(p) = stored_pin(id, node)? {
        return Ok(p);
    }
    if req.offline.contains(id) {
        return Err(issue(id, "cache", false));
    }
    let baseline = req.baseline.contains(id);
    let p = if baseline {
        metadata::bundled(c, id)?
    } else {
        metadata::latest(req, id, node)?
    };
    if !p.valid(id, node) {
        return Err(if baseline {
            issue(id, "install", false)
        } else {
            integrity(id)
        });
    }
    let path = Path::new(CACHE).join(format!("{id}.json"));
    managed(&path, &serde_json::to_string(&p)?, true)?;
    Ok(p)
}

fn missing_assets(
    id: &str,
    files: &[PathBuf],
    assets: &[(String, &str)],
    owned: impl Fn(&Path) -> Result<bool>,
) -> Result<Vec<usize>> {
    require(!files.is_empty() && files.len() == assets.len())?;
    let mut missing = Vec::new();
    for (i, path) in files.iter().enumerate() {
        if !owned(path)? {
            missing.push(i);
            continue;
        }
        if !metadata::matches(path, assets[i].1)? {
            return Err(integrity(id));
        }
    }
    Ok(missing)
}

fn cache_files(id: &str, pin: &Pin, req: &Request) -> Result<Vec<PathBuf>> {
    let assets = pin.assets(id, req);
    let files: Vec<_> = assets
        .iter()
        .enumerate()
        .map(|(i, _)| Path::new(CACHE).join(format!("{id}-{}-{i}.tgz", pin.version)))
        .collect();
    let mut missing = missing_assets(id, &files, &assets, regular)?;
    if req.offline.contains(id) {
        if !missing.is_empty() {
            return Err(issue(id, "cache", false));
        }
    } else {
        // Verify every cached dependency before offering the offline choice.
        // A partial previous download can supply some, never all, of the files.
        let can_fallback = missing.is_empty();
        if can_fallback {
            missing.push(0);
        }
        for i in missing {
            let tmp = NamedTempFile::new_in(CACHE)?;
            if let Err(e) = transfer::archive(req, id, &assets[i].0, &tmp, None) {
                if can_fallback
                    && let Some(err) = e.get_ref().and_then(|s| s.downcast_ref::<ComponentIssue>())
                    && matches!(err.reason.as_str(), "network" | "stalled")
                {
                    return Err(issue(id, &err.reason, true));
                }
                return Err(e);
            }
            if !metadata::matches(tmp.path(), assets[i].1)? {
                return Err(integrity(id));
            }
            if !can_fallback {
                tmp.as_file().sync_all()?;
                tmp.persist_noclobber(&files[i]).map_err(|e| e.error)?;
            }
        }
    }
    Ok(files)
}

fn install_fnm(user: &str, c: &Component, req: &Request) -> Result<()> {
    let builtin = req.sources.fnm.as_deref() == Some("builtin") || req.offline.contains("fnm");
    let fallback = builtin_pin(c)?;
    let mut archive = NamedTempFile::new_in(CACHE)?;
    let pin = if builtin {
        detail("fnm-builtin");
        announce("fnm", &fallback.version);
        archive.write_all(BUILTIN)?;
        fallback
    } else {
        detail("fnm-download");
        let p = pin(c, req, "fnm", "")?;
        announce("fnm", &p.version);
        transfer::archive(req, "fnm", &p.assets("fnm", req)[0].0, &archive, p.size)?;
        p
    };
    if Some(archive.as_file().metadata()?.len()) != pin.size
        || !metadata::matches(archive.path(), &pin.digest)?
    {
        return Err(integrity("fnm"));
    }
    detail("fnm-verify");
    let tmp = NamedTempFile::new_in("/usr/local/bin")?;
    let mut unzip = command(
        "root",
        &[
            "/usr/bin/unzip",
            "-p",
            archive.path().to_str().ok_or_else(|| integrity("fnm"))?,
            "fnm",
        ],
    )
    .stdout(tmp.as_file().try_clone()?)
    .spawn()?;
    let status = unzip.wait()?;
    if !status.success() {
        return match status.code() {
            Some(50) => Err(io::Error::other("no space for fnm")),
            _ => Err(staged_failure("fnm", builtin)),
        };
    }
    if !(1..=128 << 20).contains(&tmp.as_file().metadata()?.len()) {
        return Err(integrity("fnm"));
    }
    let hash = binary_digest(tmp.path())?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    tmp.as_file().sync_all()?;
    let path = tmp.into_temp_path();
    let version = run_as(
        user,
        &[path.to_str().ok_or_else(|| integrity("fnm"))?, "--version"],
    )
    .map_err(staged_error("fnm", builtin))?;
    if version != format!("fnm {}", pin.version) {
        return Err(integrity("fnm"));
    }
    managed(
        &Path::new(CACHE).join(format!("fnm-{hash}.version")),
        &pin.version,
        true,
    )?;
    path.persist_noclobber(BINARY).map_err(|e| e.error)?;
    Ok(())
}

fn binary_digest(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    let mut file = File::open(path)?;
    if file.metadata()?.len() > 128 << 20 {
        return Err(integrity("fnm"));
    }
    io::copy(&mut file, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

fn check_fnm(user: &str) -> Result<()> {
    let path = Path::new(BINARY);
    require(regular(path)?)?;
    let hash = binary_digest(path)?;
    let marker = Path::new(CACHE).join(format!("fnm-{hash}.version"));
    let v = if regular(&marker)? && marker.metadata()?.len() <= 32 {
        fs::read_to_string(marker)?
    } else if hash == LEGACY_BINARY {
        "1.39.0".to_owned()
    } else {
        return Err(integrity("fnm"));
    };
    if metadata::stable(&v).is_none() || run_as(user, &[BINARY, "--version"])? != format!("fnm {v}")
    {
        return Err(integrity("fnm"));
    }
    announce("fnm", &v);
    Ok(())
}

fn node_version(user: &str, bin: &str) -> Result<String> {
    let version = run_as(
        user,
        &[
            &format!("{bin}/node"),
            "-p",
            "process.release.lts ? process.versions.node : ''",
        ],
    )?;
    require(metadata::stable(&version).is_some())?;
    for tool in ["npm", "npx", "node"] {
        run_as(user, &["test", "-x", &format!("{bin}/{tool}")])?;
    }
    Ok(version)
}

fn install_node(
    c: &Component,
    user: &str,
    write: bool,
    req: &Request,
    bin: &str,
) -> Result<String> {
    if !unpack::exists(user, &format!("{bin}/node"))? {
        require(write)?;
        detail("node-install");
        let pin = pin(c, req, "node", "")?;
        announce("node", &pin.version);
        let files = cache_files("node", &pin, req)?;
        unpack::node(user, &pin, &files[0], req.offline.contains("node"))?;
    }
    let v = node_version(user, bin)?;
    if stored_pin("node", "")?.is_some_and(|p| p.version != v) {
        return Err(integrity("node"));
    }
    announce("node", &v);
    Ok(v)
}

fn install_pnpm(
    c: &Component,
    user: &str,
    write: bool,
    req: &Request,
    bin: &str,
    node: &str,
) -> Result<()> {
    let global = format!("{bin}/pnpm");
    if !unpack::exists(user, &global)? {
        require(write)?;
        detail("pnpm-install");
        let pin = pin(c, req, "pnpm", node)?;
        announce("pnpm", &pin.version);
        let files = cache_files("pnpm", &pin, req)?;
        unpack::pnpm(user, &pin, bin, &files, req.offline.contains("pnpm"))?;
    }
    let version = run_as(user, &[&global, "--version"])?;
    if !pnpm_matches(&version, stored_pin("pnpm", node)?.as_ref()) {
        return Err(integrity("pnpm"));
    }
    announce("pnpm", &version);
    Ok(())
}

fn pnpm_matches(version: &str, pin: Option<&Pin>) -> bool {
    version == pin.map_or(LEGACY_PNPM, |pin| pin.version.as_str())
}

pub(super) fn install(user: &str, c: &Component, write: bool, req: &Request) -> Result<()> {
    require(req.sources.valid())?;
    ensure_cache(write)?;
    if !regular(Path::new(BINARY))? {
        require(write)?;
        install_fnm(user, c, req)?;
    }
    check_fnm(user)?;
    if !req.selection.has("zsh") {
        let path = format!("/home/{user}/.bashrc");
        let line = r#"export FNM_DIR="$HOME/.fnm" && eval "$(/usr/local/bin/fnm env --shell bash --use-on-cd)""#;
        let check = || run_as(user, &["grep", "-Fxq", line, &path]);
        if write && check().is_err() {
            append(user, &path, &format!("\n{line}\n"))?;
        }
        check()?;
    }
    if req.selection.has("node") {
        let bin = format!("/home/{user}/.fnm/aliases/default/bin");
        let node = install_node(c, user, write, req, &bin)?;
        if req.selection.has("pnpm") {
            install_pnpm(c, user, write, req, &bin, &node)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_zip_still_contains_the_original_legacy_binary() {
        // A single deflated entry named "fnm" is part of our release contract.
        // Inspect bytes only. Never run a downloaded Linux binary in tests.
        assert_eq!(&BUILTIN[..4], b"PK\x03\x04");
        assert_eq!(&BUILTIN[8..10], &[8, 0]);
        assert_eq!(&BUILTIN[26..33], b"\x03\x00\x00\x00fnm");
        let mut unpacked = flate2::read::DeflateDecoder::new(&BUILTIN[33..]);
        let mut h = Sha256::new();
        io::copy(&mut unpacked, &mut h).unwrap();
        assert_eq!(format!("{:x}", h.finalize()), LEGACY_BINARY);
    }
    #[test]
    fn repeated_offline_failure_does_not_reoffer_the_same_archive() {
        for id in ["fnm", "node", "pnpm"] {
            for offline in [false, true] {
                let err = staged_failure(id, offline);
                let failure = err
                    .get_ref()
                    .unwrap()
                    .downcast_ref::<ComponentIssue>()
                    .unwrap();
                assert_eq!(failure.offline, !offline);
                assert_eq!(failure.id, id);
            }
        }
    }
    #[test]
    fn embedded_release_and_pnpm_pair_share_catalog_pins() {
        let c = Catalog::embedded().unwrap();
        let c = c.base.items.iter().find(|v| v.id == "fnm").unwrap();
        let mut req = Request::default();
        req.sources.node = Some("tencent".into());
        req.sources.pnpm = Some("npmmirror".into());
        let p = builtin_pin(c).unwrap();
        assert_eq!(p.size, Some(3_360_953));
        assert!(p.assets("fnm", &req)[0].0.ends_with("/fnm-linux.zip"));
        let node = metadata::bundled(c, "node").unwrap();
        let pnpm = metadata::bundled(c, "pnpm").unwrap();
        assert!(node.valid("node", ""));
        assert!(pnpm.valid("pnpm", &node.version));
        assert!(!pnpm.valid("pnpm", "14.5.1"));
        let urls = pnpm.assets("pnpm", &req);
        assert_eq!(urls.len(), 2);
        assert!(
            urls[0]
                .0
                .starts_with("https://registry.npmmirror.com/pnpm/-/")
        );
        assert!(urls[1].0.contains("@pnpm/exe.linux-x64"));
        assert!(
            node.assets("node", &req)[0]
                .0
                .starts_with("https://mirrors.cloud.tencent.com/nodejs-release/")
        );
        let mut bad = c.clone();
        bad.sha256.insert("linux".to_owned(), "0".repeat(64));
        assert!(builtin_pin(&bad).is_err());
    }
    #[test]
    fn cached_archives_must_match_the_upstream_digest() {
        let tmp = NamedTempFile::new().unwrap();
        fs::write(tmp.path(), b"cache").unwrap();
        let digest = format!("{:x}", Sha256::digest(b"cache"));
        assert!(metadata::matches(tmp.path(), &digest).unwrap());
        fs::write(tmp.path(), b"other").unwrap();
        assert!(!metadata::matches(tmp.path(), &digest).unwrap());
    }
    #[test]
    fn legacy_pnpm_is_accepted_only_when_the_instance_has_no_new_pin() {
        let c = Catalog::embedded().unwrap();
        let pin = metadata::bundled(c.base.items.iter().find(|v| v.id == "fnm").unwrap(), "pnpm")
            .unwrap();
        assert!(pnpm_matches("11.24.0", None));
        assert!(!pnpm_matches("11.24.0", Some(&pin)));
        assert!(pnpm_matches(&pin.version, Some(&pin)));
        assert!(!pnpm_matches("11.24.1", None));
    }
    #[test]
    fn pnpm_needs_both_verified_archives_to_offer_offline_install() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let dir = tempfile::tempdir().unwrap();
        let files = [dir.path().join("wrapper"), dir.path().join("linux")];
        let digest = |b: &[u8]| format!("sha512-{}", STANDARD.encode(sha2::Sha512::digest(b)));
        let (a, b) = (digest(b"wrapper"), digest(b"platform"));
        let assets = [
            ("wrapper".into(), a.as_str()),
            ("native".into(), b.as_str()),
        ];
        let inspect = || missing_assets("pnpm", &files, &assets, Path::try_exists);
        fs::write(&files[0], b"wrapper").unwrap();
        assert_eq!(inspect().unwrap(), vec![1]);
        fs::write(&files[1], b"platform").unwrap();
        assert!(inspect().unwrap().is_empty());
        fs::write(&files[1], b"partial").unwrap();
        let error = inspect().unwrap_err();
        let issue = error
            .get_ref()
            .unwrap()
            .downcast_ref::<ComponentIssue>()
            .unwrap();
        assert_eq!(issue.reason, "integrity");
        assert!(!issue.offline);
    }
}
