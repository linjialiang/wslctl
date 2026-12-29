//! Shared lifecycle policy. Every mutable action is bound to a fresh registration snapshot.
use crate::{Failure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone)]
pub enum Request {
    Stop {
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
impl Instance {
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
            Request::Backup { .. } => "backup",
            Request::Restore { .. } => "restore",
            Request::Verify { .. } => "verify-backup",
            Request::Purge { .. } | Request::Uninstall { .. } => "uninstall",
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
