// Only the mirror key in the managed instance's daemon configuration belongs to us.
// The root-only backup doubles as a journal for interrupted reloads.
use super::*;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Value, json};
use std::{os::unix::fs::DirBuilderExt, path::PathBuf, time::Duration};
use wslctl_engine::{DOCKER_DOMESTIC_MIRRORS, LEGACY_DOCKER_SOURCES, Sources};

const KEY: &str = "registry-mirrors";
const MAX_CONFIG: usize = 1024 * 1024;

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    text: String,
    mode: u32,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    #[serde(deserialize_with = "read_managed")]
    managed: Vec<String>,
    before: Option<File>,
    pending: Option<File>,
}

struct Files {
    daemon: PathBuf,
    backups: PathBuf,
    uid: u32,
}

// Older journals persisted null for the official registry or one URL. Keep
// that exact ownership when recovering a pending change after an upgrade.
fn read_managed<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Option::<Saved>::deserialize(d)? {
        None => Vec::new(),
        Some(Saved::One(url)) => vec![url],
        Some(Saved::Many(list)) => list,
    })
}

fn normalized(mut mirrors: Vec<String>) -> Result<Vec<String>> {
    // Docker may append a slash to each URL. Preserve order and duplicates
    // so that an external change never looks like our own configuration.
    for url in &mut mirrors {
        url.truncate(url.trim_end_matches('/').len());
        require(!url.is_empty())?;
    }
    Ok(mirrors)
}

fn known(mirrors: &[String]) -> bool {
    match mirrors {
        [] => true,
        [_] => LEGACY_DOCKER_SOURCES.iter().any(|source| {
            let legacy = Sources {
                docker: Some((*source).into()),
                ..Sources::default()
            };
            mirrors == legacy.docker_mirrors()
        }),
        _ => mirrors == DOCKER_DOMESTIC_MIRRORS,
    }
}

fn config(file: Option<&File>) -> Result<Value> {
    let text = file.map_or("{}", |f| &f.text);
    require(text.len() <= MAX_CONFIG && file.is_none_or(|f| f.mode & !0o755 == 0))?;
    // Value's default deserializer silently keeps the last duplicate key.
    struct Options;
    impl<'de> de::Visitor<'de> for Options {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a Docker configuration object")
        }
        fn visit_map<M: de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Value, M::Error> {
            let mut values = serde_json::Map::new();
            while let Some((key, value)) = map.next_entry()? {
                if values.insert(key, value).is_some() {
                    return Err(de::Error::custom("duplicate Docker setting"));
                }
            }
            Ok(Value::Object(values))
        }
    }
    let mut reader = serde_json::Deserializer::from_str(text);
    let value = reader.deserialize_map(Options)?;
    reader.end()?;
    Ok(value)
}

fn configured(value: &Value) -> Result<Vec<String>> {
    let Some(v) = value.get(KEY) else {
        return Ok(Vec::new());
    };
    normalized(serde_json::from_value(v.clone())?)
}

fn snapshot(path: &Path, uid: u32) -> Result<Option<File>> {
    match path.symlink_metadata() {
        Ok(meta) => {
            require(
                meta.is_file()
                    && meta.uid() == uid
                    && meta.nlink() == 1
                    && meta.mode() & 0o7022 == 0
                    && meta.len() <= (MAX_CONFIG * 12 + 4096) as u64,
            )?;
            Ok(Some(File {
                text: fs::read_to_string(path)?,
                mode: meta.mode() & 0o777,
            }))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn stage(path: &Path, data: &File) -> Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(data.text.as_bytes())?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(data.mode))?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn publish(path: &Path, uid: u32, old: Option<&File>, tmp: Option<NamedTempFile>) -> Result<()> {
    require(snapshot(path, uid)?.as_ref() == old)?;
    match (tmp, old) {
        (Some(temp), None) => {
            temp.persist_noclobber(path)?;
        }
        (Some(temp), Some(_)) => {
            temp.persist(path)?;
        }
        (None, Some(_)) => fs::remove_file(path)?,
        (None, None) => (),
    }
    fs::File::open(path.parent().unwrap())?.sync_all()
}

impl Files {
    fn journal_path(&self) -> PathBuf {
        self.backups.join("daemon.json")
    }

    fn read_journal(&self) -> Result<Option<File>> {
        match self.backups.symlink_metadata() {
            Ok(m) => require(m.is_dir() && m.uid() == self.uid && m.mode() & 0o077 == 0)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        let file = snapshot(&self.journal_path(), self.uid)?;
        require(file.as_ref().is_none_or(|f| f.mode == 0o600))?;
        Ok(file)
    }

    fn record(&self, state: &Journal, original: &mut Option<File>) -> Result<()> {
        if original.is_none() && !self.backups.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&self.backups)?;
        }
        require(self.read_journal()? == *original)?;
        let path = self.journal_path();
        let data = File {
            text: serde_json::to_string(state)?,
            mode: 0o600,
        };
        publish(
            &path,
            self.uid,
            original.as_ref(),
            Some(stage(&path, &data)?),
        )?;
        *original = Some(data);
        Ok(())
    }

    fn rollback(
        &self,
        state: &mut Journal,
        saved: &mut Option<File>,
        refresh: &impl Fn(bool, &[String]) -> Result<()>,
    ) -> Result<()> {
        let current = snapshot(&self.daemon, self.uid)?;
        if current != state.before {
            require(current == state.pending)?;
            let temp = state
                .before
                .as_ref()
                .map(|file| stage(&self.daemon, file))
                .transpose()?;
            publish(&self.daemon, self.uid, current.as_ref(), temp)?;
        }
        refresh(true, &state.managed)?;
        require(snapshot(&self.daemon, self.uid)? == state.before)?;
        state.pending = None;
        self.record(state, saved)
    }

    fn reconcile(
        &self,
        write: bool,
        desired: &[&str],
        validate: impl FnOnce(&Path) -> Result<()>,
        refresh: impl Fn(bool, &[String]) -> Result<()>,
    ) -> Result<()> {
        let parent = self.daemon.parent().unwrap();
        match parent.symlink_metadata() {
            Ok(dir) => require(dir.is_dir() && dir.uid() == self.uid && dir.mode() & 0o022 == 0)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut saved = self.read_journal()?;
        let mut state: Journal = match saved.as_ref() {
            Some(file) => serde_json::from_str(&file.text)?,
            None => Journal::default(),
        };
        require(known(&state.managed))?;
        if let Some(pending) = &state.pending {
            require(write)?;
            // Reject an inconsistent backup before restoring anything.
            let mut old = config(state.before.as_ref())?;
            let mut candidate = config(Some(pending))?;
            let next = configured(&candidate)?;
            require(configured(&old)? == state.managed && known(&next) && next != state.managed)?;
            for value in [&mut old, &mut candidate] {
                value.as_object_mut().unwrap().remove(KEY);
            }
            require(
                old == candidate
                    && pending.mode == state.before.as_ref().map_or(0o600, |file| file.mode),
            )?;
            self.rollback(&mut state, &mut saved, &refresh)?;
        }
        let before = snapshot(&self.daemon, self.uid)?;
        let mut value = config(before.as_ref())?;
        let old = configured(&value)?;
        // Do not claim an externally configured list, even if it once matched
        // the requested group. Report the conflict before contacting dockerd.
        if write
            && old != desired
            && (old != state.managed || (old.is_empty() && value.get(KEY).is_some()))
        {
            return Err(io::Error::other(ComponentIssue::new(
                "docker",
                "mirror-conflict",
                false,
            )));
        }
        refresh(false, &old)?;
        if old == desired {
            return Ok(());
        }
        require(write)?;
        if desired.is_empty() {
            value.as_object_mut().unwrap().remove(KEY);
        } else {
            value[KEY] = json!(desired);
        }
        let desired = desired
            .iter()
            .copied()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let next = File {
            mode: before.as_ref().map_or(0o600, |file| file.mode),
            text: serde_json::to_string_pretty(&value)? + "\n",
        };
        require(next.text.len() <= MAX_CONFIG)?;
        if !parent.try_exists()? {
            fs::DirBuilder::new().mode(0o755).create(parent)?;
        }
        let tmp = stage(&self.daemon, &next)?;
        validate(tmp.path())?;
        state.before = before;
        state.pending = Some(next);
        self.record(&state, &mut saved)?;
        let updated = (|| {
            publish(&self.daemon, self.uid, state.before.as_ref(), Some(tmp))?;
            refresh(true, &desired)?;
            require(snapshot(&self.daemon, self.uid)? == state.pending)
        })();
        if let Err(e) = updated {
            self.rollback(&mut state, &mut saved, &refresh)?;
            return Err(e);
        }
        state.pending = None;
        state.managed = desired;
        self.record(&state, &mut saved)
    }
}

fn verify(reload: bool, expected: &[String]) -> Result<()> {
    if reload {
        apply(&[
            "/usr/bin/timeout",
            "--kill-after=5s",
            "30",
            "systemctl",
            "reload",
            "docker",
        ])?;
    }
    // SIGHUP is asynchronous. A failed reload must never trigger a daemon restart.
    for attempt in 0..=10 {
        let info = run(&[
            "/usr/bin/timeout",
            "--kill-after=5s",
            "5",
            "/usr/bin/docker",
            "--host",
            "unix:///var/run/docker.sock",
            "info",
            "--format",
            "{{json .RegistryConfig.Mirrors}}",
        ]);
        if let Ok(text) = info {
            let mirrors: Option<Vec<String>> = serde_json::from_str(&text)?;
            if normalized(mirrors.unwrap_or_default())? == expected {
                return Ok(());
            }
        }
        if !reload || attempt == 10 {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(io::Error::other("Docker mirror verification failed"))
}

pub(super) fn ensure(write: bool, mirrors: &[&str]) -> Result<()> {
    Files {
        daemon: "/etc/docker/daemon.json".into(),
        backups: "/var/lib/wslctl/docker-backups".into(),
        uid: 0,
    }
    .reconcile(
        write,
        mirrors,
        |path| {
            apply(&[
                "/usr/bin/timeout",
                "--kill-after=5s",
                "15",
                "dockerd",
                "--validate",
                "--config-file",
                path.to_str()
                    .ok_or_else(|| io::Error::other("invalid config path"))?,
            ])
        },
        verify,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const GROUP: &[&str] = &DOCKER_DOMESTIC_MIRRORS;
    const DAO: &str = "https://docker.m.daocloud.io";
    const ONE: &str = "https://docker.1ms.run";

    fn fixture() -> (tempfile::TempDir, Files) {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let files = Files {
            uid: dir.path().metadata().unwrap().uid(),
            daemon: dir.path().join("daemon.json"),
            backups: dir.path().join("backups"),
        };
        (dir, files)
    }

    fn current(files: &Files) -> Value {
        config(snapshot(&files.daemon, files.uid).unwrap().as_ref()).unwrap()
    }

    #[test]
    fn official_and_probe_are_read_only() {
        let (dir, mut files) = fixture();
        files.daemon = dir.path().join("docker/daemon.json");
        files
            .reconcile(
                true,
                &[],
                |_| unreachable!(),
                |reload, expected| require(!reload && expected.is_empty()),
            )
            .unwrap();
        assert!(
            files
                .reconcile(
                    false,
                    GROUP,
                    |_| unreachable!(),
                    |reload, _| { require(!reload) }
                )
                .is_err()
        );
        assert!(!files.daemon.parent().unwrap().exists());
        assert!(!files.backups.exists());
        files
            .reconcile(true, GROUP, |_| Ok(()), |_, _| Ok(()))
            .unwrap();
        assert_eq!(
            current(&files)[KEY],
            json!([DAO, ONE, "https://docker.xuanyuan.me"])
        );
        let reported = GROUP.iter().map(|url| format!("{url}/")).collect();
        assert_eq!(normalized(reported).unwrap(), GROUP);
    }

    #[test]
    fn legacy_pending_change_recovers_before_group_upgrade() {
        for previous in [None, Some(DAO)] {
            let (_dir, files) = fixture();
            let before = previous
                .map(|url| json!({KEY:[url]}))
                .unwrap_or_else(|| json!({}));
            let pending = json!({KEY:[ONE]}).to_string();
            let journal = json!({
                "managed": previous,
                "before": {"text":before.to_string(), "mode":0o600},
                "pending": {"text":pending, "mode":0o600},
            });
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&files.backups)
                .unwrap();
            for (path, text) in [
                (&files.journal_path(), journal.to_string()),
                (&files.daemon, pending),
            ] {
                fs::write(path, text).unwrap();
                fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
            }
            files
                .reconcile(
                    true,
                    GROUP,
                    |_| require(current(&files) == before),
                    |_, expected| require(configured(&current(&files))? == expected),
                )
                .unwrap();
            assert_eq!(current(&files)[KEY], json!(GROUP));
            let saved: Journal =
                serde_json::from_str(&files.read_journal().unwrap().unwrap().text).unwrap();
            assert_eq!(config(saved.before.as_ref()).unwrap(), before);
            assert_eq!(saved.managed, GROUP);
            assert!(saved.pending.is_none());
        }
    }

    #[test]
    fn official_never_clears_external_or_manually_reordered_groups() {
        let (_dir, files) = fixture();
        let assert_conflict = || {
            let error = files
                .reconcile(true, &[], |_| unreachable!(), |_, _| unreachable!())
                .unwrap_err();
            let issue = error
                .get_ref()
                .unwrap()
                .downcast_ref::<ComponentIssue>()
                .unwrap();
            assert_eq!(issue.id, "docker");
            assert_eq!(issue.reason, "mirror-conflict");
            assert!(!issue.offline);
            let probe = files
                .reconcile(false, &[], |_| unreachable!(), |_, _| Ok(()))
                .unwrap_err();
            assert!(
                probe
                    .get_ref()
                    .unwrap()
                    .downcast_ref::<ComponentIssue>()
                    .is_none()
            );
        };
        let write = |mirrors: &[&str]| {
            fs::write(&files.daemon, json!({KEY:mirrors}).to_string()).unwrap();
            fs::set_permissions(&files.daemon, fs::Permissions::from_mode(0o600)).unwrap();
        };
        write(GROUP);
        files
            .reconcile(true, GROUP, |_| unreachable!(), |_, _| Ok(()))
            .unwrap();
        assert_conflict();
        assert!(!files.backups.exists());
        fs::remove_file(&files.daemon).unwrap();
        files
            .reconcile(true, GROUP, |_| Ok(()), |_, _| Ok(()))
            .unwrap();
        for altered in [
            [ONE, DAO, GROUP[2]],
            [DAO, ONE, ONE],
            [DAO, ONE, "https://other.example"],
        ] {
            write(&altered);
            assert_conflict();
            assert_eq!(current(&files)[KEY], json!(altered));
        }
    }

    #[test]
    fn switch_and_clear_only_managed_mirrors() {
        let (_dir, files) = fixture();
        let original = json!({"log-driver":"local","features":{"x":true}});
        fs::write(&files.daemon, original.to_string()).unwrap();
        fs::set_permissions(&files.daemon, fs::Permissions::from_mode(0o640)).unwrap();
        for desired in [GROUP, &[ONE], &[DAO], GROUP, &[]] {
            let old = current(&files);
            files
                .reconcile(
                    true,
                    desired,
                    |tmp| {
                        assert_eq!(current(&files), old);
                        let next = config(snapshot(tmp, files.uid)?.as_ref())?;
                        require(configured(&next)? == desired)
                    },
                    |_, expected| require(configured(&current(&files))? == expected),
                )
                .unwrap();
            let saved: Journal =
                serde_json::from_str(&files.read_journal().unwrap().unwrap().text).unwrap();
            assert_eq!(saved.managed, desired);
            assert!(saved.pending.is_none());
            assert_eq!(config(saved.before.as_ref()).unwrap(), old);
            assert_eq!(files.daemon.metadata().unwrap().mode() & 0o777, 0o640);
            for write in [false, true] {
                files
                    .reconcile(
                        write,
                        desired,
                        |_| unreachable!(),
                        |reload, _| require(!reload),
                    )
                    .unwrap();
            }
        }
        assert_eq!(current(&files), original);
    }

    #[test]
    fn validation_and_reload_failure_restore_exact_previous_state() {
        let (_dir, files) = fixture();
        assert!(
            files
                .reconcile(
                    true,
                    GROUP,
                    |_| require(false),
                    |reload, _| require(!reload)
                )
                .is_err()
        );
        assert!(!files.daemon.exists() && !files.backups.exists());
        assert!(
            files
                .reconcile(
                    true,
                    GROUP,
                    |_| Ok(()),
                    |_, mirror| require(mirror.is_empty())
                )
                .is_err()
        );
        assert!(!files.daemon.exists());
        files
            .reconcile(true, &[ONE], |_| Ok(()), |_, _| Ok(()))
            .unwrap();
        let old = fs::read(&files.daemon).unwrap();
        assert!(
            files
                .reconcile(
                    true,
                    GROUP,
                    |_| Ok(()),
                    |_, mirror| require(mirror == [ONE])
                )
                .is_err()
        );
        assert_eq!(fs::read(&files.daemon).unwrap(), old);
        files
            .reconcile(
                false,
                &[ONE],
                |_| unreachable!(),
                |reload, _| require(!reload),
            )
            .unwrap();
        files
            .reconcile(true, GROUP, |_| Ok(()), |_, _| Ok(()))
            .unwrap();
        let old = fs::read(&files.daemon).unwrap();
        assert!(
            files
                .reconcile(
                    true,
                    &[],
                    |_| Ok(()),
                    |_, mirrors| require(mirrors == GROUP)
                )
                .is_err()
        );
        assert_eq!(fs::read(&files.daemon).unwrap(), old);
        let saved: Journal =
            serde_json::from_str(&files.read_journal().unwrap().unwrap().text).unwrap();
        assert!(saved.pending.is_none());
        assert_eq!(saved.managed, GROUP);
    }

    #[test]
    fn interrupted_reload_requires_writable_recovery() {
        let (_dir, files) = fixture();
        assert!(
            files
                .reconcile(true, GROUP, |_| Ok(()), |reload, _| require(!reload))
                .is_err()
        );
        assert!(
            files
                .reconcile(false, &[], |_| unreachable!(), |_, _| unreachable!())
                .is_err()
        );
        files
            .reconcile(
                true,
                &[],
                |_| unreachable!(),
                |_, mirror| require(mirror.is_empty()),
            )
            .unwrap();
        assert!(!files.daemon.exists());
        files
            .reconcile(false, &[], |_| unreachable!(), |reload, _| require(!reload))
            .unwrap();
    }

    #[test]
    fn damaged_journal_cannot_restore_unrelated_fields() {
        let (_dir, files) = fixture();
        let old = json!({"debug": false});
        fs::write(&files.daemon, old.to_string()).unwrap();
        fs::set_permissions(&files.daemon, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(
            files
                .reconcile(true, GROUP, |_| Ok(()), |reload, _| require(!reload))
                .is_err()
        );
        let mut state: Journal =
            serde_json::from_str(&files.read_journal().unwrap().unwrap().text).unwrap();
        let candidate = state.pending.as_ref().unwrap();
        fs::write(&files.daemon, &candidate.text).unwrap();
        state.before.as_mut().unwrap().text = json!({"debug":true}).to_string();
        fs::write(files.journal_path(), serde_json::to_string(&state).unwrap()).unwrap();
        assert!(
            files
                .reconcile(true, &[], |_| unreachable!(), |_, _| unreachable!())
                .is_err()
        );
        assert_eq!(fs::read_to_string(&files.daemon).unwrap(), candidate.text);
    }

    #[test]
    fn concurrent_edit_is_not_undone_by_rollback() {
        let (_dir, files) = fixture();
        let edit = r#"{"debug":true}"#;
        assert!(
            files
                .reconcile(
                    true,
                    GROUP,
                    |_| Ok(()),
                    |reload, _| {
                        if reload {
                            fs::write(&files.daemon, edit)?;
                            return require(false);
                        }
                        Ok(())
                    }
                )
                .is_err()
        );
        assert!(
            files
                .reconcile(true, GROUP, |_| unreachable!(), |_, _| unreachable!())
                .is_err()
        );
        assert_eq!(fs::read_to_string(&files.daemon).unwrap(), edit);
    }

    #[test]
    fn reject_foreign_conflicting_and_linked_files() {
        let (_dir, files) = fixture();
        let replace = || files.reconcile(true, GROUP, |_| unreachable!(), |_, _| Ok(()));
        for text in [
            "{",
            "null",
            r#"{"registry-mirrors":[]}"#,
            r#"{"registry-mirrors":["https://custom"],"registry-mirrors":[]}"#,
            r#"{"log-driver":"none","log-driver":"local"}"#,
            r#"{"registry-mirrors":null}"#,
            r#"{"registry-mirrors":["a","b"]}"#,
            r#"{"registry-mirrors":["https://docker.1ms.run/"]}"#,
        ] {
            fs::write(&files.daemon, text).unwrap();
            fs::set_permissions(&files.daemon, fs::Permissions::from_mode(0o600)).unwrap();
            assert!(replace().is_err());
            assert_eq!(fs::read_to_string(&files.daemon).unwrap(), text);
        }
        assert_eq!(configured(&current(&files)).unwrap(), [ONE]);
        fs::remove_file(&files.daemon).unwrap();
        symlink("dangling", &files.daemon).unwrap();
        assert!(replace().is_err());
        fs::remove_file(&files.daemon).unwrap();
        symlink("dangling", &files.backups).unwrap();
        assert!(replace().is_err());
    }
}
