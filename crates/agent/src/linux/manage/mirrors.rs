//! User shell startup files only contain an idempotent hook. The two mirror
//! overrides are switched atomically in one root-owned, UID-bound file.
use super::*;
use policy::Mirrors;

fn ensure_hook(user: &Identity, path: &str, hook: &str) -> Result<()> {
    let present = || -> Result<bool> {
        let out = command(&user.name, &["grep", "-Fxq", "--", hook, path]).status()?;
        match out.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    };
    match fs::symlink_metadata(path) {
        Ok(m) => {
            require(
                m.is_file()
                    && m.nlink() == 1
                    && m.uid() == user.uid
                    && m.mode() & 0o022 == 0
                    && m.len() <= 1 << 20,
            )?;
            if present()? {
                return Ok(());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    // Never edit a user's files under the installer's root identity.
    tools::append(&user.name, path, &format!("\n{hook}\n"))?;
    require(present()?)
}

pub(super) fn apply(user: &Identity, expected: &Mirrors, desired: &Mirrors) -> Result<()> {
    require(policy::debian(&fs::read_to_string("/etc/os-release")?))?;
    data_directory()?;
    let file = Mirrors::path(user.uid);
    let old = read(&file)?;
    require(Mirrors::read(user, old.as_deref().unwrap_or_default()).as_ref() == Some(expected))?;
    let body = desired.render(user).ok_or(io::ErrorKind::InvalidInput)?;
    if desired != &Mirrors::default() {
        let home = Path::new(&user.home);
        for p in home.ancestors().skip(1) {
            secure_directory(p.to_str().ok_or(io::ErrorKind::InvalidInput)?)?;
        }
        let meta = fs::symlink_metadata(home)?;
        require(meta.is_dir() && meta.uid() == user.uid && meta.mode() & 0o022 == 0)?;
        run_as(&user.name, &["test", "-x", MANAGED])?;
        let hook = format!(
            "if [ \"$(/usr/bin/id -u)\" = {} ] && [ -r {file} ]; then . {file}; fi",
            user.uid
        );
        for leaf in [".bashrc", ".zshenv", ".profile"] {
            ensure_hook(user, &format!("{}/{leaf}", user.home), &hook)?;
        }
    }
    check(user)?;
    replace(&file, old.as_deref(), &body)
}

/// Seed the installing user's choices once. Subsequent repair operations
/// cannot replace an explicit account override, including a reset to official.
fn initial(req: &Request) -> Result<Mirrors> {
    let source = |id: &str, item: &Option<String>| match item.as_deref() {
        Some(v) if v != "builtin" && req.selection.has(id) && !req.offline.contains(id) => {
            v.to_owned()
        }
        _ => "official".to_owned(),
    };
    Mirrors::new(
        &source("node", &req.sources.node),
        &source("pnpm", &req.sources.pnpm),
    )
    .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}
pub(in crate::linux) fn initialize(name: &str, req: &Request) -> Result<()> {
    let desired = initial(req)?;
    if desired == Mirrors::default() {
        return Ok(());
    }
    let user = users()?
        .into_iter()
        .find(|u| u.name == name)
        .ok_or(io::ErrorKind::InvalidData)?;
    check(&user)?;
    if !regular(Path::new(&Mirrors::path(user.uid)))? {
        apply(&user, &Mirrors::default(), &desired)?;
    }
    Ok(())
}

#[test]
fn seed_only_selected_online_components() {
    let mut req = Request {
        selection: wslctl_engine::Selection::parse("pnpm").unwrap(),
        ..Default::default()
    };
    req.sources.node = Some("builtin".into());
    req.sources.pnpm = Some("official".into());
    assert_eq!(initial(&req).unwrap(), Mirrors::default());
    req.sources.node = Some("aliyun".into());
    req.sources.pnpm = Some("tencent".into());
    assert_eq!(
        Some(initial(&req).unwrap()),
        Mirrors::new("aliyun", "tencent")
    );
    req.offline.insert("node".into());
    assert_eq!(
        Some(initial(&req).unwrap()),
        Mirrors::new("official", "tencent")
    );
    req.selection = wslctl_engine::Selection::parse("node").unwrap();
    assert_eq!(initial(&req).unwrap(), Mirrors::default());
}
