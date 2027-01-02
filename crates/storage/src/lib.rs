//! A single serialized deployment per Windows account. Never store credentials.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use thiserror::Error;
mod revisions;

#[derive(Debug, Error)]
pub enum Error {
    #[error("无法访问任务目录或文件")]
    Io(io::Error),
    #[error("无法提交任务记录")]
    Commit(io::Error),
    #[error("任务状态不可用或已损坏")]
    State,
    #[error("已有运行中或待续装的任务")]
    Busy,
    #[error("用户、版本或安装计划不匹配")]
    Conflict,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub distro: String,
    pub location: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum GuestStep {
    Prepare,
    Base,
    Configure,
    Check,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Features,
    Runtime,
    Import,
    /// WSL returned a registration, but Debian has not been identified yet.
    Inspect,
    Verify,
    Complete,
}

/// Pending work after enabling the Windows features or installing WSL.
/// Verify is only set when --update itself has requested another reboot.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RuntimeUpdate {
    Required,
    Retry,
    Verify,
}

// The wire format is shared with older tools. A required product tag prevents
// copied task files from becoming eligible for resume, migration or upgrade.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
enum Product {
    #[serde(rename = "wslctl")]
    Wslctl,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    product: Product,
    #[serde(default)]
    pub software: Software,
    pub target: Target,
    /// Name confirmed from WSL's online list. An instance name, codename or
    /// an old receipt cannot establish which online entry was selected.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_string"
    )]
    pub distribution: Option<String>,
    pub phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest_step: Option<GuestStep>,
    #[serde(default)]
    pub base_user: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub release_confirmed: bool,
    owner: String,
    version: String,
    // Distinguish separate attempts with the same target and settings.
    #[serde(default)]
    started_ns: u64,
    pub registration: Option<String>,
    pub codename: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_string"
    )]
    pub version_id: Option<String>,
    pub runtime: Option<[u32; 3]>,
    pub reboot_boot_time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_update: Option<RuntimeUpdate>,
}

// Missing optional fields are allowed. Explicit null must not disguise a
// field that did not exist in the version that wrote an older receipt.
fn present_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

/// Syntax only. Membership must be checked against the system WSL online list.
pub fn valid_distribution(name: &str) -> bool {
    let Some((family, suffix)) = name.split_at_checked("Debian".len()) else {
        return false;
    };
    if name.len() > 64 || !family.eq_ignore_ascii_case("Debian") {
        return false;
    }
    let version = match suffix.as_bytes().first() {
        None => return true,
        Some(b'-' | b'_' | b'.') => &suffix[1..],
        Some(b'0'..=b'9') => suffix,
        _ => return false,
    };
    version
        .split(['.', '-', '_'])
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

impl Task {
    pub fn new(target: Target, owner: String) -> Self {
        Self {
            product: Product::Wslctl,
            target,
            distribution: None,
            software: Software::default(),
            owner,
            started_ns: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
            version: env!("CARGO_PKG_VERSION").into(),
            phase: Phase::Features,
            guest_step: None,
            base_user: None,
            release_confirmed: false,
            registration: None,
            codename: None,
            version_id: None,
            runtime: None,
            reboot_boot_time: None,
            runtime_update: None,
        }
    }
    pub fn started_ns(&self) -> u64 {
        self.started_ns
    }
    fn current_receipt_schema(&self) -> bool {
        self.version == env!("CARGO_PKG_VERSION")
            || wslctl_engine::compatible_previous_release(&self.version)
    }
    fn compatible_version(&self) -> bool {
        self.current_receipt_schema()
            || matches!(
                self.version.as_str(),
                "3.0.0-alpha.2"
                    | "3.0.0-alpha.3"
                    | "3.0.0-alpha.4"
                    | "3.0.0-alpha.5"
                    | "3.0.0-alpha.6"
                    | "3.0.0-alpha.7"
                    | "3.0.0-alpha.8"
                    | "3.0.0-alpha.9"
                    | "3.0.0-alpha.10"
                    | "3.0.0-alpha.11"
                    | "3.0.0-alpha.12"
                    | "3.0.0-alpha.13"
                    | "3.0.0-alpha.14"
                    | "3.0.0-alpha.15"
                    | "3.0.0-alpha.16"
                    | "3.0.0-alpha.17"
                    | "3.0.0-alpha.18"
                    | "3.0.0-alpha.19"
                    | "3.0.0-alpha.20"
                    | "3.0.0-alpha.21"
                    | "3.0.0-alpha.22"
                    | "3.0.0-alpha.23"
                    | "3.0.0-alpha.24"
                    | "3.0.0-alpha.25"
                    | "0.1.0-rc.1"
            )
    }
    /// Management may recognize completed receipts without upgrading the deployed agent.
    pub fn matches_completed(&self, owner: &str, name: &str, registration: &str) -> bool {
        self.compatible_version()
            && self.owner == owner
            && self.phase == Phase::Complete
            && self.target.distro == name
            && self.registration.as_deref() == Some(registration)
            && self.codename.as_deref().is_some_and(valid_codename)
            && self.recorded_release_valid()
            && self.runtime.is_some()
    }
    // Check the recorded schema before normalizing a legacy receipt's version.
    fn recorded_release_valid(&self) -> bool {
        if !self.distribution_valid() {
            return false;
        }
        if self.current_receipt_schema()
            || matches!(
                self.version.as_str(),
                "3.0.0-alpha.18"
                    | "3.0.0-alpha.19"
                    | "3.0.0-alpha.20"
                    | "3.0.0-alpha.21"
                    | "3.0.0-alpha.22"
                    | "3.0.0-alpha.23"
                    | "3.0.0-alpha.24"
                    | "3.0.0-alpha.25"
                    | "0.1.0-rc.1"
            )
        {
            self.version_id.as_deref().is_some_and(valid_version_id)
                && (self.base_user.is_some()
                    || self.software.apt_source == wslctl_engine::AptSource::Keep)
        } else {
            self.version_id.is_none() && self.software.apt_source == wslctl_engine::AptSource::Keep
        }
    }
    fn distribution_valid(&self) -> bool {
        self.distribution.as_deref().is_none_or(|name| {
            (self.current_receipt_schema()
                || matches!(
                    self.version.as_str(),
                    "3.0.0-alpha.19"
                        | "3.0.0-alpha.20"
                        | "3.0.0-alpha.21"
                        | "3.0.0-alpha.22"
                        | "3.0.0-alpha.23"
                        | "3.0.0-alpha.24"
                        | "3.0.0-alpha.25"
                        | "0.1.0-rc.1"
                ))
                && valid_distribution(name)
        })
    }
    pub fn validate(&self, owner: &str) -> Result<(), Error> {
        if self.release_confirmed && !matches!(self.phase, Phase::Verify | Phase::Complete)
            || !self.distribution_valid()
            || self.guest_step.is_some()
                && (self.phase != Phase::Verify || self.base_user.is_none())
            || self.phase == Phase::Complete && !self.software.protected.is_empty()
            || self.software.selection.has("git") && self.base_user.is_none()
            || self.phase != Phase::Complete
                && self.software.selection.has("git")
                && self.software.protected.is_empty()
            || !self.software.valid_choices()
            || self.software.pending && !self.software.selection.has("git")
        {
            return Err(Error::State);
        }
        if self.owner != owner || self.version != env!("CARGO_PKG_VERSION") {
            return Err(Error::Conflict);
        }
        let registered = matches!(self.phase, Phase::Inspect | Phase::Verify | Phase::Complete);
        let identified = matches!(self.phase, Phase::Verify | Phase::Complete);
        if self.runtime_update.is_some()
            && (!matches!(self.phase, Phase::Runtime | Phase::Features)
                || self.runtime_update == Some(RuntimeUpdate::Verify)
                    && (self.phase != Phase::Runtime
                        || self.runtime.is_some()
                        || self.reboot_boot_time.is_none()))
            || registered != self.registration.is_some()
            || registered && (self.runtime.is_none() || self.reboot_boot_time.is_some())
            || self.registration.as_deref() == Some("")
            || identified != self.codename.is_some()
            || self.codename.as_deref().is_some_and(|s| !valid_codename(s))
            || self
                .version_id
                .as_deref()
                .is_some_and(|s| !identified || !valid_version_id(s))
            || self.phase == Phase::Verify && self.version_id.is_none()
            || self.phase == Phase::Inspect && self.software.pending
            || self.base_user.is_none()
                && self.software.apt_source != wslctl_engine::AptSource::Keep
        {
            return Err(Error::State);
        }
        Ok(())
    }
}

pub fn valid_codename(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn valid_version_id(s: &str) -> bool {
    (1..=20).contains(&s.len())
        && s.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

pub struct Store {
    dir: PathBuf,
    _lock: File,
}
impl Store {
    pub fn read_lock(path: &Path) -> Result<File, Error> {
        let file = File::open(path).map_err(Error::Io)?;
        file.try_lock_shared().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        Ok(file)
    }
    pub fn lock(dir: &Path) -> Result<Self, Error> {
        fs::create_dir_all(dir).map_err(Error::Io)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("task.lock"))
            .map_err(Error::Io)?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        Ok(Self {
            dir: dir.into(),
            _lock: lock,
        })
    }
    fn load(path: &Path) -> Result<Option<Task>, Error> {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::Io(e)),
        };
        if file.metadata().map_err(Error::Io)?.len() > 65536 {
            return Err(Error::State);
        }
        serde_json::from_reader(file.take(65537))
            .map(Some)
            .map_err(|_| Error::State)
    }
    pub fn read(path: &Path, owner: &str) -> Result<Option<Task>, Error> {
        let Some(mut task) = Self::load(path)? else {
            return Ok(None);
        };
        if task.phase == Phase::Complete && !task.recorded_release_valid() {
            return Err(Error::State);
        }
        // Legacy import-only receipts have no installed agent to upgrade.
        if task.base_user.is_none()
            && task.phase == Phase::Complete
            && task.compatible_version()
            && path.file_name().and_then(|p| p.to_str())
                == Some(&format!("instance-{}.json", task.target.distro))
        {
            task.version = env!("CARGO_PKG_VERSION").into();
        }
        task.validate(owner)?;
        Ok(Some(task))
    }
    /// Only the explicit upgrade path accepts configured older receipts.
    /// Normal reads, pending tasks and foreign users keep strict validation.
    pub fn upgrade_candidate(path: &Path, owner: &str) -> Result<Task, Error> {
        Self::upgrade_preview(path, owner).map(|(task, _)| task)
    }
    pub fn upgrade_preview(path: &Path, owner: &str) -> Result<(Task, String), Error> {
        let mut t = Self::load(path)?.ok_or(Error::State)?;
        let legacy = matches!(
            t.version.as_str(),
            "3.0.0-alpha.16"
                | "3.0.0-alpha.17"
                | "3.0.0-alpha.18"
                | "3.0.0-alpha.19"
                | "3.0.0-alpha.20"
                | "3.0.0-alpha.21"
                | "3.0.0-alpha.22"
                | "3.0.0-alpha.23"
                | "3.0.0-alpha.24"
                | "3.0.0-alpha.25"
                | "0.1.0-rc.1"
        ) && t.software.legacy_services();
        if !(legacy || wslctl_engine::compatible_previous_release(&t.version))
            || !t.recorded_release_valid()
            || t.phase != Phase::Complete
            || t.base_user.is_none()
            || t.reboot_boot_time.is_some()
            || !t.software.protected.is_empty()
            || t.software.fallback
            || path.file_name().and_then(|n| n.to_str())
                != Some(&format!("instance-{}.json", t.target.distro))
        {
            return Err(Error::Conflict);
        }
        let original = std::mem::replace(&mut t.version, env!("CARGO_PKG_VERSION").into());
        t.validate(owner)?;
        Ok((t, original))
    }
    pub fn commit_upgrade(&self, verified: &Task) -> Result<(), Error> {
        verified.validate(&verified.owner)?;
        if verified.version_id.is_none() || self.pending(&verified.owner)?.is_some() {
            return Err(Error::Conflict);
        }
        let path = self
            .dir
            .join(format!("instance-{}.json", verified.target.distro));
        let mut current = Self::upgrade_candidate(&path, &verified.owner)?;
        if current.version_id.is_none() {
            current.version_id.clone_from(&verified.version_id);
        }
        if &current != verified {
            return Err(Error::Conflict);
        }
        self.write(verified, path)
    }
    pub fn pending(&self, owner: &str) -> Result<Option<Task>, Error> {
        Self::read(&self.dir.join("pending.json"), owner)
    }
    pub fn save(&self, task: &Task) -> Result<(), Error> {
        self.write(task, self.dir.join("pending.json"))
    }
    pub fn replace_completed(&self, task: &Task) -> Result<(), Error> {
        task.validate(&task.owner)?;
        let path = self
            .dir
            .join(format!("instance-{}.json", task.target.distro));
        let prev = Self::read(&path, &task.owner)?.ok_or(Error::State)?;
        if prev.target != task.target
            || prev.phase != Phase::Complete
            || task.phase != Phase::Complete
            || task.version_id.is_none()
            || prev.distribution != task.distribution
            || prev.registration != task.registration
            || prev.codename != task.codename
            || prev.version_id.is_some() && prev.version_id != task.version_id
        {
            return Err(Error::Conflict);
        }
        self.write(task, path)
    }
    pub fn probe(&self) -> Result<(), Error> {
        let mut tmp = NamedTempFile::new_in(&self.dir).map_err(Error::Io)?;
        io::Write::write_all(&mut tmp, b"probe").map_err(Error::Io)?;
        tmp.as_file().sync_all().map_err(Error::Io)?;
        let dest = NamedTempFile::new_in(&self.dir)
            .map_err(Error::Io)?
            .into_temp_path();
        drop(tmp.persist(&dest).map_err(|e| Error::Commit(e.error))?);
        dest.close().map_err(Error::Io)
    }
    fn staged(&self, task: &Task) -> Result<NamedTempFile, Error> {
        if !task.distribution_valid() {
            return Err(Error::State);
        }
        let mut tmp = NamedTempFile::new_in(&self.dir).map_err(Error::Io)?;
        let bytes = serde_json::to_vec(task).map_err(|_| Error::State)?;
        if bytes.len() > 65536 {
            return Err(Error::State);
        }
        io::Write::write_all(&mut tmp, &bytes).map_err(Error::Io)?;
        tmp.as_file().sync_all().map_err(Error::Io)?;
        Ok(tmp)
    }
    fn write(&self, task: &Task, path: PathBuf) -> Result<(), Error> {
        self.staged(task)?
            .persist(path)
            .map_err(|e| Error::Commit(e.error))?;
        Ok(())
    }
    pub fn complete(&self, task: &Task) -> Result<(), Error> {
        if task.phase != Phase::Complete || task.version_id.is_none() {
            return Err(Error::State);
        }
        task.validate(&task.owner)?;
        // Keep the last resumable checkpoint until the new receipt is durable.
        let receipt = self
            .dir
            .join(format!("instance-{}.json", task.target.distro));
        self.staged(task)?
            .persist_noclobber(receipt)
            .map_err(|e| Error::Commit(e.error))?;
        match fs::remove_file(self.dir.join("pending.json")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Error::Commit(e)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_well_formed_debian_list_entries_are_eligible() {
        for name in [
            "Debian",
            "deBIAN",
            "Debian-13",
            "Debian_12.1",
            "Debian.13",
            "Debian13",
            "Debian-Bookworm-amd64",
            &format!("Debian-{}", "a".repeat(57)),
        ] {
            assert!(valid_distribution(name), "{name}");
        }
        for name in [
            "",
            "Debia",
            "Ubuntu",
            "Git-Debian",
            "Debianish",
            "Debian-",
            "Debian.12.",
            "Debian_..",
            "Debian\n",
            "Debian beta",
            "Debian-服务器",
            "Debia文",
            "Debian:12",
            "Debian/12",
            "--Debian",
            "Debian-12&cmd",
            "Debian12\0",
            &format!("Debian-{}", "a".repeat(58)),
        ] {
            assert!(!valid_distribution(name), "{name:?}");
        }
    }
    #[test]
    fn verify_update_requires_a_second_boot_and_no_cached_version() {
        let mut t = Task::new(
            Target {
                distro: "Work".into(),
                location: r"D:\Work".into(),
            },
            "owner".into(),
        );
        t.runtime_update = Some(RuntimeUpdate::Verify);
        t.phase = Phase::Runtime;
        assert!(t.validate("owner").is_err());
        t.reboot_boot_time = Some(1234);
        t.validate("owner").unwrap();
        t.runtime = Some([3, 0, 5]);
        assert!(t.validate("owner").is_err());
        t.runtime = None;
        t.phase = Phase::Features;
        assert!(t.validate("owner").is_err());
    }
    #[test]
    fn selection_survives_resumption_and_is_not_the_custom_instance_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let mut t = Task::new(
            Target {
                distro: "Work".into(),
                location: r"D:\Work".into(),
            },
            "owner".into(),
        );
        t.phase = Phase::Import;
        t.runtime = Some([3, 0, 5]);
        assert_eq!(t.distribution, None);
        store.save(&t).unwrap();
        let path = dir.path().join("pending.json");
        assert!(!fs::read_to_string(&path).unwrap().contains("distribution"));
        t.distribution = Some("Debian-13".into());
        store.save(&t).unwrap();
        let saved = store.pending("owner").unwrap().unwrap();
        assert_eq!(saved, t);
        t.distribution = Some("Ubuntu".into());
        assert!(store.save(&t).is_err());
        assert_eq!(store.pending("owner").unwrap(), Some(saved.clone()));
        fs::write(&path, serde_json::to_vec(&t).unwrap()).unwrap();
        assert!(store.pending("owner").is_err());
        store.save(&saved).unwrap();
        let mut t = saved;
        t.phase = Phase::Complete;
        t.version_id = Some("13".into());
        t.codename = Some("trixie".into());
        t.registration = Some("id".into());
        store.complete(&t).unwrap();
        assert!(t.matches_completed("owner", "Work", "id"));
        t.distribution = Some("Debian".into());
        assert!(store.replace_completed(&t).is_err());
    }
    #[test]
    fn foreign_receipts_are_rejected_even_with_a_compatible_version_and_owner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance-Demo.json");
        let task = Task::new(
            Target {
                distro: "Demo".into(),
                location: "D:\\Demo".into(),
            },
            "owner".into(),
        );
        let mut raw = serde_json::to_value(task).unwrap();
        assert_eq!(raw["product"], "wslctl");
        raw.as_object_mut().unwrap().remove("product");
        for version in [
            "3.0.0-alpha.25",
            "0.1.0-rc.1",
            "0.1.0-rc.2",
            "3.0.0-alpha.26",
            env!("CARGO_PKG_VERSION"),
        ] {
            raw["version"] = version.into();
            let bytes = serde_json::to_vec(&raw).unwrap();
            fs::write(&path, &bytes).unwrap();
            assert!(Store::read(&path, "owner").is_err());
            assert!(Store::upgrade_candidate(&path, "owner").is_err());
            let pending = dir.path().join("pending.json");
            fs::write(&pending, &bytes).unwrap();
            assert!(Store::migration_candidate(&pending, "owner").is_err());
            assert!(Store::read(&pending, "owner").is_err());
            assert_eq!(fs::read(&pending).unwrap(), bytes);
        }
    }

    #[test]
    fn previous_version_only_for_completed_receipts() {
        let dir = tempfile::tempdir().unwrap();
        let receipt = dir.path().join("instance-dev.json");
        let mut t = Task::new(
            Target {
                distro: "dev".into(),
                location: "test".into(),
            },
            "owner".into(),
        );
        for version in [
            "3.0.0-alpha.2",
            "3.0.0-alpha.3",
            "3.0.0-alpha.4",
            "3.0.0-alpha.5",
            "3.0.0-alpha.6",
            "3.0.0-alpha.7",
            "3.0.0-alpha.8",
            "3.0.0-alpha.9",
            "3.0.0-alpha.10",
            "3.0.0-alpha.11",
            "3.0.0-alpha.12",
            "3.0.0-alpha.13",
            "3.0.0-alpha.14",
            "3.0.0-alpha.15",
            "3.0.0-alpha.16",
            "3.0.0-alpha.17",
            "3.0.0-alpha.18",
            "3.0.0-alpha.19",
            "3.0.0-alpha.20",
            "3.0.0-alpha.21",
            "3.0.0-alpha.22",
            "3.0.0-alpha.23",
            "3.0.0-alpha.24",
            "3.0.0-alpha.25",
            "0.1.0-rc.1",
            "0.1.0-rc.2",
        ] {
            t.version = version.into();
            t.version_id = matches!(
                version,
                "3.0.0-alpha.18"
                    | "3.0.0-alpha.19"
                    | "3.0.0-alpha.20"
                    | "3.0.0-alpha.21"
                    | "3.0.0-alpha.22"
                    | "3.0.0-alpha.23"
                    | "3.0.0-alpha.24"
                    | "3.0.0-alpha.25"
                    | "0.1.0-rc.1"
                    | "0.1.0-rc.2"
            )
            .then(|| "13".to_owned());
            t.registration = Some("registration".into());
            t.codename = Some("trixie".into());
            t.runtime = Some([3, 0, 5]);
            t.phase = Phase::Complete;
            let mut base = t.clone();
            base.base_user = Some("dev".into());
            assert!(base.matches_completed("owner", "dev", "registration"));
            assert!(!base.matches_completed("other", "dev", "registration"));
            assert!(!base.matches_completed("owner", "dev", "replacement"));
            assert!(base.validate("owner").is_err());
            let mut old = serde_json::to_value(&t).unwrap();
            if version == "3.0.0-alpha.2" {
                old.as_object_mut().unwrap().remove("base_user");
            }
            fs::write(&receipt, old.to_string()).unwrap();
            assert!(Store::read(&receipt, "owner").unwrap().is_some());
            assert!(Store::read(&receipt, "wrong").is_err());
            let pending = dir.path().join("pending.json");
            fs::write(&pending, old.to_string()).unwrap();
            assert!(Store::read(&pending, "owner").is_err());
            old["phase"] = serde_json::json!("Verify");
            fs::write(&receipt, old.to_string()).unwrap();
            assert!(Store::read(&receipt, "owner").is_err());
        }
    }
    #[test]
    fn rc2_agent_upgrade_preserves_service_choices_only_for_completed_instances() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("instance-Demo.json");
        let mut task = Task::new(
            Target {
                distro: "Demo".into(),
                location: "target".into(),
            },
            "alice".into(),
        );
        task.version = "0.1.0-rc.2".into();
        task.phase = Phase::Complete;
        task.base_user = Some("dev".into());
        task.runtime = Some([2, 6, 3]);
        task.codename = Some("trixie".into());
        task.registration = Some("registered".into());
        task.distribution = Some("Debian".into());
        task.version_id = Some("13".into());
        task.software.selection = wslctl_engine::Selection::parse("git,gitea").unwrap();
        task.software.git_credential_store = Some(true);
        task.software.sources.docker = Some("1ms".into());
        task.software.gitea = Some(wslctl_engine::Gitea {
            lan_host: Some("git.lan".into()),
            ..Default::default()
        });
        task.software.gitea_fingerprint = Some("a".repeat(64));
        assert!(task.matches_completed("alice", "Demo", "registered"));
        let mut raw = serde_json::to_value(&task).unwrap();
        for (field, value) in [
            ("version", serde_json::json!("0.1.0-rc.1")),
            ("version", serde_json::json!("0.1.0-rc.999999")),
            ("phase", serde_json::json!("Verify")),
            ("version_id", serde_json::Value::Null),
            ("unknown", serde_json::json!(true)),
        ] {
            let mut bad = raw.clone();
            bad[field] = value;
            fs::write(&path, bad.to_string()).unwrap();
            assert!(Store::upgrade_candidate(&path, "alice").is_err());
        }
        raw["software"]["protected"] = serde_json::json!([42]);
        fs::write(&path, raw.to_string()).unwrap();
        assert!(Store::upgrade_candidate(&path, "alice").is_err());

        fs::write(&path, serde_json::to_vec(&task).unwrap()).unwrap();
        assert!(matches!(Store::read(&path, "alice"), Err(Error::Conflict)));
        assert!(Store::upgrade_candidate(&path, "bob").is_err());
        let (next, version) = Store::upgrade_preview(&path, "alice").unwrap();
        assert_eq!(version, task.version);
        task.version = env!("CARGO_PKG_VERSION").into();
        assert_eq!(next, task);
        store.commit_upgrade(&next).unwrap();
        assert_eq!(Store::read(&path, "alice").unwrap(), Some(task));
    }
    #[test]
    fn explicit_agent_upgrade_preserves_settings_and_rejects_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let path = dir.path().join("instance-Demo.json");
        let mut t = Task::new(
            Target {
                distro: "Demo".into(),
                location: "target".into(),
            },
            "alice".into(),
        );
        t.version = "3.0.0-alpha.16".into();
        t.base_user = Some("dev".into());
        t.phase = Phase::Complete;
        t.runtime = Some([2, 6, 3]);
        t.codename = Some("trixie".into());
        t.registration = Some("first".into());
        t.software.selection = wslctl_engine::Selection::parse("git,upgrade,zsh").unwrap();
        t.software.pending = true;
        let old = serde_json::to_vec(&t).unwrap();
        fs::write(&path, &old).unwrap();
        let pending = dir.path().join("pending.json");
        fs::write(&pending, &old).unwrap();
        assert!(Store::read(&path, "alice").is_err());
        assert!(Store::upgrade_candidate(&pending, "alice").is_err());
        assert!(Store::upgrade_candidate(&path, "bob").is_err());
        for version in ["3.0.0-alpha.15", env!("CARGO_PKG_VERSION"), "4.0.0"] {
            let mut other = t.clone();
            other.version = version.into();
            fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
            assert!(Store::upgrade_candidate(&path, "alice").is_err());
        }
        let mut other = t.clone();
        other.reboot_boot_time = Some(10);
        fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
        assert!(Store::upgrade_candidate(&path, "alice").is_err());
        fs::write(&path, &old).unwrap();
        for version in [
            "3.0.0-alpha.16",
            "3.0.0-alpha.17",
            "3.0.0-alpha.18",
            "3.0.0-alpha.19",
            "3.0.0-alpha.20",
            "3.0.0-alpha.21",
            "3.0.0-alpha.22",
            "3.0.0-alpha.23",
            "3.0.0-alpha.24",
            "3.0.0-alpha.25",
            "0.1.0-rc.1",
        ] {
            let mut other = t.clone();
            other.version = version.into();
            other.version_id = matches!(
                version,
                "3.0.0-alpha.18"
                    | "3.0.0-alpha.19"
                    | "3.0.0-alpha.20"
                    | "3.0.0-alpha.21"
                    | "3.0.0-alpha.22"
                    | "3.0.0-alpha.23"
                    | "3.0.0-alpha.24"
                    | "3.0.0-alpha.25"
                    | "0.1.0-rc.1"
            )
            .then(|| "13".to_owned());
            fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
            assert_eq!(Store::upgrade_preview(&path, "alice").unwrap().1, version);
        }
        fs::write(&path, &old).unwrap();
        let mut candidate = Store::upgrade_candidate(&path, "alice").unwrap();
        candidate.version_id = Some("13".into());
        assert_eq!(fs::read(&path).unwrap(), old);
        assert!(store.commit_upgrade(&candidate).is_err());
        assert_eq!(fs::read(&path).unwrap(), old);
        fs::remove_file(&pending).unwrap();
        t.registration = Some("second".into());
        let replaced = serde_json::to_vec(&t).unwrap();
        fs::write(&path, &replaced).unwrap();
        assert!(store.commit_upgrade(&candidate).is_err());
        assert_eq!(fs::read(&path).unwrap(), replaced);
        fs::write(&path, &old).unwrap();
        store.commit_upgrade(&candidate).unwrap();
        let current = Store::read(&path, "alice").unwrap().unwrap();
        assert_eq!(current.software.selection, t.software.selection);
        assert!(current.software.pending);
        assert_eq!(current.registration.as_deref(), Some("first"));
        assert!(Store::upgrade_candidate(&path, "alice").is_err());
    }
    #[test]
    fn retain_verified_identity_after_completion() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::lock(dir.path()).unwrap();
        let mut t = Task::new(
            Target {
                distro: "dev".into(),
                location: "sample".into(),
            },
            "user".into(),
        );
        t.phase = Phase::Complete;
        assert!(store.complete(&t).is_err());
        t.registration = Some("id".into());
        t.codename = Some("trixie".into());
        t.runtime = Some([3, 0, 5]);
        assert!(store.complete(&t).is_err());
        t.version_id = Some("13".into());
        store.complete(&t).unwrap();
        assert!(store.pending("user").unwrap().is_none());
        let restored = Store::read(&dir.path().join("instance-dev.json"), "user")
            .unwrap()
            .unwrap();
        assert_eq!(restored.registration, t.registration);
    }
    #[test]
    fn management_excludes_readers_without_creating_state() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("task.lock");
        assert!(Store::read_lock(&p).is_err());
        assert!(!p.exists());
        let writer = Store::lock(d.path()).unwrap();
        assert!(Store::read_lock(&p).is_err());
        drop(writer);
        let _reader = Store::read_lock(&p).unwrap();
        assert!(Store::lock(d.path()).is_err());
    }
    #[test]
    fn guest_progress_is_bound_to_imported_instance() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::lock(d.path()).unwrap();
        let mut t = Task::new(
            Target {
                distro: "test".into(),
                location: "dir".into(),
            },
            "alice".into(),
        );
        t.guest_step = Some(GuestStep::Prepare);
        assert!(t.validate("alice").is_err());
        t.phase = Phase::Verify;
        t.registration = Some("id".into());
        t.runtime = Some([3, 0, 5]);
        t.codename = Some("trixie".into());
        t.version_id = Some("13".into());
        assert!(t.validate("alice").is_err());
        t.base_user = Some("dev".into());
        for step in [GuestStep::Prepare, GuestStep::Configure, GuestStep::Check] {
            t.guest_step = Some(step);
            s.save(&t).unwrap();
            let saved = s.pending("alice").unwrap().unwrap();
            assert_eq!(saved.guest_step, t.guest_step);
            assert_eq!(saved.registration, t.registration);
        }
    }
    #[test]
    fn conflicting_receipt_keeps_resumable_checkpoint() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::lock(d.path()).unwrap();
        let mut t = Task::new(
            Target {
                distro: "test".into(),
                location: "dir".into(),
            },
            "alice".into(),
        );
        s.save(&t).unwrap();
        let receipt = d.path().join("instance-test.json");
        fs::write(&receipt, b"keep").unwrap();
        t.phase = Phase::Complete;
        t.registration = Some("id".into());
        t.codename = Some("trixie".into());
        t.runtime = Some([3, 0, 5]);
        t.version_id = Some("13".into());
        assert!(matches!(s.complete(&t), Err(Error::Commit(_))));
        assert_eq!(s.pending("alice").unwrap().unwrap().phase, Phase::Features);
        assert_eq!(fs::read(&receipt).unwrap(), b"keep");
    }
    #[test]
    fn exclusive_and_bound() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::lock(dir.path()).unwrap();
        assert!(Store::lock(dir.path()).is_err());
        let mut task = Task::new(
            Target {
                distro: "test".into(),
                location: "dir".into(),
            },
            "alice".into(),
        );
        s.save(&task).unwrap();
        assert!(s.pending("bob").is_err());
        assert_eq!(s.pending("alice").unwrap().unwrap().target, task.target);
        task.version = "old".into();
        s.save(&task).unwrap();
        assert!(s.pending("alice").is_err());
        fs::write(dir.path().join("pending.json"), "{}").unwrap();
        assert!(s.pending("alice").is_err());
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Software {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_credential_store: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea: Option<wslctl_engine::Gitea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitea_fingerprint: Option<String>,
    pub selection: wslctl_engine::Selection,
    #[serde(default, skip_serializing_if = "wslctl_engine::Sources::is_empty")]
    pub sources: wslctl_engine::Sources,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub deferred: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deferred_reasons: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apt_attempts: BTreeMap<String, wslctl_engine::AptAttempt>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub offline: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cached_packages: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub baseline: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rechecked: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "keep_source")]
    pub apt_source: wslctl_engine::AptSource,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<u8>,
    pub fallback: bool,
    #[serde(skip)]
    pub noninteractive: bool,
    pub pending: bool,
    pub ohmyzsh: Option<String>,
}

impl Software {
    fn legacy_services(&self) -> bool {
        self.git_credential_store.is_none()
            && self.sources.docker.is_none()
            && !self.selection.has("gitea")
            && self.gitea.is_none()
            && self.gitea_fingerprint.is_none()
    }

    pub fn valid_choices(&self) -> bool {
        self.selection.valid()
            && self.sources.valid()
            && (self.git_credential_store.is_none() || self.selection.has("git"))
            && self.gitea.is_some() == self.selection.has("gitea")
            && self.gitea.as_ref().is_none_or(wslctl_engine::Gitea::valid)
            && self.gitea_fingerprint.as_deref().is_none_or(|hash| {
                self.gitea.as_ref().is_some_and(|g| g.lan_host.is_some())
                    && wslctl_engine::valid_fingerprint(hash)
            })
            && self.rechecked.iter().all(|id| {
                matches!(
                    id.as_str(),
                    "apt" | "user" | "wsl" | "git" | "zsh" | "ssh" | "docker" | "fnm"
                )
            })
            && (!self.deferred.contains("git") || self.pending)
            && self
                .apt_attempts
                .iter()
                .all(|(id, attempt)| self.selection.has(id) && attempt.valid())
            && self.deferred_reasons.iter().all(|(id, cause)| {
                self.deferred.contains(id)
                    && matches!(
                        cause.as_str(),
                        "apt-missing"
                            | "apt-network"
                            | "apt-mirror"
                            | "apt-removal"
                            | "apt-cache"
                            | "apt-timeout"
                            | "network"
                            | "stalled"
                            | "install"
                            | "builtin"
                            | "cache"
                            | "baseline"
                            | "no-git"
                            | "switch"
                    )
            })
            && self
                .deferred
                .iter()
                .chain(&self.cached_packages)
                .all(|id| self.selection.has(id))
            && self.offline.iter().all(|id| {
                matches!(id.as_str(), "fnm" | "ohmyzsh" | "node" | "pnpm") && self.selection.has(id)
            })
            && self
                .baseline
                .iter()
                .all(|id| matches!(id.as_str(), "node" | "pnpm") && self.selection.has(id))
    }

    pub fn effective(&self) -> wslctl_engine::Selection {
        self.selection.effective(&self.deferred)
    }

    pub fn missing(&self) -> BTreeSet<String> {
        let effective = self.effective();
        self.selection
            .ids()
            .filter(|id| !effective.has(id) || (*id == "git" && self.pending))
            .map(str::to_owned)
            .collect()
    }
    pub fn blocked_by(&self, id: &str) -> Vec<&str> {
        self.deferred
            .iter()
            .filter(|parent| {
                id != parent.as_str()
                    && !self
                        .selection
                        .effective(&BTreeSet::from([(*parent).clone()]))
                        .has(id)
            })
            .map(String::as_str)
            .collect()
    }

    /// A component-only change must not reset another service to user-wide defaults.
    pub fn merge_choices(&mut self, settings: &Self) {
        self.sources.override_with(&settings.sources);
        if settings.git_credential_store.is_some() {
            self.git_credential_store = settings.git_credential_store;
        }
        if settings.gitea.is_some() {
            self.gitea.clone_from(&settings.gitea);
        }
        self.add_components(&settings.selection);
    }

    /// Retain omitted children as pending when a previously deferred parent
    /// is explicitly re-selected without them in software management.
    pub fn add_components(&mut self, requested: &wslctl_engine::Selection) {
        let missing = self.missing();
        self.selection.merge(requested);
        self.deferred.retain(|id| !requested.has(id));
        self.deferred_reasons.retain(|id, _| !requested.has(id));
        let effective = self.effective();
        for id in missing {
            if requested.has(&id) {
                self.offline.remove(&id);
                self.cached_packages.remove(&id);
                self.baseline.remove(&id);
            } else if effective.has(&id) {
                self.deferred.insert(id);
            }
        }
        if requested.has("git") {
            self.pending = false;
        }
    }

    /// Only actions whose inputs changed may write to previously managed
    /// components. The rest still run their normal verification.
    pub fn unchanged_groups(&self, previous: &Self) -> BTreeSet<String> {
        let old = previous.effective();
        let current = self.effective();
        let mut groups = BTreeSet::new();
        for (group, inputs) in [
            ("git", &["vim"][..]),
            (
                "zsh",
                &[
                    "ohmyzsh",
                    "autosuggestions",
                    "highlighting",
                    "eza",
                    "bat",
                    "fnm",
                ],
            ),
            ("ssh", &[]),
            ("docker", &["compose", "buildx", "gitea"]),
            ("fnm", &["node", "pnpm", "zsh"]),
        ] {
            if old.has(group)
                && current.has(group)
                && (group != "git"
                    || !previous.pending
                        && !self.pending
                        && self.git_credential_store == previous.git_credential_store)
                && (group != "docker"
                    || self.gitea == previous.gitea
                        && self.sources.docker == previous.sources.docker)
                && (group != "zsh" || previous.pending == self.pending)
                && inputs.iter().all(|id| old.has(id) == current.has(id))
            {
                groups.insert(group.to_owned());
            }
        }
        groups
    }

    /// Record in-flight additions on an already managed instance without
    /// marking new software installed or attaching a second registration.
    pub fn pending_additions(&self, previous: &Self) -> Self {
        let known = previous.effective();
        let mut pending = self.clone();
        if known.has("docker") {
            pending.sources.docker.clone_from(&previous.sources.docker);
        }
        if known.has("git") && !previous.pending {
            pending.git_credential_store = previous.git_credential_store;
        }
        pending.protected.clear();
        pending.fallback = false;
        pending.rechecked.clear();
        pending.ohmyzsh.clone_from(&previous.ohmyzsh);
        for id in self.selection.ids() {
            if !known.has(id) || id == "git" && previous.pending {
                pending.deferred.insert(id.to_owned());
            }
        }
        pending.pending = pending.deferred.contains("git");
        pending
    }
}

fn keep_source(source: &wslctl_engine::AptSource) -> bool {
    *source == wslctl_engine::AptSource::Keep
}

#[test]
fn component_changes_preserve_independent_services_and_recheck_changed_inputs() {
    use wslctl_engine::Selection;
    let mut old = Software {
        selection: Selection::parse("git,docker").unwrap(),
        ..Default::default()
    };
    assert!(old.valid_choices() && old.legacy_services());
    let mut sw = old.clone();
    sw.merge_choices(&Software {
        selection: Selection::parse("gitea").unwrap(),
        gitea: Some(Default::default()),
        ..Default::default()
    });
    assert!(sw.valid_choices() && !sw.legacy_services());
    assert!(!sw.unchanged_groups(&old).contains("docker"));
    assert!(sw.unchanged_groups(&old).contains("git"));
    assert!(sw.pending_additions(&old).missing().contains("gitea"));
    old = sw.clone();
    sw.git_credential_store = Some(true);
    sw.sources.docker = Some("1ms".into());
    assert!(sw.unchanged_groups(&old).is_empty());
    let pending = sw.pending_additions(&old);
    assert_eq!(pending.sources.docker, None);
    assert_eq!(pending.git_credential_store, None);
    old = sw.clone();
    sw.merge_choices(&Software {
        selection: Selection::parse("curl").unwrap(),
        ..Default::default()
    });
    assert_eq!(sw.sources.docker, old.sources.docker);
    assert_eq!(sw.git_credential_store, Some(true));
    assert_eq!(sw.gitea, old.gitea);
    assert!(sw.unchanged_groups(&old).contains("docker"));
    sw.sources.docker = Some("domestic".into());
    assert!(sw.valid_choices());
    assert!(!sw.unchanged_groups(&old).contains("docker"));
    assert_eq!(
        sw.pending_additions(&old).sources.docker.as_deref(),
        Some("1ms")
    );
    sw.gitea_fingerprint = Some("a".repeat(64));
    assert!(!sw.valid_choices());
}
#[test]
fn software_state_keeps_pending_separate() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::lock(dir.path()).unwrap();
    let mut t = Task::new(
        Target {
            distro: "Demo".into(),
            location: "x".into(),
        },
        "owner".into(),
    );
    t.base_user = Some("dev".into());
    t.software.selection = wslctl_engine::Selection::parse("ohmyzsh").unwrap();
    assert!(t.validate("owner").is_err());
    t.software.protected = vec![1, 2, 3];
    store.save(&t).unwrap();
    let mut t = store.pending("owner").unwrap().unwrap();
    assert!(t.software.selection.has("git"));
    t.registration = Some("id".into());
    t.codename = Some("trixie".into());
    t.runtime = Some([2, 4, 0]);
    t.version_id = Some("13".into());
    t.phase = Phase::Complete;
    assert!(store.complete(&t).is_err());
    t.software.protected.clear();
    t.software.pending = true;
    store.complete(&t).unwrap();
    let file = dir.path().join("instance-Demo.json");
    assert!(!fs::read_to_string(&file).unwrap().contains("protected"));
    t.software.pending = false;
    store.replace_completed(&t).unwrap();
    assert!(
        !Store::read(&file, "owner")
            .unwrap()
            .unwrap()
            .software
            .pending
    );
    t.registration = Some("other".into());
    assert!(store.replace_completed(&t).is_err());
}

#[cfg(test)]
mod optional_software_tests {
    use super::*;
    use wslctl_engine::{Selection, SoftwareDraft};

    fn selected(csv: &str) -> Software {
        Software {
            selection: Selection::parse(csv).unwrap(),
            ..Default::default()
        }
    }
    #[test]
    fn deferring_a_parent_preserves_independent_selections_and_partial_repair() {
        let mut s = selected("pnpm,compose,buildx,htop");
        s.deferred.insert("fnm".into());
        s.deferred.insert("compose".into());
        s.deferred_reasons.insert("fnm".into(), "stalled".into());
        assert!(s.valid_choices());
        assert_eq!(s.effective().csv(), "buildx,docker,htop");
        assert_eq!(s.blocked_by("pnpm"), vec!["fnm"]);
        let draft = SoftwareDraft::with_missing(s.selection.clone(), &s.missing());
        assert!(draft.pending("node"));
        assert!(draft.installed.has("docker"));
        assert!(draft.additions().has("pnpm"));
        s.add_components(&Selection::parse("fnm").unwrap());
        assert!(s.valid_choices());
        assert!(s.deferred_reasons.is_empty());
        assert!(s.effective().has("fnm"));
        assert!(!s.effective().has("node"));
        assert!(!s.effective().has("pnpm"));
        s.add_components(&Selection::parse("pnpm,compose").unwrap());
        assert!(s.valid_choices() && s.missing().is_empty());
        assert_eq!(s.effective(), s.selection);
    }

    #[test]
    fn interrupted_software_management_retains_the_previous_install_without_identity() {
        let prior = selected("vim,zsh");
        let mut current = prior.clone();
        current.add_components(&Selection::parse("git,ohmyzsh,pnpm").unwrap());
        current.protected = vec![42, 9, 9];
        current.offline.insert("ohmyzsh".into());
        let saved = current.pending_additions(&prior);
        assert!(saved.valid_choices());
        assert!(saved.protected.is_empty());
        assert!(saved.pending);
        assert!(saved.missing().contains("git"));
        assert!(saved.missing().contains("pnpm"));
        assert!(!saved.missing().contains("vim"));
        assert!(saved.effective().has("zsh"));
        assert_eq!(
            serde_json::from_slice::<Software>(&serde_json::to_vec(&saved).unwrap()).unwrap(),
            saved
        );
    }
    #[test]
    fn missing_git_does_not_imply_consent_to_offline_install() {
        let mut s = selected("ohmyzsh,highlighting,autosuggestions");
        s.deferred.insert("git".into());
        s.pending = true;
        assert!(s.valid_choices() && s.effective().has("ohmyzsh"));
        assert!(s.offline.is_empty());
        s.deferred.insert("ohmyzsh".into());
        assert!(!s.effective().has("ohmyzsh"));
        assert!(s.effective().has("highlighting") && s.effective().has("autosuggestions"));
        s.deferred_reasons
            .insert("ohmyzsh".into(), "text from an untrusted process".into());
        assert!(!s.valid_choices());
    }
    #[test]
    fn single_extension_does_not_remove_its_parent() {
        for (group, parent, child) in [
            ("pnpm", "node", "pnpm"),
            ("pnpm", "fnm", "node"),
            ("buildx", "docker", "buildx"),
            ("compose", "docker", "compose"),
            ("autosuggestions", "zsh", "autosuggestions"),
        ] {
            let mut s = selected(group);
            s.deferred.insert(child.into());
            assert!(s.effective().has(parent));
            assert!(!s.effective().has(child));
            assert!(s.effective().valid());
        }
    }
}

#[test]
fn optional_package_evidence_is_bounded_and_old_receipts_still_parse() {
    let mut sw = Software {
        selection: wslctl_engine::Selection::parse("compose").unwrap(),
        ..Default::default()
    };
    let old = serde_json::to_value(&sw).unwrap();
    assert!(old.get("apt_attempts").is_none());
    assert_eq!(serde_json::from_value::<Software>(old).unwrap(), sw);
    sw.apt_attempts.insert(
        "compose".into(),
        wslctl_engine::AptAttempt {
            targets: vec!["docker-compose".into()],
            failed_package: Some("docker-compose".into()),
            reason: "apt-timeout".into(),
        },
    );
    sw.deferred.insert("compose".into());
    assert!(sw.valid_choices());
    assert!(sw.effective().has("docker"));
    let mut next: Software = serde_json::from_slice(&serde_json::to_vec(&sw).unwrap()).unwrap();
    assert_eq!(sw, next);
    next.apt_attempts.get_mut("compose").unwrap().failed_package = Some("private-data".into());
    assert!(!next.valid_choices());
}
