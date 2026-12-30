// Only the daily account opts in. Git itself owns credential storage and prompts.
use super::*;

const HELPER: &str = "credential.helper";
const MARKER: &str = "wslctl.credentialStore";

pub(super) fn check_paths(account: &str) -> Result<()> {
    let home = if account == "root" {
        "/root".to_string()
    } else {
        format!("/home/{account}")
    };
    check_home(Path::new(&home))
}

fn check_home(home: &Path) -> Result<()> {
    let owner = home.symlink_metadata()?;
    require(owner.is_dir())?;
    for (child, directory) in [
        (".gitconfig", false),
        (".config", true),
        (".config/git", true),
        (".config/git/config", false),
    ] {
        match home.join(child).symlink_metadata() {
            Ok(m) if directory => require(m.is_dir() && m.uid() == owner.uid())?,
            Ok(m) => require(m.is_file() && m.uid() == owner.uid() && m.nlink() == 1)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn ensure(user: &str, write: bool, enabled: Option<bool>) -> Result<()> {
    require(user != "root")?;
    if let Some(enabled) = enabled {
        configure(
            || command(user, &["/usr/bin/git", "config"]),
            write,
            enabled,
        )?;
    }
    Ok(())
}

fn configure(git: impl Fn() -> Command, write: bool, enabled: bool) -> Result<()> {
    // Do not collect helper values. They can contain arbitrary user commands.
    let present = |args: &[&str]| match git().args(args).stdout(Stdio::null()).status()?.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(io::Error::other("git config")),
    };
    let set = |args: &[&str]| require(write && present(args)?);
    let owned = || present(&["--global", "--fixed-value", "--get-all", MARKER, "true"]);
    let stored = || present(&["--global", "--fixed-value", "--get-all", HELPER, "store"]);
    if !enabled {
        if owned()? {
            // --unset refuses multiple matches. Never clear another helper or the credential file.
            if stored()? {
                set(&["--global", "--fixed-value", "--unset", HELPER, "store"])?;
            }
            set(&["--global", "--fixed-value", "--unset", MARKER, "true"])?;
        }
        return require(!owned()?);
    }

    // Respect existing global, system, included and URL-specific helper settings.
    // Even an explicit empty helper is a user override.
    if present(&[
        "--name-only",
        "--get-regexp",
        r"^credential(\..+)?\.helper$",
    ])? {
        return Ok(());
    }
    if !owned()? {
        require(!present(&["--global", "--get-all", MARKER])?)?;
        set(&["--global", "--add", MARKER, "true"])?;
    }
    set(&["--global", "--add", HELPER, "store"])?;
    require(owned()? && stored()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn git(home: &Path) -> Command {
        // Never inherit the developer's Git configuration, system helpers or working tree.
        let mut c = Command::new("/usr/bin/git");
        c.env_clear()
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", home.parent().unwrap())
            .current_dir(home)
            .arg("config");
        c
    }

    #[test]
    fn enable_verify_and_remove_only_our_helper() {
        let _guard = crate::TEST_FORK_BARRIER.write().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let config = home.join(".gitconfig");
        let make = || git(home);
        assert!(configure(make, false, true).is_err());
        assert!(!config.exists());
        configure(make, true, true).unwrap();
        configure(make, true, true).unwrap();
        configure(make, false, true).unwrap();
        assert_eq!(
            make()
                .args(["--global", "--get-all", HELPER])
                .output()
                .unwrap()
                .stdout,
            b"store\n"
        );
        assert!(configure(make, false, false).is_err());
        assert!(
            make()
                .args(["--global", "--add", HELPER, "cache"])
                .status()
                .unwrap()
                .success()
        );
        configure(make, true, false).unwrap();
        configure(make, false, false).unwrap();
        assert_eq!(
            make()
                .args(["--global", "--get-all", HELPER])
                .output()
                .unwrap()
                .stdout,
            b"cache\n"
        );
    }

    #[test]
    fn preserve_manually_configured_helpers_and_includes() {
        let _guard = crate::TEST_FORK_BARRIER.write().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::write(home.join("helpers"), "[credential]\nhelper = cache\n").unwrap();
        for text in [
            "[credential]\nhelper = store\n",
            "[credential]\nhelper =\n",
            "[credential]\nhelper = cache\nhelper = store --file ~/custom\n",
            "[credential \"https://example.org\"]\nhelper = manager\n",
            "[include]\npath = helpers\n",
        ] {
            let config = home.join(".gitconfig");
            fs::write(&config, text).unwrap();
            for enabled in [true, false] {
                configure(|| git(home), true, enabled).unwrap();
                configure(|| git(home), false, enabled).unwrap();
            }
            assert_eq!(fs::read_to_string(&config).unwrap(), text);
        }
    }

    #[test]
    fn linked_configs_are_rejected_before_any_write() {
        for name in [".gitconfig", ".config", ".config/git", ".config/git/config"] {
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join(name);
            fs::create_dir_all(config.parent().unwrap()).unwrap();
            symlink("dangling", config).unwrap();
            assert!(check_home(dir.path()).is_err());
        }
    }

    #[test]
    fn no_opt_in_skips_git_and_never_enables_root() {
        ensure("absent-test-user", true, None).unwrap();
        assert!(ensure("root", true, Some(true)).is_err());
    }

    #[test]
    fn interrupted_enrollment_resumes_without_clobbering_later_edits() {
        let _guard = crate::TEST_FORK_BARRIER.write().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let make = || git(home);
        let config = home.join(".gitconfig");
        fs::write(&config, "[wslctl]\ncredentialStore = true\n").unwrap();
        assert!(configure(make, false, true).is_err());
        configure(make, true, true).unwrap();
        assert!(
            make()
                .args(["--global", HELPER, "manager"])
                .status()
                .unwrap()
                .success()
        );
        configure(make, true, false).unwrap();
        assert_eq!(
            make()
                .args(["--global", "--get-all", HELPER])
                .output()
                .unwrap()
                .stdout,
            b"manager\n"
        );
    }
}
