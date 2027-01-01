//! Only an explicit confirmation may replace an unfinished task. The Windows
//! caller checks the SID, registration, directory and guest while holding Store.
use super::*;
use std::io::Write;
use wslctl_engine::AptSource;

impl Task {
    pub fn migrating_configuration(&self) -> bool {
        matches!(
            self.version.as_str(),
            "3.0.0-alpha.23" | "3.0.0-alpha.24" | "3.0.0-alpha.25" | "0.1.0-rc.1"
        ) && self.guest_step == Some(GuestStep::Configure)
    }
    /// The original version is still present on a migration candidate. Only
    /// alpha.17 needs a new APT choice. An older online selection remains
    /// a preference. Deployment always refreshes it before registration.
    pub fn migrated(&self, source: AptSource) -> Result<Self, Error> {
        let compatible = match self.version.as_str() {
            "3.0.0-alpha.17" | "3.0.0-alpha.18" => {
                self.phase == Phase::Import && self.distribution.is_none()
            }
            "3.0.0-alpha.19" | "3.0.0-alpha.20" | "3.0.0-alpha.21" | "3.0.0-alpha.22"
            | "3.0.0-alpha.23" | "3.0.0-alpha.24" | "3.0.0-alpha.25" | "0.1.0-rc.1" => {
                matches!(self.phase, Phase::Runtime | Phase::Import)
                    || (self.phase == Phase::Verify
                        && (self.guest_step == Some(GuestStep::Prepare)
                            || self.migrating_configuration())
                        && self.distribution.is_some()
                        && self.base_user.is_some()
                        && self.runtime.is_some_and(|v| v[0] > 0))
            }
            _ => false,
        };
        // Source overrides and per-component recovery choices date from alpha.24.
        let supports_choices = matches!(
            self.version.as_str(),
            "3.0.0-alpha.24" | "3.0.0-alpha.25" | "0.1.0-rc.1"
        );
        let saved_choices =
            supports_choices && self.migrating_configuration() && self.phase == Phase::Verify;
        if !self.software.apt_attempts.is_empty()
            || !self.software.legacy_services()
            || self.release_confirmed
            || self.runtime_update.is_some()
            || (!supports_choices && !self.software.sources.is_empty())
            || (!saved_choices
                && (!self.software.deferred.is_empty()
                    || !self.software.deferred_reasons.is_empty()
                    || !self.software.offline.is_empty()
                    || !self.software.cached_packages.is_empty()
                    || !self.software.baseline.is_empty()
                    || !self.software.rechecked.is_empty()
                    || self.software.pending))
            || !compatible
            || (self.phase == Phase::Runtime && self.runtime.is_some())
            || (self.phase == Phase::Import && self.runtime.is_none_or(|v| v[0] == 0))
            || self.reboot_boot_time.is_some()
            || self.started_ns == 0
            || self.software.ohmyzsh.is_some()
            || self.version == "3.0.0-alpha.17" && self.software.apt_source != AptSource::Keep
            || !self.software.selection.has("git")
                && (!self.software.protected.is_empty() || self.software.fallback)
            || self.base_user.is_none() && self.software != Software::default()
        {
            return Err(Error::Conflict);
        }
        let mut next = self.clone();
        if let Some(user) = &self.base_user {
            wslctl_engine::validate_user_syntax(user).map_err(|_| Error::Conflict)?;
            if self.version == "3.0.0-alpha.17" {
                next.software.apt_source = source;
            }
        }
        next.version = env!("CARGO_PKG_VERSION").to_owned();
        next.validate(&self.owner)?;
        Ok(next)
    }

    pub fn allowed_changes(&self) -> (bool, bool) {
        let can_change = self.phase == Phase::Verify
            && self.base_user.is_some()
            && self.guest_step != Some(GuestStep::Check)
            && self.software.ohmyzsh.is_none();
        (
            can_change,
            can_change
                && matches!(self.guest_step, None | Some(GuestStep::Prepare))
                && !self.software.pending,
        )
    }

    /// The caller has checked that no formal account binding exists. Do not
    /// transfer any personal choices, including Git identity, to a receipt.
    pub fn distribution_only(&self) -> Result<Self, Error> {
        self.validate(&self.owner)?;
        if !self.allowed_changes().1 {
            return Err(Error::Conflict);
        }
        let mut next = self.clone();
        next.phase = Phase::Complete;
        next.guest_step = None;
        next.base_user = None;
        next.software = Software::default();
        next.validate(&self.owner)?;
        Ok(next)
    }

    pub fn revised(&self, source: Option<AptSource>, user: Option<&str>) -> Result<Self, Error> {
        self.validate(&self.owner)?;
        let (change_source, change_name) = self.allowed_changes();
        if source.is_some() == user.is_some()
            || source.is_some() && !change_source
            || user.is_some() && !change_name
        {
            return Err(Error::Conflict);
        }
        let mut next = self.clone();
        if let Some(user) = user {
            wslctl_engine::validate_new_user(user).map_err(|_| Error::Conflict)?;
            next.base_user = Some(user.to_owned());
        }
        if let Some(source) = source {
            if next.software.apt_source == source {
                return Err(Error::Conflict);
            }
            next.software.apt_source = source;
            if next.guest_step == Some(GuestStep::Configure) {
                next.guest_step = Some(GuestStep::Prepare);
            }
        }
        if next == *self {
            return Err(Error::Conflict);
        }
        next.validate(&self.owner)?;
        Ok(next)
    }
}

impl Store {
    pub fn commit_revision(
        &self,
        original: &Task,
        source: Option<AptSource>,
        user: Option<&str>,
    ) -> Result<(), Error> {
        let next = original.revised(source, user)?;
        if self.pending(&original.owner)?.as_ref() != Some(original) {
            return Err(Error::Conflict);
        }
        self.save(&next)
    }

    /// Read exact legacy task records, retaining the original
    /// version until the caller has rechecked the proposed replacement.
    fn legacy_import(path: &Path, owner: &str) -> Result<(Vec<u8>, Task), Error> {
        if path.file_name().and_then(|n| n.to_str()) != Some("pending.json")
            || !path.symlink_metadata().map_err(Error::Io)?.is_file()
        {
            return Err(Error::Conflict);
        }
        let mut bytes = Vec::new();
        File::open(path)
            .map_err(Error::Io)?
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(Error::Io)?;
        if bytes.len() > 65536 {
            return Err(Error::State);
        }
        let t: Task = serde_json::from_slice(&bytes).map_err(|_| Error::State)?;
        let original: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| Error::State)?;
        if original != serde_json::to_value(&t).map_err(|_| Error::State)? || t.owner != owner {
            return Err(Error::Conflict);
        }
        t.migrated(AptSource::Keep)?;
        Ok((bytes, t))
    }

    pub fn migration_candidate(path: &Path, owner: &str) -> Result<Task, Error> {
        Self::legacy_import(path, owner).map(|(_, t)| t)
    }

    /// Stage a byte-for-byte backup first. If any operation fails the live
    /// legacy task stays in place. The caller has already vetted archive.
    pub fn migrate_import(
        &self,
        original: &Task,
        source: AptSource,
        archive: &Path,
    ) -> Result<(), Error> {
        let path = self.dir.join("pending.json");
        let (bytes, current) = Self::legacy_import(&path, &original.owner)?;
        if &current != original {
            return Err(Error::Conflict);
        }
        let next = current.migrated(source)?;
        let prefix = match current.version.as_str() {
            "3.0.0-alpha.17" => "alpha17-",
            "3.0.0-alpha.18" => "alpha18-",
            "3.0.0-alpha.19" => "alpha19-",
            "3.0.0-alpha.20" => "alpha20-",
            "3.0.0-alpha.21" => "alpha21-",
            "3.0.0-alpha.22" => "alpha22-",
            "3.0.0-alpha.23" => "alpha23-",
            "3.0.0-alpha.24" => "alpha24-",
            "3.0.0-alpha.25" => "alpha25-",
            "0.1.0-rc.1" => "rc1-",
            _ => return Err(Error::Conflict),
        };
        fs::create_dir_all(archive).map_err(Error::Io)?;
        let dest = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(archive)
            .map_err(Error::Io)?;
        {
            let mut file = File::create_new(dest.path().join("pending.json")).map_err(Error::Io)?;
            file.write_all(&bytes).map_err(Error::Io)?;
            file.sync_all().map_err(Error::Io)?;
        }
        if Self::legacy_import(&path, &original.owner)?.0 != bytes {
            return Err(Error::Conflict);
        }
        self.save(&next)?;
        let _ = dest.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn before_install() -> Task {
        let mut t = Task::new(
            Target {
                distro: "Demo".into(),
                location: r"D:\WSL\Demo".into(),
            },
            "alice".into(),
        );
        t.version = "3.0.0-alpha.17".into();
        t.phase = Phase::Import;
        t.runtime = Some([3, 0, 5]);
        t.base_user = Some("dev".into());
        t
    }

    #[test]
    fn alpha17_migration_rejects_foreign_registered_or_unexpected_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        let t = before_install();
        let original = serde_json::to_value(&t).unwrap();
        fs::write(&path, original.to_string()).unwrap();
        assert!(Store::read(&path, "alice").is_err());
        assert!(Store::migration_candidate(&path, "bob").is_err());
        let candidate = Store::migration_candidate(&path, "alice").unwrap();
        assert_eq!(candidate.started_ns(), t.started_ns());
        assert_eq!(candidate.software.apt_source, AptSource::Keep);
        for (field, value) in [
            ("version", json!("3.0.0-alpha.16")),
            ("version", json!("0.1.0-rc.2")),
            ("version", json!(env!("CARGO_PKG_VERSION"))),
            ("phase", json!("Features")),
            ("phase", json!("Runtime")),
            ("guest_step", json!("Prepare")),
            ("registration", json!("already registered")),
            ("codename", json!("trixie")),
            ("version_id", json!(null)),
            ("distribution", json!("Debian")),
            ("distribution", json!(null)),
            ("runtime", json!(null)),
            ("runtime", json!([0, 0, 0])),
            ("reboot_boot_time", json!(42)),
            ("base_user", json!("root")),
            ("started_ns", json!(0)),
            ("other", json!(true)),
        ] {
            let mut altered = original.clone();
            altered[field] = value;
            fs::write(&path, altered.to_string()).unwrap();
            assert!(
                Store::migration_candidate(&path, "alice").is_err(),
                "{field}"
            );
        }
        for (field, value) in [
            ("apt_source", json!("keep")),
            ("apt_source", json!("ustc")),
            ("pending", json!(true)),
            ("protected", json!([5])),
            ("fallback", json!(true)),
            ("ohmyzsh", json!("unknown")),
            ("future", json!(true)),
        ] {
            let mut altered = original.clone();
            altered["software"][field] = value;
            fs::write(&path, altered.to_string()).unwrap();
            assert!(
                Store::migration_candidate(&path, "alice").is_err(),
                "{field}"
            );
        }
        let mut t = before_install();
        t.software.selection = wslctl_engine::Selection::parse("git").unwrap();
        fs::write(&path, serde_json::to_vec(&t).unwrap()).unwrap();
        assert!(Store::migration_candidate(&path, "alice").is_err());
        let mut huge = original.to_string();
        huge.push_str(&" ".repeat(65536));
        fs::write(&path, huge).unwrap();
        assert!(Store::migration_candidate(&path, "alice").is_err());
    }

    #[test]
    fn migration_keeps_original_until_backup_and_revalidation_succeed() {
        for windows_only in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::lock(dir.path()).unwrap();
            let path = dir.path().join("pending.json");
            let archive = dir.path().join("archive");
            let mut t = before_install();
            if windows_only {
                t.base_user = None;
            } else {
                t.software.selection = wslctl_engine::Selection::parse("git,zsh").unwrap();
                t.software.protected = vec![4, 5, 6];
            }
            let bytes = serde_json::to_vec_pretty(&t).unwrap();
            fs::write(&path, &bytes).unwrap();
            let candidate = Store::migration_candidate(&path, "alice").unwrap();
            let mut stale = candidate.clone();
            stale.started_ns += 1;
            assert!(
                store
                    .migrate_import(&stale, AptSource::Ustc, &archive)
                    .is_err()
            );
            assert!(!archive.exists());
            assert!(
                store
                    .migrate_import(&candidate, AptSource::Ustc, &path)
                    .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
            store
                .migrate_import(&candidate, AptSource::Ustc, &archive)
                .unwrap();
            let saved = store.pending("alice").unwrap().unwrap();
            let mut expected = candidate.clone();
            expected.version = env!("CARGO_PKG_VERSION").to_owned();
            if !windows_only {
                expected.software.apt_source = AptSource::Ustc;
            }
            assert_eq!(saved, expected);
            assert!(
                store
                    .migrate_import(&candidate, AptSource::Official, &archive)
                    .is_err()
            );
            let mut files = archive.read_dir().unwrap();
            let folder = files.next().unwrap().unwrap();
            assert!(folder.file_name().to_str().unwrap().starts_with("alpha17-"));
            let backup = folder.path().join("pending.json");
            assert!(files.next().is_none());
            assert_eq!(fs::read(backup).unwrap(), bytes);
        }
    }

    #[test]
    fn alpha18_migration_is_unselected_and_preserves_existing_source_and_identity() {
        for original_source in [AptSource::Ustc, AptSource::Official, AptSource::Keep] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::lock(dir.path()).unwrap();
            let path = dir.path().join("pending.json");
            let archive = dir.path().join("archive");
            let mut t = before_install();
            t.version = "3.0.0-alpha.18".into();
            t.software.apt_source = original_source;
            if original_source == AptSource::Keep {
                t.base_user = None;
            } else {
                t.software.selection = wslctl_engine::Selection::parse("git,zsh").unwrap();
                t.software.protected = vec![4, 5, 6];
                t.software.fallback = true;
            }
            let bytes = serde_json::to_vec_pretty(&t).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert!(Store::pending(&store, "alice").is_err());
            assert!(Store::migration_candidate(&path, "bob").is_err());
            let candidate = Store::migration_candidate(&path, "alice").unwrap();
            let requested = if original_source == AptSource::Ustc {
                AptSource::Official
            } else {
                AptSource::Ustc
            };
            let next = candidate.migrated(requested).unwrap();
            assert_eq!(next.distribution, None);
            assert_eq!(next.software, t.software);
            assert_eq!(next.started_ns(), t.started_ns());
            for (field, value) in [
                ("distribution", json!("Debian-13")),
                ("distribution", json!(null)),
                ("guest_step", json!("Prepare")),
                ("reboot_boot_time", json!(42)),
                ("registration", json!("already registered")),
                ("version_id", json!("13")),
                ("phase", json!("Inspect")),
                ("extra", json!(true)),
            ] {
                let mut altered = serde_json::to_value(&t).unwrap();
                altered[field] = value;
                fs::write(&path, altered.to_string()).unwrap();
                assert!(
                    Store::migration_candidate(&path, "alice").is_err(),
                    "{field}"
                );
                assert!(
                    store
                        .migrate_import(&candidate, requested, &archive)
                        .is_err()
                );
                assert!(!archive.exists());
            }
            fs::write(&path, &bytes).unwrap();
            store
                .migrate_import(&candidate, requested, &archive)
                .unwrap();
            assert_eq!(store.pending("alice").unwrap(), Some(next));
            let folder = archive.read_dir().unwrap().next().unwrap().unwrap();
            assert!(folder.file_name().to_str().unwrap().starts_with("alpha18-"));
            assert_eq!(fs::read(folder.path().join("pending.json")).unwrap(), bytes);
        }
    }

    #[test]
    fn alpha19_runtime_and_import_resume_only_before_registration() {
        for phase in [Phase::Runtime, Phase::Import] {
            let mut task = before_install();
            task.version = "3.0.0-alpha.19".into();
            task.phase = phase.clone();
            if phase == Phase::Runtime {
                task.runtime = None;
            }
            task.distribution = Some("Debian-13".into());
            task.software.apt_source = AptSource::Official;
            let dir = tempfile::tempdir().unwrap();
            let store = Store::lock(dir.path()).unwrap();
            let path = dir.path().join("pending.json");
            let archive = dir.path().join("archive");
            let bytes = serde_json::to_vec(&task).unwrap();
            fs::write(&path, &bytes).unwrap();
            let candidate = Store::migration_candidate(&path, "alice").unwrap();
            assert!(Store::migration_candidate(&path, "bob").is_err());
            store
                .migrate_import(&candidate, AptSource::Ustc, &archive)
                .unwrap();
            let saved = store.pending("alice").unwrap().unwrap();
            assert_eq!(saved.distribution, task.distribution);
            assert_eq!(saved.target, task.target);
            assert_eq!(saved.software, task.software);
            assert_eq!(saved.phase, phase);
            let backup = archive
                .read_dir()
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
                .join("pending.json");
            assert_eq!(fs::read(backup).unwrap(), bytes);
            task.reboot_boot_time = Some(123);
            assert!(task.migrated(AptSource::Keep).is_err());
            task.reboot_boot_time = None;
            task.registration = Some("foreign".into());
            assert!(task.migrated(AptSource::Keep).is_err());
            task.registration = None;
            task.distribution = Some("Ubuntu".into());
            assert!(task.migrated(AptSource::Keep).is_err());
        }
    }
    #[test]
    fn registered_prepare_migration_preserves_original_then_can_finish_without_personal_setup() {
        for version in [
            "3.0.0-alpha.19",
            "3.0.0-alpha.20",
            "3.0.0-alpha.21",
            "3.0.0-alpha.22",
            "3.0.0-alpha.23",
            "3.0.0-alpha.24",
            "3.0.0-alpha.25",
            "0.1.0-rc.1",
        ] {
            let mut task = before_install();
            task.version = version.into();
            task.phase = Phase::Verify;
            task.registration = Some("{12345678-1234-5678-9abc-123456789abc}".into());
            task.distribution = Some("Debian".into());
            task.version_id = Some("13".into());
            task.codename = Some("trixie".into());
            task.guest_step = Some(GuestStep::Prepare);
            task.software.apt_source = AptSource::Ustc;
            let dir = tempfile::tempdir().unwrap();
            let store = Store::lock(dir.path()).unwrap();
            let path = dir.path().join("pending.json");
            let bytes = serde_json::to_vec(&task).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert!(Store::migration_candidate(&path, "bob").is_err());
            let candidate = Store::migration_candidate(&path, "alice").unwrap();
            let archive = dir.path().join("archive");
            store
                .migrate_import(&candidate, AptSource::Keep, &archive)
                .unwrap();
            let backup = archive
                .read_dir()
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path()
                .join("pending.json");
            assert_eq!(fs::read(backup).unwrap(), bytes);
            let next = store.pending("alice").unwrap().unwrap();
            assert_eq!(next.registration, task.registration);
            assert_eq!(next.software, task.software);
            assert_eq!(
                next.revised(None, Some("dev2"))
                    .unwrap()
                    .base_user
                    .as_deref(),
                Some("dev2")
            );
            let receipt = next.distribution_only().unwrap();
            assert_eq!(receipt.software, Software::default());
            assert!(receipt.base_user.is_none() && receipt.guest_step.is_none());
            store.complete(&receipt).unwrap();
            assert!(store.pending("alice").unwrap().is_none());
            for step in [GuestStep::Base, GuestStep::Configure, GuestStep::Check] {
                let mut late = next.clone();
                late.guest_step = Some(step.clone());
                assert!(late.distribution_only().is_err());
                assert!(late.revised(None, Some("dev2")).is_err());
                late.version = version.into();
                assert_eq!(
                    late.migrated(AptSource::Keep).is_ok(),
                    matches!(
                        version,
                        "3.0.0-alpha.23" | "3.0.0-alpha.24" | "3.0.0-alpha.25" | "0.1.0-rc.1"
                    ) && step == GuestStep::Configure
                );
            }
            task.registration = None;
            assert!(task.migrated(AptSource::Keep).is_err());
        }
    }
    #[test]
    fn alpha25_configure_preserves_the_bound_installation_and_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("pending.json");
        let archive = dir.path().join("archive");
        let mut task = before_install();
        task.version = "3.0.0-alpha.25".into();
        task.phase = Phase::Verify;
        task.registration = Some("{12345678-1234-5678-9abc-123456789abc}".into());
        task.distribution = Some("Debian".into());
        task.version_id = Some("13".into());
        task.codename = Some("trixie".into());
        task.guest_step = Some(GuestStep::Configure);
        task.software.selection = wslctl_engine::Selection::parse("git,zsh,fnm,upgrade").unwrap();
        task.software.protected = vec![1, 2, 3];
        task.software.apt_source = AptSource::Ustc;
        task.software.sources.fnm = Some("github".into());
        task.software.rechecked.insert("git".into());
        let bytes = serde_json::to_vec_pretty(&task).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(Store::read(&path, "alice").is_err());
        assert!(Store::migration_candidate(&path, "bob").is_err());
        let candidate = Store::migration_candidate(&path, "alice").unwrap();
        store
            .migrate_import(&candidate, AptSource::Official, &archive)
            .unwrap();
        task.version = env!("CARGO_PKG_VERSION").into();
        assert_eq!(store.pending("alice").unwrap(), Some(task));
        let backup = archive.read_dir().unwrap().next().unwrap().unwrap();
        assert!(backup.file_name().to_str().unwrap().starts_with("alpha25-"));
        assert_eq!(fs::read(backup.path().join("pending.json")).unwrap(), bytes);
        assert!(
            store
                .migrate_import(&candidate, AptSource::Ustc, &archive)
                .is_err()
        );
    }

    #[test]
    fn component_choices_require_a_compatible_bound_configuration() {
        let mut task = before_install();
        task.version = "3.0.0-alpha.24".into();
        task.phase = Phase::Verify;
        task.registration = Some("{12345678-1234-5678-9abc-123456789abc}".into());
        task.distribution = Some("Debian".into());
        task.version_id = Some("13".into());
        task.codename = Some("trixie".into());
        task.guest_step = Some(GuestStep::Configure);
        task.software.rechecked.insert("apt".into());
        assert_eq!(
            task.migrated(AptSource::Ustc).unwrap().software,
            task.software
        );
        task.guest_step = Some(GuestStep::Prepare);
        assert!(task.migrated(AptSource::Ustc).is_err());
        task.guest_step = Some(GuestStep::Configure);
        task.version = "3.0.0-alpha.23".into();
        assert!(task.migrated(AptSource::Keep).is_err());
    }

    #[test]
    fn migration_rechecks_original_version_before_creating_any_backup() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("pending.json");
        let archive = dir.path().join("archive");
        let mut task = before_install();
        task.base_user = None;
        fs::write(&path, serde_json::to_vec(&task).unwrap()).unwrap();
        let original = Store::migration_candidate(&path, "alice").unwrap();
        task.version = "3.0.0-alpha.18".into();
        let replaced = serde_json::to_vec(&task).unwrap();
        fs::write(&path, &replaced).unwrap();
        assert!(
            store
                .migrate_import(&original, AptSource::Keep, &archive)
                .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), replaced);
        assert!(!archive.exists());
    }

    #[test]
    fn alpha18_upgrade_only_accepts_original_release_and_source() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("instance-Demo.json");
        let mut task = before_install();
        task.version = "3.0.0-alpha.18".into();
        task.phase = Phase::Complete;
        task.registration = Some("registered".into());
        task.codename = Some("trixie".into());
        task.version_id = Some("13".into());
        task.software.apt_source = AptSource::Official;
        task.software.selection = wslctl_engine::Selection::parse("git").unwrap();
        task.software.pending = true;
        assert!(task.matches_completed("alice", "Demo", "registered"));
        let mut incoherent = task.clone();
        incoherent.base_user = None;
        assert!(!incoherent.matches_completed("alice", "Demo", "registered"));
        for (field, value) in [
            ("version_id", json!(null)),
            ("distribution", json!("Debian")),
            ("distribution", json!(null)),
        ] {
            let mut forged = serde_json::to_value(&task).unwrap();
            forged[field] = value;
            fs::write(&path, forged.to_string()).unwrap();
            assert!(Store::upgrade_preview(&path, "alice").is_err());
            assert!(Store::read(&path, "alice").is_err());
            if let Ok(parsed) = serde_json::from_value::<Task>(forged) {
                assert!(!parsed.matches_completed("alice", "Demo", "registered"));
            }
        }
        let mut missing = task.clone();
        missing.version_id = None;
        fs::write(&path, serde_json::to_vec(&missing).unwrap()).unwrap();
        assert!(Store::upgrade_candidate(&path, "alice").is_err());
        let bytes = serde_json::to_vec(&task).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(matches!(Store::read(&path, "alice"), Err(Error::Conflict)));
        let (next, version) = Store::upgrade_preview(&path, "alice").unwrap();
        assert_eq!(version, task.version);
        assert_eq!(next.version_id, task.version_id);
        assert_eq!(next.software, task.software);
        let mut altered = next.clone();
        altered.version_id = Some("14".into());
        assert!(store.commit_upgrade(&altered).is_err());
        altered = next.clone();
        altered.software.apt_source = AptSource::Ustc;
        assert!(store.commit_upgrade(&altered).is_err());
        altered = next.clone();
        altered.distribution = Some("Debian".into());
        assert!(store.commit_upgrade(&altered).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        store.commit_upgrade(&next).unwrap();
        assert_eq!(Store::read(&path, "alice").unwrap(), Some(next));
    }

    #[test]
    fn revision_is_bound_to_the_saved_step_and_does_not_drop_guest_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let mut task = before_install();
        task.version = env!("CARGO_PKG_VERSION").into();
        assert!(task.revised(Some(AptSource::Official), None).is_err());
        task.phase = Phase::Inspect;
        task.distribution = Some("Debian-13".into());
        assert!(task.validate("alice").is_err());
        task.registration = Some("registered".into());
        task.validate("alice").unwrap();
        assert_eq!(task.allowed_changes(), (false, false));
        task.codename = Some("trixie".into());
        assert!(task.validate("alice").is_err());
        task.phase = Phase::Verify;
        assert!(task.validate("alice").is_err());
        task.version_id = Some("13".into());
        assert_eq!(task.allowed_changes(), (true, true));
        task.guest_step = Some(GuestStep::Prepare);
        store.save(&task).unwrap();
        for name in ["dev", "sudo", "debian", ""] {
            assert!(store.commit_revision(&task, None, Some(name)).is_err());
        }
        assert!(
            store
                .commit_revision(&task, Some(AptSource::Keep), None)
                .is_err()
        );
        assert!(
            store
                .commit_revision(&task, Some(AptSource::Ustc), Some("newname"))
                .is_err()
        );
        assert_eq!(store.pending("alice").unwrap().unwrap(), task);
        store.commit_revision(&task, None, Some("newname")).unwrap();
        assert!(
            store
                .commit_revision(&task, Some(AptSource::Ustc), None)
                .is_err()
        );
        task.base_user = Some("newname".into());
        assert_eq!(store.pending("alice").unwrap().unwrap(), task);
        let expected = task.revised(Some(AptSource::Official), None).unwrap();
        task.guest_step = Some(GuestStep::Configure);
        store.save(&task).unwrap();
        assert!(
            store
                .commit_revision(&task, None, Some("different"))
                .is_err()
        );
        store
            .commit_revision(&task, Some(AptSource::Official), None)
            .unwrap();
        assert_eq!(store.pending("alice").unwrap().unwrap(), expected);
        task.guest_step = Some(GuestStep::Check);
        assert_eq!(task.allowed_changes(), (false, false));
        assert!(task.revised(Some(AptSource::Official), None).is_err());
    }

    #[test]
    fn alpha17_configured_receipt_requires_explicitly_verified_release() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("instance-Demo.json");
        let mut task = before_install();
        task.phase = Phase::Complete;
        task.base_user = Some("debian".into());
        task.registration = Some("registered".into());
        task.codename = Some("bookworm".into());
        fs::write(&path, serde_json::to_vec(&task).unwrap()).unwrap();
        assert!(Store::read(&path, "alice").is_err());
        let (mut next, version) = Store::upgrade_preview(&path, "alice").unwrap();
        assert_eq!(version, "3.0.0-alpha.17");
        assert!(store.commit_upgrade(&next).is_err());
        next.version_id = Some("12".into());
        store.commit_upgrade(&next).unwrap();
        assert_eq!(Store::read(&path, "alice").unwrap().as_ref(), Some(&next));
        assert!(next.matches_completed("alice", "Demo", "registered"));
        next.version_id = None;
        fs::write(&path, serde_json::to_vec(&next).unwrap()).unwrap();
        assert!(!next.matches_completed("alice", "Demo", "registered"));
        assert!(Store::read(&path, "alice").is_err());
    }
}
