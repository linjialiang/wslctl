//! Keep originals in a root-only directory and journal the intent before replacing
//! any source. Never undo files modified by someone else after the snapshot.
use super::*;
use AptIssue::{SourceConflict, SourceRollback};
use serde::{Deserialize, Serialize};
use std::{os::unix::fs::DirBuilderExt, path::PathBuf};

const DEFAULT: &str = "sources.list.d/0000debian.sources";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    text: String,
    mode: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    name: String,
    before: Option<File>,
    // Only the image's default file may be absent after a commit. Older
    // journals encode the File directly, just like a present Option<File>.
    after: Option<File>,
}

pub(super) struct Plan {
    apt: PathBuf,
    history: PathBuf,
}

pub(super) fn pending() -> Result<bool> {
    match Plan::system()
        .history
        .join("pending.json")
        .symlink_metadata()
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn safe(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(SourceConflict))
    }
}

fn owned_dir(path: &Path, uid: u32) -> Result<()> {
    let m = path.symlink_metadata()?;
    safe(m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
}

fn read(path: &Path, uid: u32) -> Result<Option<File>> {
    match path.symlink_metadata() {
        Ok(m) => {
            safe(
                m.is_file()
                    && m.uid() == uid
                    && m.mode() & 0o022 == 0
                    && m.nlink() == 1
                    && m.len() <= 1 << 20,
            )?;
            Ok(Some(File {
                text: fs::read_to_string(path)?,
                mode: m.mode() & 0o777,
            }))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn atomic_write(path: &Path, contents: &File, replace: bool) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| io::Error::other(SourceConflict))?,
    )?;
    tmp.write_all(contents.text.as_bytes())?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(contents.mode))?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

fn source_name(name: &str) -> bool {
    name.ends_with(".list") || name.ends_with(".sources")
}

impl Plan {
    pub(super) fn system() -> Self {
        Self {
            apt: "/etc/apt".into(),
            history: "/var/lib/wslctl/apt-backups".into(),
        }
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        if name == "sources.list" {
            return Ok(self.apt.join(name));
        }
        let file = name
            .strip_prefix("sources.list.d/")
            .ok_or_else(|| io::Error::other(SourceConflict))?;
        safe(!file.contains('/') && source_name(file))?;
        Ok(self.apt.join(name))
    }

    fn changes(
        &self,
        uid: u32,
        code: &str,
        components: &[String],
        target: &str,
    ) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        let mut names = vec!["sources.list".to_owned()];
        for item in fs::read_dir(self.apt.join("sources.list.d"))? {
            let name = item?
                .file_name()
                .into_string()
                .map_err(|_| io::Error::other(SourceConflict))?;
            if source_name(&name) && name != sources::MANAGED {
                names.push(format!("sources.list.d/{name}"));
            }
        }
        names.sort();
        let managed = format!("sources.list.d/{}", sources::MANAGED);
        names.push(managed.clone());
        for name in names {
            let before = read(&self.path(&name)?, uid)?;
            if name == DEFAULT {
                let file = before
                    .as_ref()
                    .ok_or_else(|| io::Error::other(SourceConflict))?;
                sources::validate_default(&file.text, code)?;
                changes.push(Change {
                    name,
                    before,
                    after: None,
                });
                continue;
            }
            let text = if name == managed {
                if let Some(file) = &before {
                    safe(
                        [AptSource::Ustc, AptSource::Official]
                            .into_iter()
                            .any(|source| {
                                wslctl_protocol::matches_apt_sources(
                                    &file.text, source, code, components,
                                )
                            }),
                    )?;
                }
                target.to_owned()
            } else if let Some(file) = &before {
                sources::reconcile(&name, &file.text, code)?
            } else {
                continue;
            };
            let after = File {
                text,
                mode: before.as_ref().map_or(0o644, |f| f.mode),
            };
            if before.as_ref() != Some(&after) {
                changes.push(Change {
                    name,
                    before,
                    after: Some(after),
                });
            }
        }
        Ok(changes)
    }

    fn rollback(&self, uid: u32, changes: &[Change]) -> Result<()> {
        for c in changes.iter().rev() {
            safe(c.after.is_some() || (c.name == DEFAULT && c.before.is_some()))?;
            let path = self.path(&c.name)?;
            let actual = read(&path, uid)?;
            if actual == c.before {
                continue;
            }
            safe(actual == c.after)?;
            if let Some(old) = &c.before {
                atomic_write(&path, old, actual.is_some())?;
            } else {
                fs::remove_file(&path)?;
            }
            safe(read(&path, uid)? == c.before)?;
        }
        self.clear_journal()?;
        detail("apt-rollback");
        Ok(())
    }

    fn clear_journal(&self) -> Result<()> {
        fs::File::open(self.apt.join("sources.list.d"))?.sync_all()?;
        fs::File::open(&self.apt)?.sync_all()?;
        fs::remove_file(self.history.join("pending.json"))?;
        fs::File::open(&self.history)?.sync_all()
    }

    pub(super) fn recover(&self, uid: u32) -> Result<()> {
        owned_dir(&self.apt, uid)?;
        owned_dir(&self.apt.join("sources.list.d"), uid)?;
        match self.history.symlink_metadata() {
            Ok(m) => safe(m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
        let file = self.history.join("pending.json");
        if let Some(saved) = read(&file, uid)? {
            let changes: Vec<Change> =
                serde_json::from_str(&saved.text).map_err(|_| io::Error::other(SourceRollback))?;
            self.rollback(uid, &changes)
                .map_err(|_| io::Error::other(SourceRollback))?;
        }
        Ok(())
    }

    /// A resumed job must already own the exact template for its chosen mirror.
    /// An older template or the WSL default file requires a new transaction.
    pub(super) fn needs_reconcile(
        &self,
        uid: u32,
        code: &str,
        components: &[String],
        source: AptSource,
        target: &str,
    ) -> Result<bool> {
        self.recover(uid)?;
        let managed = self.apt.join("sources.list.d").join(sources::MANAGED);
        let current = read(&managed, uid)?.ok_or_else(|| io::Error::other(SourceConflict))?;
        safe(wslctl_protocol::matches_apt_sources(
            &current.text,
            source,
            code,
            components,
        ))?;
        let present = read(&self.path(DEFAULT)?, uid)?.is_some();
        Ok(present || current.text != target)
    }

    pub(super) fn commit(
        &self,
        uid: u32,
        code: &str,
        components: &[String],
        target: &str,
        preflight: impl FnOnce() -> Result<()>,
        refresh: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.recover(uid)?;
        let default = read(&self.path(DEFAULT)?, uid)?;
        detail(if default.is_some() {
            "apt-default-found"
        } else {
            "apt-default-absent"
        });
        let changes = self.changes(uid, code, components, target)?;
        safe(
            changes
                .iter()
                .find(|c| c.name == DEFAULT)
                .and_then(|c| c.before.as_ref())
                == default.as_ref(),
        )?;
        preflight()?;
        safe(self.changes(uid, code, components, target)? == changes)?;
        if changes.is_empty() {
            refresh()?;
            return safe(self.changes(uid, code, components, target)?.is_empty());
        }
        detail("apt-backup");
        if !self.history.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&self.history)?;
        }
        owned_dir(&self.history, uid)?;
        let body = serde_json::to_string(&changes)?;
        safe(body.len() <= 1 << 20)?;
        let mut saved = tempfile::Builder::new()
            .prefix("sources-")
            .suffix(".json")
            .tempfile_in(&self.history)?;
        saved.write_all(body.as_bytes())?;
        saved.as_file().sync_all()?;
        saved.keep().map_err(|e| e.error)?;
        let journal = self.history.join("pending.json");
        atomic_write(
            &journal,
            &File {
                text: body,
                mode: 0o600,
            },
            false,
        )?;
        fs::File::open(&self.history)?.sync_all()?;
        detail("apt-backed-up");
        let attempt = (|| {
            detail("apt-commit");
            for c in &changes {
                let path = self.path(&c.name)?;
                safe(read(&path, uid)? == c.before)?;
                if let Some(after) = &c.after {
                    atomic_write(&path, after, c.before.is_some())?;
                } else {
                    safe(c.name == DEFAULT && c.before.is_some())?;
                    fs::remove_file(&path)?;
                    detail("apt-default-removed");
                }
            }
            refresh()?;
            for c in &changes {
                safe(read(&self.path(&c.name)?, uid)? == c.after)?;
            }
            safe(self.changes(uid, code, components, target)?.is_empty())?;
            self.clear_journal()?;
            detail("apt-committed");
            Ok(())
        })();
        if attempt.is_err() {
            self.rollback(uid, &changes)
                .map_err(|_| io::Error::other(SourceRollback))?;
        }
        attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wslctl_protocol::AptKeyring;
    fn setup() -> (tempfile::TempDir, Plan, u32, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let uid = dir.path().metadata().unwrap().uid();
        let p = Plan {
            apt: dir.path().join("apt"),
            history: dir.path().join("backups"),
        };
        fs::create_dir_all(p.apt.join("sources.list.d")).unwrap();
        for folder in [p.apt.clone(), p.apt.join("sources.list.d")] {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(
            p.apt.join("sources.list"),
            "deb http://deb.debian.org/debian trixie main\n",
        )
        .unwrap();
        fs::set_permissions(
            p.apt.join("sources.list"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let components = Catalog::embedded().unwrap().base.items[0]
            .components
            .clone();
        (dir, p, uid, components)
    }
    #[test]
    fn rollback_and_retry_preserve_originals_and_skip_repeated_changes() {
        let (_dir, p, uid, parts) = setup();
        let target =
            sources::render(AptSource::Ustc, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        let original = fs::read(p.apt.join("sources.list")).unwrap();
        let managed = p.apt.join("sources.list.d/wslctl.sources");
        let err = p
            .commit(
                uid,
                "trixie",
                &parts,
                &target,
                || Ok(()),
                || Err(io::Error::other(AptIssue::Network)),
            )
            .unwrap_err();
        assert_eq!(issue(&err), Some(AptIssue::Network));
        assert_eq!(fs::read(p.apt.join("sources.list")).unwrap(), original);
        assert!(!managed.exists());
        for _ in 0..2 {
            p.commit(uid, "trixie", &parts, &target, || Ok(()), || Ok(()))
                .unwrap();
            assert_eq!(fs::read_to_string(&managed).unwrap(), target);
        }
        assert_eq!(p.history.read_dir().unwrap().count(), 2);
        let official = sources::render(
            AptSource::Official,
            "trixie",
            &parts,
            false,
            AptKeyring::Pgp,
        )
        .unwrap();
        p.commit(uid, "trixie", &parts, &official, || Ok(()), || Ok(()))
            .unwrap();
        assert_eq!(fs::read_to_string(&managed).unwrap(), official);
    }
    #[test]
    fn interrupted_source_commit_recovers_only_previous_changes() {
        let (_dir, p, uid, parts) = setup();
        let target =
            sources::render(AptSource::Ustc, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        let original = fs::read(p.apt.join("sources.list")).unwrap();
        p.commit(uid, "trixie", &parts, &target, || Ok(()), || Ok(()))
            .unwrap();
        let backup = p
            .history
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let pending = p.history.join("pending.json");
        fs::copy(&backup, &pending).unwrap();
        p.recover(uid).unwrap();
        assert_eq!(fs::read(p.apt.join("sources.list")).unwrap(), original);
        assert!(!pending.exists() && backup.exists());
        assert!(!p.apt.join("sources.list.d/wslctl.sources").exists());
    }
    #[test]
    fn symlink_and_external_edits_fail_closed() {
        let (dir, p, uid, parts) = setup();
        let link = p.apt.join("sources.list.d/other.sources");
        let target =
            sources::render(AptSource::Ustc, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), &link).unwrap();
        assert!(
            p.commit(uid, "trixie", &parts, &target, || Ok(()), || panic!())
                .is_err()
        );
        fs::remove_file(link).unwrap();
        let managed = p.apt.join("sources.list.d/wslctl.sources");
        let err = p
            .commit(
                uid,
                "trixie",
                &parts,
                &target,
                || Ok(()),
                || {
                    fs::write(&managed, "outside edit")?;
                    Err(io::Error::other(AptIssue::Integrity))
                },
            )
            .unwrap_err();
        assert_eq!(issue(&err), Some(SourceRollback));
        assert_eq!(fs::read_to_string(&managed).unwrap(), "outside edit");
        assert!(p.recover(uid).is_err());
    }

    fn fixture(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> Result<()> {
        fs::write(path.as_ref(), data)?;
        fs::set_permissions(path.as_ref(), fs::Permissions::from_mode(0o600))
    }
    const WSL: &str = "Types: deb\nURIs: https://deb.debian.org/debian\nSuites: trixie trixie-updates trixie-backports\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n\nTypes: deb\nURIs: https://security.debian.org/debian-security\nSuites: trixie-security\nComponents: main\n";
    const RESIDUE: &str = "Types: deb\nURIs: https://deb.debian.org/debian\nSuites: trixie-backports\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n\n# wslctl: Types: deb\n# wslctl: URIs: https://security.debian.org/debian-security\n# wslctl: Suites: trixie-security\n";

    #[test]
    fn default_file_is_removed_after_preflight_including_previous_backports() {
        for source in [AptSource::Ustc, AptSource::Official] {
            for sample in [WSL, RESIDUE] {
                let (_dir, p, uid, parts) = setup();
                let file = p.apt.join(DEFAULT);
                let third = p.apt.join("sources.list.d/local.sources");
                let other = "Types: deb\nURIs: https://other.example/debian\nSuites: stable\nComponents: main";
                fixture(&file, sample).unwrap();
                fixture(&third, other).unwrap();
                let target =
                    sources::render(source, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
                let managed = p.apt.join("sources.list.d/wslctl.sources");
                p.commit(
                    uid,
                    "trixie",
                    &parts,
                    &target,
                    || {
                        assert_eq!(fs::read_to_string(&file)?, sample);
                        assert!(!p.history.exists());
                        Ok(())
                    },
                    || {
                        assert!(!file.exists());
                        assert!(p.history.join("pending.json").exists());
                        assert_eq!(fs::read_to_string(&managed)?, target);
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(fs::read_to_string(&third).unwrap(), other);
                assert!(
                    !p.needs_reconcile(uid, "trixie", &parts, source, &target)
                        .unwrap()
                );
                p.commit(uid, "trixie", &parts, &target, || Ok(()), || Ok(()))
                    .unwrap();
                assert_eq!(p.history.read_dir().unwrap().count(), 1);
                let snapshot = p
                    .history
                    .read_dir()
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                let saved: Vec<Change> =
                    serde_json::from_slice(&fs::read(snapshot).unwrap()).unwrap();
                let old = saved.iter().find(|c| c.name == DEFAULT).unwrap();
                assert!(old.after.is_none());
                assert_eq!(old.before.as_ref().unwrap().text, sample);
            }
        }
    }

    #[test]
    fn failed_refresh_and_interrupted_switch_restore_contents_and_permissions() {
        let (_dir, p, uid, parts) = setup();
        let file = p.apt.join(DEFAULT);
        fixture(&file, RESIDUE).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let old = read(&file, uid).unwrap();
        let source = AptSource::Ustc;
        let target = sources::render(source, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        let gpg = sources::render(source, "trixie", &parts, false, AptKeyring::Gpg).unwrap();
        let managed = p.apt.join("sources.list.d/wslctl.sources");
        fixture(&managed, &gpg).unwrap();
        assert!(
            p.needs_reconcile(uid, "trixie", &parts, source, &target)
                .unwrap()
        );
        assert!(
            p.needs_reconcile(uid, "trixie", &parts, AptSource::Official, &target)
                .is_err()
        );
        let err = p
            .commit(
                uid,
                "trixie",
                &parts,
                &target,
                || Ok(()),
                || {
                    assert!(!file.exists());
                    Err(io::Error::other(AptIssue::Integrity))
                },
            )
            .unwrap_err();
        assert_eq!(issue(&err), Some(AptIssue::Integrity));
        assert_eq!(read(&file, uid).unwrap(), old);
        assert_eq!(fs::read_to_string(&managed).unwrap(), gpg);
        let mut journal = vec![];
        p.commit(
            uid,
            "trixie",
            &parts,
            &target,
            || Ok(()),
            || {
                journal = fs::read(p.history.join("pending.json"))?;
                Ok(())
            },
        )
        .unwrap();
        assert!(!file.exists());
        fixture(p.history.join("pending.json"), journal).unwrap();
        p.recover(uid).unwrap();
        assert_eq!(read(&file, uid).unwrap(), old);
        assert_eq!(fs::read_to_string(&managed).unwrap(), gpg);
    }

    #[test]
    fn default_missing_after_commit_never_replaces_concurrent_edits_on_restore() {
        let (_dir, p, uid, parts) = setup();
        let file = p.apt.join(DEFAULT);
        fixture(&file, WSL).unwrap();
        let target =
            sources::render(AptSource::Ustc, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        let err = p
            .commit(
                uid,
                "trixie",
                &parts,
                &target,
                || Ok(()),
                || {
                    assert!(!file.exists());
                    fixture(&file, "outside edit")?;
                    Err(io::Error::other(AptIssue::Network))
                },
            )
            .unwrap_err();
        assert_eq!(issue(&err), Some(SourceRollback));
        assert!(p.history.join("pending.json").exists());
        assert!(p.recover(uid).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "outside edit");
    }

    #[test]
    fn reject_unsafe_default_without_deleting_or_backing_it_up() {
        let (_dir, p, uid, parts) = setup();
        let file = p.apt.join(DEFAULT);
        let target =
            sources::render(AptSource::Ustc, "trixie", &parts, false, AptKeyring::Pgp).unwrap();
        let blocked = || {
            let err = p
                .commit(uid, "trixie", &parts, &target, || panic!(), || panic!())
                .unwrap_err();
            assert_eq!(issue(&err), Some(SourceConflict));
            assert!(!p.history.exists());
        };
        std::os::unix::fs::symlink(p.apt.join("sources.list"), &file).unwrap();
        blocked();
        assert!(file.is_symlink());
        fs::remove_file(&file).unwrap();
        fs::hard_link(p.apt.join("sources.list"), &file).unwrap();
        blocked();
        fs::remove_file(&file).unwrap();
        for sample in [
            WSL.replace("trixie-security", "bookworm-security"),
            WSL.replace("security.debian.org", "outside.example"),
            format!("{WSL}\ninvalid"),
        ] {
            fixture(&file, &sample).unwrap();
            blocked();
            assert_eq!(fs::read_to_string(&file).unwrap(), sample);
        }
        fixture(&file, WSL).unwrap();
        p.commit(
            uid,
            "trixie",
            &parts,
            &target,
            || Err(io::Error::other(AptIssue::Integrity)),
            || panic!(),
        )
        .unwrap_err();
        assert_eq!(fs::read_to_string(&file).unwrap(), WSL);
        p.commit(
            uid,
            "trixie",
            &parts,
            &target,
            || fixture(&file, RESIDUE),
            || panic!(),
        )
        .unwrap_err();
        assert_eq!(fs::read_to_string(&file).unwrap(), RESIDUE);
        assert!(!p.history.exists());
    }
}
