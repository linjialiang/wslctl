//! Current-user defaults, separate from resumable tasks and per-command overrides.
use crate::{Result, library::DIRECTORY, preferences};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    pub install: String,
    pub backup: String,
}

impl Paths {
    pub fn defaults() -> Result<Self> {
        #[cfg(windows)]
        let base = crate::native::local()?
            .into_os_string()
            .into_string()
            .map_err(|_| DIRECTORY)?;
        #[cfg(not(windows))]
        let base = r"%LOCALAPPDATA%\wslctl";
        Ok(Self {
            install: format!(r"{base}\instances"),
            backup: format!(r"{base}\backups"),
        })
    }

    #[cfg(not(windows))]
    pub fn load() -> Result<Self> {
        Self::defaults()
    }

    #[cfg(any(windows, test))]
    fn validate(&self) -> Result<()> {
        if !crate::library::safe_dir(&self.install)
            || !crate::library::safe_dir(&self.backup)
            || crate::management::inspection::overlap(&self.install, &self.backup)
        {
            return Err(DIRECTORY);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn save(&self, _: &preferences::Settings) -> Result<()> {
        Err(DIRECTORY)
    }
}

#[cfg(any(windows, test))]
fn check_boundary(path: &str, protected: &str, allow_parent: bool) -> Result<()> {
    use crate::management::{inspection::overlap, receipts::normalized};
    // A root containing Debian and Ubuntu is useful for the next installation.
    // Backups and state records, however, must stay entirely separate.
    if overlap(path, protected)
        && !(allow_parent && normalized(protected).starts_with(&format!("{}\\", normalized(path))))
    {
        return Err(DIRECTORY);
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn save_pair<T: PartialEq>(
    previous: Option<&T>,
    next: &T,
    mut replace: impl FnMut(Option<&T>, Option<&T>) -> Result<()>,
    save_network: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if previous == Some(next) {
        return save_network();
    }
    replace(previous, Some(next))?;
    if let Err(e) = save_network() {
        replace(Some(next), previous)?;
        return Err(e);
    }
    Ok(())
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::{management::inspection, native};
    use std::{fs, io::ErrorKind, path::Path};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER, types::ToRegValue};

    const STORE: &str = r"Software\wslctl";
    const VALUE: &str = "PathsV1";
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

    // Resolve aliases such as NTFS short names even for a not-yet-created
    // default directory. This check must not create directories or start WSL.
    fn resolve(path: &Path) -> Result<String> {
        let mut base = path;
        while !base.try_exists().map_err(|_| DIRECTORY)? {
            base = base.parent().ok_or(DIRECTORY)?;
        }
        let full = fs::canonicalize(base)
            .map_err(|_| DIRECTORY)?
            .join(path.strip_prefix(base).map_err(|_| DIRECTORY)?);
        Ok(full
            .to_str()
            .ok_or(DIRECTORY)?
            .trim_end_matches('\\')
            .to_owned())
    }

    fn candidate(path: &str) -> Result<String> {
        if !crate::library::safe_dir(path) {
            return Err(DIRECTORY);
        }
        let p = Path::new(path);
        native::free(&path[..3])?;
        inspection::directory_exists(p).map_err(|_| DIRECTORY)?;
        let resolved = resolve(p)?;
        if !crate::library::safe_dir(resolved.trim_start_matches(r"\\?\")) {
            return Err(DIRECTORY);
        }
        Ok(resolved)
    }

    // Read the registration paths directly, including stopped instances and
    // stale registrations. The online catalog and WSL runtime are optional here.
    fn check_roots(roots: &[(&str, &str, bool)]) -> Result<()> {
        let check = |path: &Path, instance: bool| -> Result<()> {
            let raw = path.to_str().ok_or(DIRECTORY)?;
            let resolved = resolve(path)?;
            for &(input, physical, install) in roots {
                check_boundary(input, raw, instance && install)?;
                check_boundary(physical, &resolved, instance && install)?;
            }
            Ok(())
        };
        check(&native::local()?.join("state-v3"), false)?;
        check(&native::legacy_state()?, false)?;
        let lxss = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(LXSS) {
            Ok(key) => key,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(DIRECTORY),
        };
        for id in lxss.enum_keys() {
            let id = id.map_err(|_| DIRECTORY)?;
            if !id.starts_with('{') {
                continue;
            }
            let path: String = lxss
                .open_subkey(id)
                .and_then(|k| k.get_value("BasePath"))
                .map_err(|_| DIRECTORY)?;
            let path = path.trim_start_matches(r"\\?\").trim_end_matches('\\');
            if !crate::validate_location(path) {
                return Err(DIRECTORY);
            }
            check(Path::new(path), true)?;
        }
        Ok(())
    }

    impl Paths {
        pub fn load() -> Result<Self> {
            match RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(STORE)
                .and_then(|k| k.get_value::<String, _>(VALUE))
            {
                Ok(raw) if raw.len() < 65536 => {
                    let paths: Self = serde_json::from_str(&raw).map_err(|_| DIRECTORY)?;
                    paths.validate()?;
                    Ok(paths)
                }
                Err(e) if e.kind() == ErrorKind::NotFound => Self::defaults(),
                _ => Err(DIRECTORY),
            }
        }

        pub fn check_choice(path: &str, backup: bool) -> Result<()> {
            let physical = candidate(path)?;
            check_roots(&[(path, &physical, !backup)])
        }

        pub fn save(&self, prefs: &preferences::Settings) -> Result<()> {
            self.validate()?;
            prefs.validate()?;
            let install = candidate(&self.install)?;
            let backup = candidate(&self.backup)?;
            check_boundary(&install, &backup, false)?;
            check_roots(&[
                (&self.install, &install, true),
                (&self.backup, &backup, false),
            ])?;
            let raw = serde_json::to_string(self).map_err(|_| DIRECTORY)?;
            if raw.len() >= 65536 {
                return Err(DIRECTORY);
            }
            let key = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(STORE)
                .map_err(|_| DIRECTORY)?
                .0;
            let current = || match key.get_raw_value(VALUE) {
                Ok(v) => Ok(Some(v)),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                _ => Err(DIRECTORY),
            };
            save_pair(
                current()?.as_ref(),
                &raw.to_reg_value(),
                |expected, value| {
                    // Never roll back over a different writer's changes.
                    if current()?.as_ref() != expected {
                        return Err(DIRECTORY);
                    }
                    match value {
                        Some(value) => key.set_raw_value(VALUE, value),
                        None => key.delete_value(VALUE),
                    }
                    .map_err(|_| DIRECTORY)
                },
                || preferences::save(prefs),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_be_independent() {
        let mut s = Paths {
            install: r"D:\WSL".into(),
            backup: r"D:\wsl-archive".into(),
        };
        assert!(s.validate().is_ok());
        for path in [
            r"D:\wsl",
            r"d:\WSL\data",
            r"\\files\share",
            r"C:\con",
            r"D:\unsafe\..",
            r"C:\Users\me\Docker\config",
        ] {
            s.backup = path.into();
            assert!(s.validate().is_err())
        }
    }

    #[test]
    fn only_install_root_can_contain_existing_instances() {
        let instance = r"\\?\D:\WSL\Ubuntu\";
        let parent = r"d:\wsl";
        assert!(check_boundary(parent, instance, true).is_ok());
        assert!(check_boundary(parent, instance, false).is_err());
        for install in [true, false] {
            for path in [r"d:\WSL\ubuntu", r"D:\WSL\Ubuntu\backups"] {
                assert!(check_boundary(path, instance, install).is_err());
            }
            assert!(check_boundary(r"D:\WSL\Ubuntu-archives", instance, install).is_ok());
        }
    }

    #[test]
    fn state_directories_must_stay_separate_even_before_creation() {
        for app in ["wslctl", "wsl-devkit"] {
            let base = format!(r"C:\Local\{app}");
            let state = format!(r"{base}\state-v3");
            for path in [&base, &state, &format!(r"{state}\tasks")] {
                assert!(check_boundary(path, &state, false).is_err());
            }
            for child in ["instances", "backups"] {
                assert!(check_boundary(&format!(r"{base}\{child}"), &state, false).is_ok());
            }
        }
    }

    #[test]
    fn network_failure_restores_exact_previous_value_or_absence() {
        for old in [None, Some("old")] {
            let mut current = old;
            let result = save_pair(
                old.as_ref(),
                &"new",
                |expected, value| {
                    assert_eq!(current.as_ref(), expected);
                    current = value.copied();
                    Ok(())
                },
                || Err(preferences::INVALID),
            );
            assert_eq!(result.unwrap_err().reason, preferences::INVALID.reason);
            assert_eq!(current, old);
        }
        assert!(save_pair(None, &"new", |_, _| Err(DIRECTORY), || panic!()).is_err());
        assert!(save_pair(Some(&"same"), &"same", |_, _| panic!(), || Ok(())).is_ok());
    }
}
