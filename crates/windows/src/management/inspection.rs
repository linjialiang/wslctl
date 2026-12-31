//! Classify live registration failures without changing the on-disk instance format.
use super::{Instance, InstanceIssue, IssueReason, Kind, engine::Inventory, receipts::normalized};
use IssueReason::*;
use std::{io, path::Path};

impl InstanceIssue {
    pub(crate) fn blocked(reason: IssueReason) -> Self {
        Self {
            reason,
            origin: None,
            can_cleanup: false,
        }
    }
}

pub(crate) fn protected_item(item: &Instance) -> bool {
    wslctl_engine::protected_instance(&item.name)
        || item.location.split('\\').any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "docker" | "dockerdesktop" | "docker-desktop" | "rancher-desktop" | "podman"
            )
        })
}

fn io_reason(e: io::Error) -> IssueReason {
    match e.kind() {
        io::ErrorKind::PermissionDenied => AccessDenied,
        io::ErrorKind::NotFound => DiskUnavailable,
        _ => Unverified,
    }
}

// Read the path from the root down. A missing or inaccessible drive, a file in
// place of a directory and dangling junctions must never count as a lost folder.
pub(crate) fn directory_exists(path: &Path) -> Result<bool, IssueReason> {
    if !path.is_absolute() {
        return Err(UnsafePath);
    }
    let ancestors: Vec<_> = path.ancestors().collect();
    for part in ancestors.into_iter().rev() {
        match part.symlink_metadata() {
            Ok(metadata) => {
                #[cfg(windows)]
                let linked = {
                    use std::os::windows::fs::MetadataExt;
                    metadata.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let linked = metadata.is_symlink();
                if linked || !metadata.is_dir() {
                    return Err(UnsafePath);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                #[cfg(windows)]
                if !matches!(e.raw_os_error(), Some(2 | 3)) {
                    return Err(DiskUnavailable);
                }
                let parent = part.parent().ok_or(DiskUnavailable)?;
                parent.read_dir().map_err(io_reason)?;
                return Ok(false);
            }
            Err(e) => return Err(io_reason(e)),
        }
    }
    Ok(true)
}

// WSL appends VhdFileName to BasePath. A redirected disk must not be removed
// just because BasePath is missing.
pub(crate) fn local_vhd(name: &str) -> bool {
    !name.contains(['/', '\\'])
        && crate::deployment::validate_location(&format!(r"C:\{name}"))
        && (name.to_ascii_lowercase().ends_with(".vhdx")
            || name.to_ascii_lowercase().ends_with(".vhd"))
}

pub(crate) fn classify(
    item: &Instance,
    directory: impl FnOnce() -> Result<bool, IssueReason>,
    record: impl FnOnce() -> crate::Result<Kind>,
) -> Result<Kind, InstanceIssue> {
    if item.name.contains(['/', '\\', ':'])
        || item.name.is_empty()
        || item.name.starts_with('-')
        || item.name.trim() != item.name
        || item.name.chars().any(char::is_control)
        || !matches!(item.version, 1 | 2)
        || !crate::deployment::debian::registration_id(&item.id)
    {
        return Err(InstanceIssue::blocked(RegistrationConflict));
    }
    if !crate::deployment::validate_location(&item.location) {
        return Err(InstanceIssue::blocked(UnsafePath));
    }
    let exists = directory().map_err(InstanceIssue::blocked)?;
    if protected_item(item) {
        return if exists {
            Ok(Kind::Protected)
        } else {
            Err(InstanceIssue::blocked(Protected))
        };
    }
    let owner = record().map_err(|_| InstanceIssue::blocked(ReceiptMismatch))?;
    if exists {
        return Ok(owner);
    }
    match owner {
        Kind::Managed | Kind::Restored | Kind::External => Err(InstanceIssue {
            reason: MissingDirectory,
            origin: Some(owner),
            can_cleanup: true,
        }),
        Kind::Linked => Err(InstanceIssue::blocked(LinkedDisk)),
        _ => Err(InstanceIssue::blocked(Unverified)),
    }
}

pub(crate) fn overlap(a: &str, b: &str) -> bool {
    let a = format!("{}\\", normalized(a));
    let b = format!("{}\\", normalized(b));
    a.starts_with(&b) || b.starts_with(&a)
}

// Reconcile against both WSL lists before exposing any cleanup candidate.
pub(crate) fn reconcile(inventory: &mut Inventory, names: &[String], running: &[String]) {
    let items = &inventory.items;
    let ambiguous = items.iter().filter(|i| i.default).count() != 1
        || names.len() != items.len()
        || items.iter().any(|i| !names.contains(&i.name))
        || running.iter().any(|n| !names.contains(n));
    let conflict = items
        .iter()
        .map(|i| {
            ambiguous
                || items.iter().any(|j| {
                    j.id != i.id
                        && (j.name.to_lowercase() == i.name.to_lowercase()
                            || (!j.location.is_empty() && overlap(&i.location, &j.location)))
                })
        })
        .collect::<Vec<_>>();
    for (item, conflict) in inventory.items.iter_mut().zip(conflict) {
        item.running = running.contains(&item.name);
        if conflict {
            item.kind = Kind::Unknown;
            inventory.issues.insert(
                item.id.clone(),
                InstanceIssue::blocked(RegistrationConflict),
            );
        } else if item.running
            && let Some(issue) = inventory.issues.get_mut(&item.id)
            && issue.can_cleanup
        {
            *issue = InstanceIssue::blocked(Running);
        }
    }
    inventory
        .items
        .sort_by_key(|i| (!i.default, i.name.to_lowercase()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn distro() -> Instance {
        Instance {
            name: "Demo".into(),
            id: "{bbccaaaa-2222-3333-4444-555555555555}".into(),
            location: r"D:\WSL\Demo".into(),
            version: 2,
            running: false,
            default: true,
            kind: Kind::Unknown,
        }
    }

    #[test]
    fn a_missing_folder_requires_a_readable_real_parent() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("missing").join("demo");
        assert_eq!(directory_exists(&path), Ok(false));
        fs::create_dir_all(&path).unwrap();
        assert_eq!(directory_exists(&path), Ok(true));
        fs::write(path.join("file"), b"").unwrap();
        assert_eq!(directory_exists(&path.join("file/child")), Err(UnsafePath));
        assert_eq!(directory_exists(Path::new("relative")), Err(UnsafePath));
        #[cfg(unix)]
        {
            let link = path.join("dangling");
            std::os::unix::fs::symlink(path.join("gone"), &link).unwrap();
            assert_eq!(directory_exists(&link.join("demo")), Err(UnsafePath));
        }
        assert_eq!(
            io_reason(io::ErrorKind::PermissionDenied.into()),
            AccessDenied
        );
    }

    #[test]
    fn disk_name_cannot_redirect_cleanup_outside_the_registration() {
        assert!(local_vhd("ext4.vhdx"));
        assert!(local_vhd("磁盘.VHDX"));
        for name in [
            r"..\disk.vhdx",
            r"\\server\disk.vhdx",
            r"E:\disk.vhdx",
            "../disk.vhdx",
            "E:disk.vhdx",
            "file:stream.vhdx",
            "nul.vhdx",
            "",
        ] {
            assert!(!local_vhd(name), "{name}");
        }
    }

    #[test]
    fn missing_and_unavailable_are_distinct_and_never_override_protection() {
        let mut item = distro();
        for error in [DiskUnavailable, AccessDenied, Unverified, UnsafePath] {
            let issue = classify(&item, || Err(error), || panic!("unexpected receipt read"));
            assert_eq!(issue, Err(InstanceIssue::blocked(error)));
        }
        for kind in [Kind::External, Kind::Restored, Kind::Managed] {
            assert_eq!(classify(&item, || Ok(true), || Ok(kind)), Ok(kind));
            let missing = classify(&item, || Ok(false), || Ok(kind)).unwrap_err();
            assert!(missing.can_cleanup);
            assert_eq!(missing.origin, Some(kind));
            assert_eq!(missing.reason, MissingDirectory);
        }
        let missing = || Ok(false);
        assert_eq!(
            classify(&item, missing, || Ok(Kind::Linked)),
            Err(InstanceIssue::blocked(LinkedDisk))
        );
        assert_eq!(
            classify(&item, missing, || Err(super::super::engine::denied())),
            Err(InstanceIssue::blocked(ReceiptMismatch))
        );
        item.location = r"D:\DockerDesktop\WSL".into();
        assert_eq!(
            classify(&item, missing, || Ok(Kind::External)),
            Err(InstanceIssue::blocked(Protected))
        );
        item = distro();
        item.name = "docker-desktop".into();
        assert_eq!(
            classify(&item, missing, || Ok(Kind::External)),
            Err(InstanceIssue::blocked(Protected))
        );
        item = distro();
        item.id = "{bad}".into();
        assert_eq!(
            classify(&item, missing, || Ok(Kind::External)),
            Err(InstanceIssue::blocked(RegistrationConflict))
        );
    }

    #[test]
    fn running_or_ambiguous_registration_revokes_cleanup() {
        let a = distro();
        let b = Instance {
            id: "{11111111-2222-3333-4444-555555555555}".into(),
            name: "Other".into(),
            location: r"D:\WSL\Other".into(),
            kind: Kind::External,
            default: false,
            ..a.clone()
        };
        let names = [a.name.clone(), b.name.clone()];
        for scenario in [
            "stopped",
            "running",
            "overlap",
            "duplicate",
            "list",
            "default",
        ] {
            let mut inventory = Inventory {
                items: vec![a.clone(), b.clone()],
                ..Inventory::default()
            };
            let issue = classify(&a, || Ok(false), || Ok(Kind::Managed)).unwrap_err();
            inventory.issues.insert(a.id.clone(), issue);
            match scenario {
                "overlap" => inventory.items[1].location = r"d:\wsl\demo\nested".into(),
                "duplicate" => inventory.items[1].name = "demo".into(),
                "default" => inventory.items[1].default = true,
                _ => (),
            }
            reconcile(
                &mut inventory,
                if scenario == "list" {
                    &names[..1]
                } else {
                    &names
                },
                if scenario == "running" {
                    &names[..1]
                } else {
                    &[]
                },
            );
            let issue = inventory.issues[&a.id];
            assert_eq!(issue.can_cleanup, scenario == "stopped");
            assert_eq!(
                issue.reason,
                match scenario {
                    "stopped" => MissingDirectory,
                    "running" => Running,
                    _ => RegistrationConflict,
                }
            );
        }
    }
}
