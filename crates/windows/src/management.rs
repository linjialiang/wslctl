//! Shared lifecycle policy. Every mutable action is bound to a fresh registration snapshot.
use crate::{Failure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone)]
pub enum Request {
    /// Only the running targets in the confirmed, bound snapshot.
    RestartInstances,
    Stop {
        name: String,
    },
    SetDefault {
        name: String,
    },
    Instances,
    Backups {
        root: String,
    },
    Verify {
        source: String,
    },
    Backup {
        /// Milliseconds displayed by the single-instance confirmation.
        preview: Option<u64>,
        names: Vec<String>,
        root: String,
    },
    Restore {
        source: String,
        name: String,
        location: String,
    },
    Purge {
        root: Option<String>,
        confirm: Vec<String>,
        platform_ack: bool,
    },
    CleanupStale {
        name: String,
        registration: Option<String>,
        confirm: Option<String>,
        no_backup: bool,
        allow_external: bool,
        replacement: Option<String>,
        expected_origin: Option<Kind>,
    },
    Uninstall {
        names: Vec<String>,
        all: bool,
        root: Option<String>,
        confirm: Vec<String>,
        allow_external: bool,
        replacement: Option<String>,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub id: String,
    pub location: String,
    pub version: u32,
    pub running: bool,
    pub default: bool,
    pub kind: Kind,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Managed,
    Restored,
    External,
    Linked,
    Protected,
    Unknown,
}

// Keep live diagnostics out of Instance, which is also serialized in recovery receipts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstanceIssue {
    pub reason: IssueReason,
    pub origin: Option<Kind>,
    pub can_cleanup: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum IssueReason {
    MissingDirectory,
    DiskUnavailable,
    AccessDenied,
    UnsafePath,
    RegistrationConflict,
    ReceiptMismatch,
    LinkedDisk,
    Protected,
    Running,
    Pending,
    DefaultBlocked,
    Unverified,
}
impl IssueReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::MissingDirectory => "安装目录已丢失",
            Self::DiskUnavailable => "磁盘离线或不可访问",
            Self::AccessDenied => "目录访问权限不足",
            Self::UnsafePath => "路径不安全或存在链接",
            Self::RegistrationConflict => "注册信息冲突",
            Self::ReceiptMismatch => "安装或恢复回执异常",
            Self::LinkedDisk => "关联原盘受保护",
            Self::Protected => "应用内部实例受保护",
            Self::Running => "目录丢失，实例仍在运行",
            Self::Pending => "存在未完成的安装任务",
            Self::DefaultBlocked => "请先处理其他异常实例",
            Self::Unverified => "身份异常",
        }
    }
}
pub fn backup_name(name: &str, timestamp_ms: u64) -> String {
    let safe: String = name
        .chars()
        .take(48)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("backup-{timestamp_ms:013}-{safe}")
}

impl Instance {
    #[cfg(any(test, all(windows, target_arch = "x86_64")))]
    pub fn restartable(&self) -> bool {
        self.running
            && self.version == 2
            && matches!(self.kind, Kind::Managed | Kind::Restored | Kind::External)
            && !inspection::protected_item(self)
            && crate::deployment::debian::registration_id(&self.id)
    }
    pub fn backup(&self) -> bool {
        matches!(
            self.kind,
            Kind::Managed | Kind::Restored | Kind::External | Kind::Linked
        )
    }
}
pub fn execute(req: Request, dry: bool, bound: Option<Vec<Instance>>) -> Result<Value> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let op = match req {
            Request::Stop { .. } => "stop",
            Request::RestartInstances => "restart-instances",
            Request::SetDefault { .. } => "set-default",
            Request::Backup { .. } => "backup",
            Request::Restore { .. } => "restore",
            Request::Verify { .. } => "verify-backup",
            Request::Purge { .. } | Request::Uninstall { .. } | Request::CleanupStale { .. } => {
                "uninstall"
            }
            _ => "",
        };
        crate::diagnostics::trace(
            if dry { "" } else { op },
            || crate::host::manager::execute(req, dry, bound),
            crate::diagnostics::outcome,
        )
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (req, dry, bound);
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "需要 Windows x64",
        ))
    }
}
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod archive;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod engine;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod inspection;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use engine::*;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn stage(label: &'static str) {
    crate::progress::send(crate::progress::Event::Stage(label))
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod receipts {
    use super::{Instance, Kind, Result, engine::denied};
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};
    use wslctl_storage::{Target, Task};

    #[derive(Serialize, Deserialize)]
    enum Product {
        #[serde(rename = "wslctl")]
        Wslctl,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Recovery {
        product: Product,
        sid: String,
        instance: Instance,
        sha256: String,
    }

    impl Recovery {
        pub(crate) fn new(sid: &str, instance: &Instance, sha256: &str) -> Self {
            Self {
                product: Product::Wslctl,
                sid: sid.into(),
                instance: instance.clone(),
                sha256: sha256.into(),
            }
        }
    }

    pub(crate) fn normalized(s: &str) -> String {
        s.trim_start_matches(r"\\?\")
            .trim_end_matches('\\')
            .to_lowercase()
    }

    // Preserve the legacy path key even if the registration name has changed.
    pub(crate) fn marker_name(location: &str) -> String {
        let digest = Sha256::digest(normalized(location));
        format!("linked-{digest:x}.json")
    }

    pub(crate) fn linked(
        location: &str,
        current: Option<&[u8]>,
        legacy: Option<&[u8]>,
    ) -> Result<bool> {
        let mut original = None;
        for bytes in [current, legacy].into_iter().flatten() {
            let marker: Target = serde_json::from_slice(bytes).map_err(|_| denied())?;
            if normalized(&marker.location) != normalized(location)
                || !crate::library::safe_dir(&marker.location)
                || wslctl_engine::validate_new_instance(&marker.distro).is_err()
                || original.as_ref().is_some_and(|name| name != &marker.distro)
            {
                return Err(denied());
            }
            original = Some(marker.distro);
        }
        Ok(original.is_some())
    }

    pub(crate) fn classify(
        i: &Instance,
        sid: &str,
        managed: Option<&[u8]>,
        restored: Option<&[u8]>,
        linked: bool,
    ) -> Result<Kind> {
        if linked {
            return if i.version == 2 && managed.is_none() && restored.is_none() {
                Ok(Kind::Linked)
            } else {
                Err(denied())
            };
        }
        match (managed, restored) {
            (None, None) => Ok(Kind::External),
            (Some(data), None) => {
                let t: Task = serde_json::from_slice(data).map_err(|_| denied())?;
                if t.matches_completed(sid, &i.name, &i.id)
                    && normalized(&t.target.location) == normalized(&i.location)
                    && i.version == 2
                {
                    Ok(Kind::Managed)
                } else {
                    Err(denied())
                }
            }
            (None, Some(data)) => {
                let r: Recovery = serde_json::from_slice(data).map_err(|_| denied())?;
                let j = r.instance;
                if r.sid == sid
                    && j.name == i.name
                    && j.id == i.id
                    && j.location == i.location
                    && j.version == i.version
                    && r.sha256.len() == 64
                    && r.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    Ok(Kind::Restored)
                } else {
                    Err(denied())
                }
            }
            _ => Err(denied()),
        }
    }
}

#[cfg(test)]
mod tests;
