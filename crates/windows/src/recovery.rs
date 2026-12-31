//! Inspect the bounded record independently of the normal resume decoder.
//! Only explicitly selected, non-identifying fields may enter a report.
use crate::{Failure, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use wslctl_storage::{Error, Phase, Store, Task};

pub(crate) fn failure(code: &'static str) -> Failure {
    let msg = match code {
        "state.pending" => "已有未完成安装。请到「修复与续装」继续或重置进度。",
        "state.corrupted" => "进度记录损坏或不完整。请先导出报告，再重置进度。",
        "state.version" => "记录版本不兼容。请使用原版续装，或从修复与续装重置待安装进度。",
        "state.owner" => "任务属于其他 Windows 账号，请切回原账号。",
        "state.locked" => "任务正在运行。请等待结束或暂停安装，再重新检测。",
        "state.permission" => "无法访问任务目录，请检查当前账号的目录权限。",
        "state.read" => "无法读取任务。请检查文件占用和目录权限后重新检测。",
        "state.write" => "无法写入任务。请检查磁盘空间和任务目录写权限。",
        "state.commit" => "无法原子替换或移动进度记录。请检查文件占用和权限。",
        "state.changed" => "进度已变化，未重置。请重新检测后再确认。",
        "git.identity" => "无法校验 Git 身份。请使用原账号，核对用户名和邮箱。",
        "software.selection" => "软件选择或依赖无效，请重新选择。",
        "elevation.identity" => "管理员账号与原账号不一致，请使用同一账号授权。",
        "elevation.request" => "无法传递管理员请求，请从原窗口重新授权。",
        _ => "未发现待续装记录，可开始新安装。",
    };
    let stage = match code {
        "git.identity" => "git",
        "elevation.request" | "elevation.identity" => "elevation",
        "software.selection" => "software",
        _ => "state",
    };
    Failure::new(stage, code, msg)
}
pub(crate) fn io_error(e: io::Error, code: &'static str) -> Failure {
    #[cfg(windows)]
    if let Some(n) = e.raw_os_error() {
        crate::diagnostics::mark("os.error", Some(n as u32 as u64));
    }
    failure(if e.kind() == io::ErrorKind::PermissionDenied {
        "state.permission"
    } else {
        code
    })
}
pub(crate) fn storage(e: Error) -> Failure {
    match e {
        Error::Busy => failure("state.locked"),
        Error::Io(e) => io_error(e, "state.write"),
        Error::Commit(e) => io_error(e, "state.commit"),
        Error::Conflict => failure("state.version"),
        Error::State => failure("state.corrupted"),
    }
}
pub struct Status {
    pub code: &'static str,
    pub saved_version: Option<String>,
    pub token: String,
    pub(crate) task: Option<Task>,
    pub instance: Option<bool>,
    pub directory: Option<bool>,
    pub run_once: &'static str,
}
impl Status {
    pub fn resettable(&self) -> bool {
        !self.token.is_empty() && self.code != "state.owner"
    }
    pub fn resumable(&self) -> bool {
        self.code == "state.pending"
    }
    pub fn message(&self) -> &'static str {
        failure(self.code).message
    }
    pub fn report(&self) -> Value {
        json!({"status":self.code,"message":self.message(),"version":env!("CARGO_PKG_VERSION"),"savedVersion":self.saved_version,"resettable":self.resettable(),"resumable":self.resumable(),"instanceExists":self.instance,"directoryExists":self.directory,"runOnce":self.run_once,"phase":self.task.as_ref().map(|t|&t.phase)})
    }
}
pub(crate) fn inspect(dir: &Path, owner: &str, check_lock: bool) -> Result<Status> {
    let read = |e| io_error(e, "state.read");
    let lock = dir.join("task.lock");
    let _guard = if check_lock && lock.try_exists().map_err(read)? {
        Some(Store::read_lock(&lock).map_err(storage)?)
    } else {
        None
    };
    let path = dir.join("pending.json");
    let mut status = Status {
        code: "state.idle",
        token: String::new(),
        saved_version: None,
        task: None,
        instance: None,
        directory: None,
        run_once: "unknown",
    };
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(status),
        Err(e) => return Err(read(e)),
        Ok(m) if m.is_file() => m,
        _ => return Err(failure("state.read")),
    };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(read)?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    let mut digest = Sha256::new();
    digest.update(meta.len().to_le_bytes());
    digest.update(format!("{:?}", meta.modified().ok()));
    digest.update(&bytes);
    status.token = format!("{:x}", digest.finalize());
    status.code = "state.corrupted";
    let Ok(raw) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(status);
    };
    status.saved_version = raw["version"]
        .as_str()
        .filter(|v| {
            v.len() <= 48
                && semver::Version::parse(v).is_ok_and(|version| {
                    version.build.is_empty()
                        && (version.pre.is_empty()
                            || ["alpha.", "beta.", "rc."].iter().any(|prefix| {
                                version.pre.as_str().strip_prefix(prefix).is_some_and(|n| {
                                    !n.is_empty()
                                        && n.len() <= 6
                                        && n.bytes().all(|b| b.is_ascii_digit())
                                })
                            }))
                })
        })
        .map(str::to_owned);
    if raw["owner"].as_str().is_some_and(|v| v != owner) {
        status.code = "state.owner";
        return Ok(status);
    }
    if bytes.len() > 65536 || meta.len() > 65536 {
        return Ok(status);
    }
    if status
        .saved_version
        .as_deref()
        .is_some_and(|v| v != env!("CARGO_PKG_VERSION"))
    {
        status.code = "state.version";
    }
    if let Ok(task) = serde_json::from_slice::<Task>(&bytes) {
        if task.validate(owner).is_ok() && task.phase != Phase::Complete {
            status.code = "state.pending";
        }
        status.task = Some(task);
    }
    Ok(status)
}
pub(crate) fn quarantine(
    root: &Path,
    owner: &str,
    expected: &str,
    check: impl Fn(&Path) -> Result<()>,
) -> Result<(Status, Store)> {
    let dir = root.join("state-v3");
    let path = dir.join("pending.json");
    check(&dir.join("task.lock"))?;
    check(&path)?;
    let lock = Store::lock(&dir).map_err(storage)?;
    let current = inspect(&dir, owner, false)?;
    if !current.resettable() || current.token != expected {
        return Err(failure(if current.code == "state.owner" {
            "state.owner"
        } else {
            "state.changed"
        }));
    }
    let archive = root.join("recovery");
    check(&archive)?;
    let write = |e| io_error(e, "state.write");
    fs::create_dir_all(&archive).map_err(write)?;
    let dest = tempfile::Builder::new()
        .prefix("task-")
        .tempdir_in(archive)
        .map_err(write)?;
    let target = dest.path().join("pending.json");
    check(&target)?;
    check(&path)?;
    fs::rename(path, target).map_err(|e| io_error(e, "state.commit"))?;
    let _ = dest.keep();
    Ok((current, lock))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Task {
        Task::new(
            wslctl_storage::Target {
                distro: "PrivateName".into(),
                location: "secret".into(),
            },
            "private-owner".into(),
        )
    }
    #[test]
    fn current_version_is_identified_and_legacy_files_cannot_resume() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        let mut record = serde_json::to_value(sample()).unwrap();
        fs::write(&path, record.to_string()).unwrap();
        let current = inspect(dir.path(), "private-owner", false).unwrap();
        assert_eq!(
            current.saved_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert!(current.resumable());
        record.as_object_mut().unwrap().remove("product");
        record["version"] = json!("3.0.0-alpha.26");
        fs::write(&path, record.to_string()).unwrap();
        let foreign = inspect(dir.path(), "private-owner", false).unwrap();
        assert!(!foreign.resumable());
        assert!(foreign.task.is_none());
    }

    #[test]
    fn stale_version_and_wrong_owner_never_resume() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("state-v3");
        fs::create_dir(&dir).unwrap();
        let mut v = json!(sample());
        v["version"] = json!("3.0.0-alpha.15");
        fs::write(dir.join("pending.json"), v.to_string()).unwrap();
        let other = inspect(&dir, "other", true).unwrap();
        assert!(!other.resettable());
        assert!(quarantine(root.path(), "other", &other.token, |_| Ok(())).is_err());
        let old = inspect(&dir, "private-owner", true).unwrap();
        assert_eq!(old.code, "state.version");
        assert!(!old.resumable());
        assert!(!old.report().to_string().contains("PrivateName"));
    }
    #[test]
    fn damaged_progress_is_quarantined_without_touching_receipts() {
        for bytes in [
            vec![],
            vec![1; 65537],
            br#"{"version":"email@private","owner":"a"}"#.to_vec(),
        ] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("state-v3");
            fs::create_dir(&dir).unwrap();
            let file = dir.join("pending.json");
            fs::write(&file, &bytes).unwrap();
            fs::write(dir.join("instance-x.json"), "keep").unwrap();
            let s = inspect(&dir, "a", true).unwrap();
            assert_eq!(s.code, "state.corrupted");
            assert!(!s.report().to_string().contains("email@"));
            quarantine(root.path(), "a", &s.token, |_| Ok(())).unwrap();
            assert!(!file.exists());
            let saved = fs::read_dir(root.path().join("recovery"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            assert_eq!(fs::read(saved.join("pending.json")).unwrap(), bytes);
            assert_eq!(fs::read(dir.join("instance-x.json")).unwrap(), b"keep");
            assert_eq!(inspect(&dir, "a", true).unwrap().code, "state.idle");
        }
    }
    #[test]
    fn refused_archive_keeps_progress_and_does_not_expose_identity() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("state-v3");
        let store = Store::lock(&dir).unwrap();
        let mut task = sample();
        task.base_user = Some("private-linux".into());
        task.software.selection = wslctl_engine::Selection::parse("git").unwrap();
        task.software.protected = vec![42, 37, 18];
        store.save(&task).unwrap();
        drop(store);
        let state = inspect(&dir, "private-owner", true).unwrap();
        let report = state.report().to_string();
        for sensitive in [
            "private-linux",
            "private-owner",
            "PrivateName",
            "secret",
            "42,37,18",
            &state.token,
        ] {
            assert!(!report.contains(sensitive));
        }
        let result = quarantine(root.path(), "private-owner", &state.token, |p| {
            if p.ends_with("recovery") {
                Err(failure("state.permission"))
            } else {
                Ok(())
            }
        });
        assert!(matches!(result,Err(e) if e.reason=="state.permission"));
        assert_eq!(
            inspect(&dir, "private-owner", true).unwrap().token,
            state.token
        );
    }
    #[cfg(unix)]
    #[test]
    fn symbolic_progress_is_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let external = root.path().join("other");
        fs::write(&external, "keep").unwrap();
        std::os::unix::fs::symlink(&external, root.path().join("pending.json")).unwrap();
        assert!(inspect(root.path(), "owner", true).is_err());
        assert_eq!(fs::read(external).unwrap(), b"keep");
    }
    #[test]
    fn exclusive_lock_and_changed_record_prevent_reset() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("state-v3");
        let lock = Store::lock(&dir).unwrap();
        lock.save(&sample()).unwrap();
        lock.probe().unwrap();
        assert!(matches!(inspect(&dir,"private-owner",true),Err(e) if e.reason=="state.locked"));
        drop(lock);
        let s = inspect(&dir, "private-owner", true).unwrap();
        assert!(s.resumable());
        fs::write(dir.join("pending.json"), "replacement").unwrap();
        assert!(quarantine(root.path(), "private-owner", &s.token, |_| Ok(())).is_err());
        assert_eq!(fs::read(dir.join("pending.json")).unwrap(), b"replacement");
    }
}
