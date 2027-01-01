use super::{engine::*, *};
use std::{cell::RefCell, collections::BTreeMap, fs, path::Path};

mod set_default;
mod stale;

fn item(name: &str, kind: Kind) -> Instance {
    Instance {
        name: name.into(),
        id: format!("id-{name}"),
        location: format!("path-{name}"),
        version: 2,
        running: true,
        default: name == "A",
        kind,
    }
}
struct Fake {
    items: RefCell<Vec<Instance>>,
    issues: RefCell<BTreeMap<String, InstanceIssue>>,
    startup_cleared: RefCell<Vec<String>>,
    archived: RefCell<Vec<(String, Kind)>>,
    calls: RefCell<Vec<String>>,
    root: tempfile::TempDir,
    fault: &'static str,
}
impl Fake {
    fn new(fault: &'static str) -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            items: RefCell::new(vec![
                item("A", Kind::Managed),
                item("B", Kind::External),
                item("docker-desktop", Kind::Protected),
            ]),
            calls: RefCell::new(vec![]),
            issues: RefCell::default(),
            startup_cleared: RefCell::default(),
            archived: RefCell::default(),
            fault,
        }
    }
    fn dir(&self) -> String {
        self.root.path().to_str().unwrap().into()
    }
    fn remove(&self) -> Request {
        Request::Uninstall {
            all: false,
            allow_external: false,
            names: vec!["A".into()],
            confirm: vec!["A".into()],
            root: Some(self.dir()),
            replacement: Some("B".into()),
        }
    }
    fn backup(&self, names: &[&str]) -> Request {
        Request::Backup {
            preview: None,
            names: names.iter().map(|s| s.to_string()).collect(),
            root: self.dir(),
        }
    }
    fn run(&self, r: Request) -> Result<Value> {
        perform(self, r, false, None)
    }
    fn export(&self) -> String {
        self.run(self.backup(&["B"])).unwrap()["results"][0]["backup"]
            .as_str()
            .unwrap()
            .into()
    }
}
impl Backend for Fake {
    fn start_session(&self, item: &Instance) -> Result<()> {
        assert!(!item.running);
        self.calls.borrow_mut().push(format!("start {}", item.name));
        if self.fault == "start-failed" {
            return Err(denied());
        }
        let mut items = self.items.borrow_mut();
        let live = items.iter_mut().find(|i| i.id == item.id).unwrap();
        assert_eq!(live, item);
        live.running = self.fault != "not-running";
        if self.fault == "start-replaced" {
            live.id.push('x');
        }
        Ok(())
    }
    fn platform_plan(&self) -> Result<Vec<PlatformStep>> {
        if self.fault == "notadmin" {
            return Err(denied());
        }
        Ok(vec![
            PlatformStep::Runtime,
            PlatformStep::LinuxSubsystem,
            PlatformStep::VirtualMachinePlatform,
        ])
    }
    fn remove_component(&self, step: PlatformStep) -> Result<bool> {
        assert!(self.items.borrow().is_empty());
        self.calls.borrow_mut().push(step.label().to_string());
        if self.fault == "component" && step == PlatformStep::LinuxSubsystem {
            return Err(denied());
        }
        Ok(step == PlatformStep::VirtualMachinePlatform)
    }
    fn inventory(&self) -> Result<Inventory> {
        let items = self.items.borrow().clone();
        if self.fault == "replace-before-default" {
            self.items.borrow_mut()[1].id = "replacement".into();
        }
        if !self.calls.borrow().is_empty() {
            match self.fault {
                "default-read-failed" => return Err(denied()),
                "default-read-cancelled" => {
                    return Err(Failure {
                        code: 130,
                        ..denied()
                    });
                }
                _ => (),
            }
        }
        let mut issues = self.issues.borrow().clone();
        issues.retain(|id, _| items.iter().any(|item| item.id == *id));
        Ok(Inventory { items, issues })
    }
    fn directory(&self, dir: &Path, _: &[Instance], _: u64) -> Result<()> {
        if self.fault == "full" || !dir.starts_with(self.root.path()) {
            return Err(denied());
        }
        Ok(())
    }
    fn estimate(&self, _: &Instance) -> Result<u64> {
        Ok(128)
    }
    fn command(&self, args: &[&str]) -> Result<()> {
        self.calls.borrow_mut().push(args[..2].join(" "));
        let mut items = self.items.borrow_mut();
        match args {
            ["--terminate", name] => {
                let item = items.iter_mut().find(|i| i.name == *name).unwrap();
                item.running = self.fault == "stop-timeout";
                if self.fault == "stop-replaced" {
                    item.id.push('x');
                }
            }
            ["--export", name, file] => {
                if self.fault == "cancel" {
                    return Err(Failure {
                        code: 130,
                        ..denied()
                    });
                }
                if *name == "A" && self.fault == "interrupt" {
                    fs::write(file, b"partial").unwrap();
                    return Err(denied());
                }
                if self.fault == "malformed" {
                    fs::write(file, [0; 1536]).unwrap();
                    return Ok(());
                }
                let mut tar = tar::Builder::new(fs::File::create(file).unwrap());
                let mut header = tar::Header::new_gnu();
                header.set_size(7);
                header.set_mode(0o600);
                tar.append_data(&mut header, "data", &b"example"[..])
                    .unwrap();
                tar.finish().unwrap();
                match self.fault {
                    "swapped" => items[0].id = "replacement".into(),
                    "started" => items[0].running = true,
                    _ => (),
                }
            }
            ["--set-default", name] => {
                match self.fault {
                    "default-failed" => return Err(denied()),
                    "default-cancelled" => {
                        return Err(Failure {
                            code: 130,
                            ..denied()
                        });
                    }
                    "default-target-replaced" => items[1].id = "replacement".into(),
                    _ => (),
                }
                if self.fault != "default" {
                    for i in &mut *items {
                        i.default = i.name == *name
                    }
                }
                if self.fault == "late" {
                    items[0].id = "new".into()
                }
                if self.fault == "sort-default-first" {
                    items.sort_by_key(|i| !i.default);
                }
                if self.fault == "directory-restored" {
                    self.issues.borrow_mut().clear();
                }
                if self.fault == "owner-changed" {
                    for issue in self.issues.borrow_mut().values_mut() {
                        issue.origin = Some(Kind::External);
                    }
                }
            }
            ["--unregister", name] => {
                if self.fault == "unregister" && *name == "B" {
                    return Err(denied());
                }
                if self.fault != "registration-remains" {
                    items.retain(|i| i.name != *name);
                }
                if self.fault == "other-replaced" {
                    items[0].id = "replacement".into();
                }
            }
            ["--import", name, location, source, "--version", "2"] => {
                assert!(Path::new(source).is_file());
                let mut i = item(name, Kind::External);
                i.location = location.to_string();
                i.running = false;
                items.push(i);
            }
            _ => panic!("unexpected operation {args:?}"),
        }
        Ok(())
    }
    fn restored(&self, i: &Instance, sha: &str) -> Result<()> {
        assert_eq!(sha.len(), 64);
        self.items
            .borrow_mut()
            .iter_mut()
            .find(|j| i.id == j.id)
            .unwrap()
            .kind = Kind::Restored;
        Ok(())
    }
    fn clear_startup(&self, i: &Instance) -> Result<()> {
        self.startup_cleared.borrow_mut().push(i.name.clone());
        Ok(())
    }
    fn retired(&self, i: &Instance, p: Option<&Path>) -> Result<()> {
        assert_ne!(i.kind, Kind::External);
        if let Some(p) = p {
            archive::verify(p)?;
        }
        if self.fault == "archive" {
            return Err(denied());
        }
        self.archived.borrow_mut().push((i.name.clone(), i.kind));
        Ok(())
    }
}
#[test]
fn stop_only_one_confirmed_instance_and_never_retry_termination() {
    let req = || Request::Stop { name: "B".into() };
    let h = Fake::new("");
    h.items.borrow_mut()[1].kind = Kind::Linked;
    let snapshot = h.snapshot().unwrap();
    assert_eq!(
        perform(&h, req(), true, Some(snapshot.clone())).unwrap()["stopped"],
        false
    );
    assert!(h.calls.borrow().is_empty());
    assert!(
        h.run(Request::Stop {
            name: "docker-desktop".into()
        })
        .is_err()
    );
    perform(&h, req(), false, Some(snapshot)).unwrap();
    assert_eq!(h.run(req()).unwrap()["wasRunning"], false);
    assert_eq!(&*h.calls.borrow(), &["--terminate B"]);
    assert!(h.items.borrow()[0].running && h.items.borrow()[0].default);
    for fault in ["stop-timeout", "stop-replaced"] {
        let h = Fake::new(fault);
        assert!(h.run(req()).is_err());
        assert_eq!(&*h.calls.borrow(), &["--terminate B"]);
    }
}
#[test]
fn verified_before_single_unregister() {
    let h = Fake::new("");
    let v = h.run(h.remove()).unwrap();
    assert_eq!(v["removed"], "A");
    assert_eq!(
        *h.calls.borrow(),
        [
            "--terminate A",
            "--export A",
            "--set-default B",
            "--unregister A"
        ]
    );
    let items = h.snapshot().unwrap();
    assert!(items[0].default && items[0].running && items[1].running);
}
#[test]
fn unsafe_transitions_never_unregister() {
    for fault in [
        "full",
        "interrupt",
        "swapped",
        "malformed",
        "started",
        "late",
        "default",
    ] {
        let h = Fake::new(fault);
        assert!(h.run(h.remove()).is_err(), "{fault}");
        assert!(
            !h.calls
                .borrow()
                .iter()
                .any(|s| s.starts_with("--unregister"))
        );
        if fault == "full" {
            assert!(h.calls.borrow().is_empty())
        }
        if fault == "interrupt" {
            assert_eq!(fs::read_dir(h.root.path()).unwrap().count(), 0)
        }
    }
}
#[test]
fn batch_preserves_individual_results() {
    let h = Fake::new("interrupt");
    let v = h.run(h.backup(&["A", "B"])).unwrap();
    assert_eq!(v["failed"], true);
    assert!(v["results"][0]["error"].is_string());
    assert!(v["results"][1]["backup"].is_string());
    let records = h.run(Request::Backups { root: h.dir() }).unwrap();
    assert_eq!(records["backups"].as_array().unwrap().len(), 1);
}
#[test]
fn fail_closed_on_protected_external_or_stale_target() {
    let h = Fake::new("");
    for names in [&["A", "docker-desktop"][..], &["A", "A"], &["missing"]] {
        assert!(h.run(h.backup(names)).is_err())
    }
    for name in ["B", "docker-desktop"] {
        assert!(
            h.run(Request::Uninstall {
                all: false,
                allow_external: false,
                names: vec![name.into()],
                confirm: vec![name.into()],
                root: Some(h.dir()),
                replacement: None
            })
            .is_err()
        )
    }
    let old = h.snapshot().unwrap();
    h.items.borrow_mut()[0].id = "changed".into();
    assert!(perform(&h, h.remove(), false, Some(old)).is_err());
    assert!(h.calls.borrow().is_empty())
}
#[test]
fn preview_and_default_selection_do_not_write() {
    let h = Fake::new("");
    assert!(perform(&h, h.remove(), true, None).is_ok());
    for replacement in [None, Some("A".into()), Some("docker-desktop".into())] {
        assert!(
            h.run(Request::Uninstall {
                all: false,
                allow_external: false,
                names: vec!["A".into()],
                root: Some(h.dir()),
                confirm: vec!["A".into()],
                replacement
            })
            .is_err()
        )
    }
    assert!(h.calls.borrow().is_empty());
    assert_eq!(fs::read_dir(h.root.path()).unwrap().count(), 0)
}
#[test]
fn corruption_blocks_restore_even_at_same_length() {
    for file in ["metadata.json", "filesystem.tar", "SHA256SUMS"] {
        let h = Fake::new("");
        let source = h.export();
        h.run(Request::Verify {
            source: source.clone(),
        })
        .unwrap();
        let p = Path::new(&source).join(file);
        let mut bytes = fs::read(&p).unwrap();
        bytes[0] ^= 1;
        fs::write(p, bytes).unwrap();
        assert!(
            h.run(Request::Restore {
                source,
                name: "Recovered".into(),
                location: format!("{}/new", h.dir())
            })
            .is_err()
        );
        assert!(!h.calls.borrow().iter().any(|s| s.starts_with("--import")));
    }
}
#[test]
fn recovery_is_separate_and_never_overwrites() {
    let h = Fake::new("");
    let source = h.export();
    let request = |name: &str| Request::Restore {
        source: source.clone(),
        name: name.into(),
        location: format!("{}/new", h.dir()),
    };
    assert!(h.run(request("B")).is_err());
    assert!(h.run(request("Recovered")).is_ok());
    assert!(h.run(request("Duplicate")).is_err());
    assert_eq!(h.items.borrow()[3].kind, Kind::Restored);
    assert_eq!(h.items.borrow()[1].name, "B")
}

#[test]
fn sealed_backup_cannot_be_substituted_by_another_valid_archive() {
    let h = Fake::new("");
    let first = h.export();
    let expected = archive::read(Path::new(&first)).unwrap();
    let other = h.run(h.backup(&["A"])).unwrap();
    let second = Path::new(other["results"][0]["backup"].as_str().unwrap());
    assert!(archive::seal(second, &expected).is_err());
}

#[test]
fn cancelled_batch_never_stops_remaining_instances() {
    let h = Fake::new("cancel");
    let result = h.run(h.backup(&["A", "B"])).unwrap();
    assert_eq!(result["interrupted"], true);
    assert_eq!(result["results"][1]["errorCode"], "backup.skipped");
    assert!(h.items.borrow()[1].running);
}

#[test]
fn inconsistent_registry_cannot_stop_or_remove_a_guest() {
    for fault in ["duplicate", "missing", "ambiguous"] {
        let h = Fake::new("");
        match fault {
            "duplicate" => h.items.borrow_mut()[1].id = "id-A".into(),
            "missing" => h.items.borrow_mut()[0].default = false,
            _ => h.items.borrow_mut()[1].default = true,
        }
        assert!(h.run(h.remove()).is_err());
        assert!(h.calls.borrow().is_empty());
    }
}

fn external(h: &Fake, name: &str, confirm: &str, allow_external: bool) -> Request {
    Request::Uninstall {
        all: false,
        names: vec![name.into()],
        confirm: vec![confirm.into()],
        root: Some(h.dir()),
        replacement: None,
        allow_external,
    }
}
#[test]
fn external_requires_both_consents_and_verified_backup() {
    let h = Fake::new("");
    let preview = perform(&h, external(&h, "B", "", false), true, None).unwrap();
    assert_eq!(preview["requiresExternalConsent"], true);
    assert_eq!(
        h.run(external(&h, "B", "B", false)).unwrap_err().reason,
        "uninstall.external"
    );
    assert_eq!(
        h.run(external(&h, "B", "A", true)).unwrap_err().reason,
        "uninstall.confirm"
    );
    assert!(h.calls.borrow().is_empty());
    let outcome = h.run(external(&h, "B", "B", true)).unwrap();
    assert_eq!(
        *h.calls.borrow(),
        ["--terminate B", "--export B", "--unregister B"]
    );
    archive::verify(Path::new(outcome["backup"].as_str().unwrap())).unwrap();
    assert!(h.items.borrow()[0].running);
}
#[test]
fn external_consent_cannot_override_protection_or_failed_backup() {
    for fault in ["malformed", "full", "cancel"] {
        let h = Fake::new(fault);
        assert!(h.run(external(&h, "B", "B", true)).is_err());
        assert!(
            !h.calls
                .borrow()
                .iter()
                .any(|c| c.starts_with("--unregister"))
        );
    }
    let h = Fake::new("");
    assert!(
        h.run(external(&h, "docker-desktop", "docker-desktop", true))
            .is_err()
    );
    h.items.borrow_mut()[1].kind = Kind::Unknown;
    assert!(h.run(external(&h, "B", "B", true)).is_err());
    assert!(h.calls.borrow().is_empty());
}

fn removal(names: &[&str], confirm: &[&str], root: Option<String>) -> Request {
    Request::Uninstall {
        names: names.iter().map(|s| s.to_string()).collect(),
        all: names.is_empty(),
        confirm: confirm.iter().map(|s| s.to_string()).collect(),
        root,
        allow_external: true,
        replacement: None,
    }
}
const LEGACY_DISK: &[u8] = br#"{"distro":"Original","location":"D:\\WSL\\Lab"}"#;

#[test]
fn legacy_disk_reservation_follows_the_path_even_after_a_rename() {
    let dir = r"\\?\d:\wsl\LAB\";
    assert_eq!(
        receipts::marker_name(dir),
        "linked-a7f1c8c206535b4257844ce0689ccc96c2cbece482df62dfe152c55121531ec0.json"
    );
    assert!(!receipts::linked(dir, None, None).unwrap());
    let marker = Some(LEGACY_DISK);
    let h = Fake::new("");
    let mut guest = item("B", Kind::External);
    guest.location = dir.into();
    for (current, old) in [(None, marker), (marker, None), (marker, marker)] {
        let linked = receipts::linked(dir, current, old).unwrap();
        guest.kind = receipts::classify(&guest, "SID", None, None, linked).unwrap();
        assert_eq!(guest.kind, Kind::Linked);
        h.items.borrow_mut()[1] = guest.clone();
        assert_eq!(
            h.run(external(&h, "B", "B", true)).unwrap_err().reason,
            "instance.linked"
        );
        assert!(h.run(full_request(&h, false, true)).is_err());
        assert!(h.calls.borrow().is_empty());
    }
}

#[test]
fn invalid_or_conflicting_disk_reservations_cannot_be_overridden() {
    let dir = r"D:\WSL\Lab";
    let wrong_name = br#"{"distro":"Second","location":"D:\\WSL\\Lab"}"#;
    assert!(receipts::linked(dir, Some(LEGACY_DISK), Some(wrong_name)).is_err());
    for damaged in [
        b"{".as_slice(),
        br#"{"distro":"","location":"D:\\WSL\\Lab"}"#,
        br#"{"distro":"Original","location":"D:\\WSL\\Other"}"#,
        br#"{"distro":"Original","location":"D:\\WSL\\Lab","extra":0}"#,
    ] {
        assert!(receipts::linked(dir, None, Some(damaged)).is_err());
        assert!(receipts::linked(dir, Some(LEGACY_DISK), Some(damaged)).is_err());
        assert!(receipts::linked(dir, Some(damaged), Some(LEGACY_DISK)).is_err());
    }
    let mut i = item("B", Kind::External);
    let record = serde_json::to_vec(&receipts::Recovery::new("SID", &i, &"a".repeat(64))).unwrap();
    assert!(receipts::classify(&i, "SID", None, Some(&record), true).is_err());
    assert!(receipts::classify(&i, "SID", Some(b"{}"), None, true).is_err());
    i.version = 1;
    assert!(receipts::classify(&i, "SID", None, None, true).is_err());
}

#[test]
fn restore_receipts_require_the_current_product_and_registration() {
    let guest = item("Saved", Kind::External);
    let mut receipt =
        serde_json::to_value(receipts::Recovery::new("SID", &guest, &"a".repeat(64))).unwrap();
    let classify = |receipt: &Value, sid: &str| {
        let data = serde_json::to_vec(receipt).unwrap();
        receipts::classify(&guest, sid, None, Some(&data), false)
    };
    assert_eq!(receipt["product"], "wslctl");
    assert_eq!(classify(&receipt, "SID").unwrap(), Kind::Restored);
    assert!(classify(&receipt, "other SID").is_err());
    receipt.as_object_mut().unwrap().remove("product");
    assert!(classify(&receipt, "SID").is_err());
    receipt["product"] = "wsl-devkit".into();
    assert!(classify(&receipt, "SID").is_err());
    receipt["product"] = "wslctl".into();
    receipt["instance"]["id"] = "replaced".into();
    assert!(classify(&receipt, "SID").is_err());
}

#[test]
fn linked_original_can_be_backed_up_but_never_unregistered() {
    let h = Fake::new("");
    h.items.borrow_mut()[1].kind = Kind::Linked;
    assert_eq!(
        h.run(external(&h, "B", "B", true)).unwrap_err().reason,
        "instance.linked"
    );
    assert!(h.run(full_request(&h, false, true)).is_err());
    assert!(h.run(removal(&[], &["A", "B"], None)).is_err());
    assert!(h.calls.borrow().is_empty());
    h.run(h.backup(&["B"])).unwrap();
    assert!(h.calls.borrow().iter().any(|c| c == "--export B"));
    let mut req = removal(&[], &["A"], None);
    if let Request::Uninstall { replacement, .. } = &mut req {
        *replacement = Some("B".into());
    }
    h.run(req).unwrap();
    assert!(!h.calls.borrow().iter().any(|c| c == "--unregister B"));
    assert!(
        h.items
            .borrow()
            .iter()
            .any(|i| i.kind == Kind::Linked && i.default)
    );
}
#[test]
fn all_without_backup_keeps_internal_and_removes_default_last() {
    let h = Fake::new("full");
    let v = h.run(removal(&[], &["A", "B"], None)).unwrap();
    assert_eq!(v["failed"], false);
    assert!(v["results"][0]["backup"].is_null());
    assert_eq!(
        *h.calls.borrow(),
        [
            "--terminate B",
            "--terminate A",
            "--unregister B",
            "--unregister A"
        ]
    );
    assert_eq!(*h.items.borrow(), [item("docker-desktop", Kind::Protected)]);
}
#[test]
fn all_requires_current_set_and_external_consent() {
    let h = Fake::new("");
    let plan = perform(&h, removal(&[], &[], None), true, None).unwrap();
    assert_eq!(plan["skipBackup"], true);
    assert_eq!(plan["preserved"][0], "docker-desktop");
    assert_eq!(plan["targets"].as_array().unwrap().len(), 2);
    for confirm in [&["A"][..], &["A", "A"], &["A", "B", "C"]] {
        assert!(h.run(removal(&[], confirm, None)).is_err());
    }
    let mut r = removal(&[], &["A", "B"], None);
    if let Request::Uninstall { allow_external, .. } = &mut r {
        *allow_external = false
    }
    assert!(h.run(r).is_err());
    h.items.borrow_mut().push(item("C", Kind::Restored));
    assert!(h.run(removal(&[], &["A", "B"], None)).is_err());
    assert!(h.run(removal(&["A", "B"], &["A", "B"], None)).is_err());
    assert!(h.calls.borrow().is_empty());
}
#[test]
fn batch_verifies_every_archive_before_removing_anything() {
    for fault in ["", "interrupt"] {
        let h = Fake::new(fault);
        let r = h.run(removal(&["A", "B"], &["B", "A"], Some(h.dir())));
        let calls = h.calls.borrow();
        assert_eq!(
            calls[..4],
            ["--terminate B", "--export B", "--terminate A", "--export A"]
        );
        if fault.is_empty() {
            assert_eq!(r.unwrap()["failed"], false);
            assert_eq!(calls[4..], ["--unregister B", "--unregister A"]);
        } else {
            assert!(r.is_err());
            assert_eq!(calls.len(), 4);
            assert_eq!(h.items.borrow().len(), 3);
        }
    }
}
#[test]
fn partial_removal_stops_and_reports_unprocessed_items() {
    let h = Fake::new("unregister");
    h.items.borrow_mut().push(item("C", Kind::Restored));
    let names = ["C", "B", "A"];
    let v = h.run(removal(&names, &names, None)).unwrap();
    assert_eq!(v["failed"], true);
    assert_eq!(v["results"][0]["removed"], "C");
    assert!(v["results"][1]["error"].is_string());
    assert_eq!(v["results"][2]["errorCode"], "uninstall.skipped");
    assert!(!h.calls.borrow().iter().any(|s| s == "--unregister A"));
}

fn full_request(h: &Fake, backup: bool, ack: bool) -> Request {
    Request::Purge {
        root: backup.then(|| h.dir()),
        confirm: h.items.borrow().iter().map(|i| i.name.clone()).collect(),
        platform_ack: ack,
    }
}

#[test]
fn purge_checks_admin_consent_identity_and_complete_set_before_stopping() {
    let h = Fake::new("notadmin");
    assert!(h.run(full_request(&h, false, true)).is_err());
    assert!(h.calls.borrow().is_empty());
    let h = Fake::new("");
    let preview = perform(&h, full_request(&h, false, false), true, None).unwrap();
    assert_eq!(preview["targets"].as_array().unwrap().len(), 3);
    assert_eq!(preview["platformPlan"].as_array().unwrap().len(), 3);
    assert!(h.run(full_request(&h, false, false)).is_err());
    let stale = full_request(&h, false, true);
    h.items.borrow_mut().push(item("C", Kind::External));
    assert!(h.run(stale).is_err());
    h.items.borrow_mut()[1].kind = Kind::Unknown;
    assert!(h.run(full_request(&h, false, true)).is_err());
    assert!(h.calls.borrow().is_empty());
}
#[test]
fn purge_handles_empty_install_and_internal_distributions() {
    for count in [0, 1, 3] {
        for backup in [true, false] {
            let h = Fake::new("");
            h.items.borrow_mut().truncate(count);
            let v = h.run(full_request(&h, backup, true)).unwrap();
            assert_eq!(v["platformRemoved"], true);
            assert_eq!(v["restartRequired"], true);
            assert_eq!(v["results"].as_array().unwrap().len(), count);
            assert!(h.items.borrow().is_empty());
            let calls = h.calls.borrow();
            assert_eq!(
                calls.iter().filter(|s| s.starts_with("--export ")).count(),
                if backup { count } else { 0 }
            );
            assert_eq!(
                calls[calls.len() - 3..],
                [
                    "WSL 运行时",
                    "Microsoft-Windows-Subsystem-Linux",
                    "VirtualMachinePlatform"
                ]
            );
        }
    }
}
#[test]
fn purge_stops_on_first_error_and_preserves_partial_results() {
    let h = Fake::new("unregister");
    let v = h.run(full_request(&h, false, true)).unwrap();
    assert_eq!(v["failed"], true);
    assert!(!h.calls.borrow().iter().any(|s| s == "WSL 运行时"));
    let h = Fake::new("component");
    let v = h.run(full_request(&h, false, true)).unwrap();
    assert_eq!(v["failed"], true);
    assert_eq!(v["platformCompleted"].as_array().unwrap().len(), 1);
    assert!(v["platformError"].is_string());
    assert!(
        !h.calls
            .borrow()
            .iter()
            .any(|s| s == "VirtualMachinePlatform")
    );
}

#[test]
fn progress_counts_only_planned_steps_and_uses_execution_order() {
    for backup in [false, true] {
        let h = Fake::new("");
        let events = crate::progress::capture(|| {
            h.run(full_request(&h, backup, true)).unwrap();
        });
        assert!(events.contains(&crate::progress::Event::Targets(vec![
            "B".into(),
            "docker-desktop".into(),
            "A".into()
        ])));
        let steps = events
            .iter()
            .filter_map(|e| match e {
                crate::progress::Event::Work {
                    completed, total, ..
                } => Some((*completed, *total)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let expected = if backup { 12 } else { 9 };
        assert_eq!(
            steps,
            (0..expected).map(|n| (n, expected)).collect::<Vec<_>>()
        );
    }
}
#[test]
fn interrupted_removal_never_reports_skipped_items_as_completed() {
    let h = Fake::new("unregister");
    let events = crate::progress::capture(|| {
        assert_eq!(
            h.run(full_request(&h, false, true)).unwrap()["failed"],
            true
        );
    });
    assert!(!events.iter().any(|e| matches!(
        e,
        crate::progress::Event::Item {
            status: "已注销",
            ..
        } | crate::progress::Event::Work { item: None, .. }
    )));
}

fn restart_fixture(fault: &'static str) -> Fake {
    let h = Fake::new(fault);
    let mut items = h.items.borrow_mut();
    items.extend([
        item("linked", Kind::Linked),
        item("broken", Kind::Unknown),
        item("restored", Kind::Restored),
        item("old", Kind::Managed),
        item("off", Kind::Managed),
    ]);
    for (n, i) in items.iter_mut().enumerate() {
        i.id = format!("{{01234567-89ab-cdef-0123-{n:012x}}}");
        i.version = if i.name == "old" { 1 } else { 2 };
        i.running = i.name != "off";
    }
    drop(items);
    h
}

#[test]
fn restart_only_confirmed_running_guests_one_at_a_time() {
    let h = restart_fixture("");
    let before = h.snapshot().unwrap();
    let preview = perform(&h, Request::RestartInstances, true, Some(before.clone())).unwrap();
    assert_eq!(preview["targets"].as_array().unwrap().len(), 3);
    assert!(h.run(Request::RestartInstances).is_err());
    assert!(h.calls.borrow().is_empty());
    // A new running guest is not in the confirmation and must never be restarted.
    h.items.borrow_mut().last_mut().unwrap().running = true;
    let live = h.snapshot().unwrap();
    let result = perform(&h, Request::RestartInstances, false, Some(before)).unwrap();
    assert_eq!(result["failed"], false);
    assert_eq!(h.snapshot().unwrap(), live);
    assert_eq!(
        &*h.calls.borrow(),
        &[
            "--terminate A",
            "start A",
            "--terminate B",
            "start B",
            "--terminate restored",
            "start restored",
        ]
    );
    assert!(h.startup_cleared.borrow().is_empty());
}

#[test]
fn restart_stops_on_identity_drift_or_an_unconfirmed_state_change() {
    for fault in [
        "stop-replaced",
        "stop-timeout",
        "start-failed",
        "start-replaced",
        "not-running",
    ] {
        let h = restart_fixture(fault);
        let bound = h.snapshot().unwrap();
        let result = perform(&h, Request::RestartInstances, false, Some(bound)).unwrap();
        assert_eq!(result["failed"], true);
        assert!(result["results"][0]["errorCode"].is_string());
        assert_eq!(result["results"][1]["skipped"], true);
        assert!(h.calls.borrow().iter().all(|call| call.ends_with(" A")));
    }
    let h = restart_fixture("");
    let prior = h.snapshot().unwrap();
    for n in [0, 1, 5] {
        h.items.borrow_mut()[n].running = false;
        let err = perform(&h, Request::RestartInstances, false, Some(prior.clone())).unwrap_err();
        assert_eq!(err.reason, "instance.changed");
        assert!(h.calls.borrow().is_empty());
        h.items.borrow_mut()[n].running = true;
    }
    h.items.borrow_mut()[1].id.push('x');
    assert!(perform(&h, Request::RestartInstances, false, Some(prior)).is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn only_termination_has_a_management_timeout() {
    assert_eq!(management_timeout(&["--terminate", "A"]), 90);
    assert_eq!(management_timeout(&["--export", "A", "file"]), 0);
    assert_eq!(management_timeout(&["--import", "A", "dir", "file"]), 0);
    assert_eq!(management_timeout(&["--unregister", "A"]), 0);
}

#[test]
fn unconfirmed_session_releases_only_its_own_child() {
    for fault in ["", "default-read-failed", "exited", "timeout", "changed"] {
        let h = restart_fixture(fault);
        let item = h.snapshot().unwrap()[0].clone();
        h.calls.borrow_mut().push("start A".into());
        if fault == "timeout" {
            h.items.borrow_mut()[0].running = false;
        } else if fault == "changed" {
            h.items.borrow_mut()[0].id.push('x');
        }
        let mut cleaned = false;
        let result = confirm_session(
            &h,
            &item,
            &mut cleaned,
            |_| Ok(fault != "exited"),
            |flag| *flag = true,
        );
        assert_eq!(result.is_ok(), fault.is_empty());
        assert_eq!(cleaned, !fault.is_empty());
        assert_eq!(&*h.calls.borrow(), &["start A"]);
    }
}

#[test]
fn preview_is_bound_to_one_unchanged_guest_and_cannot_overwrite() {
    let h = Fake::new("");
    let request = || Request::Backup {
        names: vec!["A".into()],
        preview: Some(1798800123456),
        root: h.dir(),
    };
    assert!(h.run(request()).is_err());
    let mut old = h.items.borrow().clone();
    old[0].running = false;
    assert!(perform(&h, request(), false, Some(old)).is_err());
    assert!(h.calls.borrow().is_empty());
    let current = h.items.borrow().clone();
    let result = perform(&h, request(), false, Some(current)).unwrap();
    let dir = h.root.path().join("backup-1798800123456-A");
    assert_eq!(result["results"][0]["backup"], dir.to_str().unwrap());
    let before = fs::read(dir.join("metadata.json")).unwrap();
    let current = h.items.borrow().clone();
    assert_eq!(
        perform(&h, request(), false, Some(current)).unwrap()["failed"],
        true
    );
    assert_eq!(fs::read(dir.join("metadata.json")).unwrap(), before);
    assert!(!backup_name("../A\\B:", 0).contains(['/', '\\', ':', '.']));
}

#[test]
fn backup_info_is_read_from_the_export_and_legacy_archives_still_verify() {
    use sha2::{Digest, Sha256};
    let h = Fake::new("");
    let original = item("A", Kind::Managed);
    let (dir, _) = archive::create(h.root.path(), &original, Some(true), None, |file| {
        let mut tar = tar::Builder::new(fs::File::create(file).unwrap());
        let mut elf = [0u8; 20];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        elf[18] = 62;
        for (path, bytes) in [
            (
                "usr/lib/os-release",
                b"ID=debian\nVERSION_ID=\"13\"\n".as_slice(),
            ),
            ("usr/bin/env", elf.as_slice()),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            tar.append_data(&mut header, path, bytes).unwrap();
        }
        tar.finish().unwrap();
        Ok(())
    })
    .unwrap();
    let verified = archive::verify(&dir).unwrap().0;
    let mut raw = serde_json::to_value(verified).unwrap();
    assert_eq!(raw["schema"], 2);
    assert_eq!(
        raw["instance"],
        serde_json::json!({"location":"path-A","kind":"Managed","wasRunning":true,
        "wasDefault":true,"autostart":true,"distribution":"debian","release":"13","architecture":"x86_64"})
    );
    raw.as_object_mut().unwrap().remove("instance");
    for schema in [1, 2] {
        raw["schema"] = serde_json::json!(schema);
        let bytes = serde_json::to_vec_pretty(&raw).unwrap();
        fs::write(dir.join("metadata.json"), &bytes).unwrap();
        fs::write(
            dir.join("SHA256SUMS"),
            format!(
                "{}  filesystem.tar\n{:x}  metadata.json\n",
                raw["sha256"].as_str().unwrap(),
                Sha256::digest(&bytes)
            ),
        )
        .unwrap();
        assert_eq!(archive::verify(&dir).is_ok(), schema == 1);
    }
}
