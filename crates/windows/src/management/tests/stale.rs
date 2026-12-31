use super::*;

const ID: &str = "{eeeeeeee-aaaa-4444-8888-aaaaaaaaaaaa}";

fn stale(origin: Kind, fault: &'static str) -> Fake {
    let h = Fake::new(fault);
    h.items.borrow_mut()[1] = Instance {
        id: ID.into(),
        location: r"D:\WSL\B".into(),
        running: false,
        ..item("B", Kind::Unknown)
    };
    h.issues.borrow_mut().insert(
        ID.into(),
        InstanceIssue {
            reason: IssueReason::MissingDirectory,
            origin: Some(origin),
            can_cleanup: true,
        },
    );
    h
}

fn cleanup() -> Request {
    confirmed(false, None)
}

fn confirmed(allow_external: bool, replacement: Option<&str>) -> Request {
    Request::CleanupStale {
        name: "B".into(),
        registration: Some(ID.into()),
        confirm: Some("B".into()),
        no_backup: true,
        allow_external,
        replacement: replacement.map(str::to_owned),
        expected_origin: None,
    }
}

#[test]
fn stale_diagnostics_never_grant_ordinary_uninstall_or_purge() {
    let h = stale(Kind::Managed, "");
    let list = h.run(Request::Instances).unwrap();
    assert_eq!(list["instances"][1]["kind"], "Unknown");
    assert_eq!(list["issues"][ID]["reason"], "missingDirectory");
    assert_eq!(list["issues"][ID]["canCleanup"], true);
    let all = perform(&h, removal(&[], &[], None), true, None).unwrap();
    assert_eq!(all["targets"].as_array().unwrap().len(), 1);
    assert_eq!(all["targets"][0]["name"], "A");
    assert!(h.run(removal(&["B"], &["B"], None)).is_err());
    assert!(h.run(full_request(&h, false, true)).is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn cleanup_requires_exact_registration_name_and_no_backup_consent() {
    let h = stale(Kind::Managed, "");
    for (id, name, consent, origin) in [
        (None, Some("B"), true, None),
        (Some("other"), Some("B"), true, None),
        (Some(ID), None, true, None),
        (Some(ID), Some("b"), true, None),
        (Some(ID), Some("B"), false, None),
        (Some(ID), Some("B"), true, Some(Kind::External)),
    ] {
        let request = Request::CleanupStale {
            name: "B".into(),
            registration: id.map(str::to_owned),
            confirm: name.map(str::to_owned),
            no_backup: consent,
            allow_external: true,
            replacement: None,
            expected_origin: origin,
        };
        assert!(h.run(request).is_err());
    }
    let old = h.snapshot().unwrap();
    h.items.borrow_mut()[1].location = r"D:\WSL\moved".into();
    assert!(perform(&h, cleanup(), false, Some(old)).is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn cleanup_rejects_running_protected_and_uncertain_targets() {
    let h = stale(Kind::Managed, "");
    h.items.borrow_mut()[1].running = true;
    assert!(h.run(cleanup()).is_err());
    h.items.borrow_mut()[1].running = false;
    h.issues.borrow_mut().get_mut(ID).unwrap().can_cleanup = false;
    assert!(h.run(cleanup()).is_err());
    h.issues.borrow_mut().get_mut(ID).unwrap().can_cleanup = true;
    // Even a contradictory eligibility flag cannot authorize another reason.
    for reason in [
        IssueReason::DiskUnavailable,
        IssueReason::AccessDenied,
        IssueReason::UnsafePath,
        IssueReason::ReceiptMismatch,
        IssueReason::RegistrationConflict,
        IssueReason::LinkedDisk,
        IssueReason::Protected,
        IssueReason::Running,
        IssueReason::Pending,
        IssueReason::Unverified,
    ] {
        h.issues.borrow_mut().get_mut(ID).unwrap().reason = reason;
        assert!(h.run(cleanup()).is_err());
    }
    h.issues.borrow_mut().clear();
    assert!(h.run(cleanup()).is_err());
    assert!(h.calls.borrow().is_empty());
    for origin in [Kind::Linked, Kind::Protected, Kind::Unknown] {
        let h = stale(origin, "");
        assert!(h.run(confirmed(true, None)).is_err());
        assert!(h.calls.borrow().is_empty());
    }
}

#[test]
fn only_the_nondefault_registration_can_be_cleaned_first_when_all_are_stale() {
    let h = stale(Kind::Managed, "");
    let other = "{11111111-aaaa-4444-8888-aaaaaaaaaaaa}";
    h.items.borrow_mut().truncate(2);
    h.items.borrow_mut()[0] = Instance {
        id: other.into(),
        location: r"D:\WSL\A".into(),
        running: false,
        ..item("A", Kind::Unknown)
    };
    let issue = h.issues.borrow()[ID];
    h.issues.borrow_mut().insert(other.into(), issue);
    let list = h.run(Request::Instances).unwrap();
    assert_eq!(list["issues"][other]["reason"], "defaultBlocked");
    assert_eq!(list["issues"][other]["canCleanup"], false);
    assert_eq!(list["issues"][ID]["canCleanup"], true);
    let default = Request::CleanupStale {
        name: "A".into(),
        registration: Some(other.into()),
        confirm: Some("A".into()),
        no_backup: true,
        allow_external: false,
        replacement: None,
        expected_origin: Some(Kind::Managed),
    };
    assert!(h.run(default.clone()).is_err());
    h.run(cleanup()).unwrap();
    let refreshed = h.run(Request::Instances).unwrap();
    assert_eq!(refreshed["issues"][other]["canCleanup"], true);
    h.run(default).unwrap();
    assert_eq!(*h.calls.borrow(), ["--unregister B", "--unregister A"]);
    assert!(h.items.borrow().is_empty());
}

#[test]
fn cleanup_retires_the_original_receipt_and_unblocks_a_separate_purge() {
    for origin in [Kind::Managed, Kind::Restored] {
        let h = stale(origin, "");
        let before = h.snapshot().unwrap();
        let result = perform(&h, cleanup(), false, Some(before.clone())).unwrap();
        assert_eq!(result["removed"], "B");
        assert_eq!(result["staleRegistration"], true);
        assert_eq!(*h.calls.borrow(), ["--unregister B"]);
        assert_eq!(*h.startup_cleared.borrow(), ["B"]);
        assert_eq!(*h.archived.borrow(), [("B".into(), origin)]);
        assert_eq!(*h.items.borrow(), [before[0].clone(), before[2].clone()]);
        assert!(h.run(cleanup()).is_err());
        assert_eq!(
            h.run(full_request(&h, false, true)).unwrap()["platformRemoved"],
            true
        );
    }
}

#[test]
fn cleanup_previews_external_default_and_requires_both_consents() {
    let h = stale(Kind::External, "");
    for i in &mut *h.items.borrow_mut() {
        i.default = i.name == "B";
    }
    let preview = Request::CleanupStale {
        name: "B".into(),
        registration: None,
        confirm: None,
        no_backup: false,
        allow_external: false,
        replacement: None,
        expected_origin: None,
    };
    let plan = perform(&h, preview, true, None).unwrap();
    assert_eq!(plan["target"]["id"], ID);
    assert_eq!(plan["requiresExternalConsent"], true);
    assert_eq!(plan["requiresNewDefault"], true);
    assert_eq!(plan["skipBackup"], true);
    assert!(h.run(confirmed(false, Some("A"))).is_err());
    assert!(h.run(confirmed(true, None)).is_err());
    assert!(h.run(confirmed(true, Some("docker-desktop"))).is_err());
    assert!(h.calls.borrow().is_empty());
    h.run(confirmed(true, Some("A"))).unwrap();
    assert_eq!(*h.calls.borrow(), ["--set-default A", "--unregister B"]);
    assert!(h.items.borrow()[0].default);
    assert!(h.archived.borrow().is_empty());
}

#[test]
fn cleanup_rechecks_missing_directory_and_identity_after_default_switch() {
    for fault in ["late", "default", "directory-restored", "owner-changed"] {
        let h = stale(Kind::Managed, fault);
        for i in &mut *h.items.borrow_mut() {
            i.default = i.name == "B";
        }
        assert!(h.run(confirmed(false, Some("A"))).is_err(), "{fault}");
        assert_eq!(*h.calls.borrow(), ["--set-default A"]);
    }
}

#[test]
fn cleanup_never_retries_or_retires_an_unverified_registration() {
    for fault in [
        "unregister",
        "registration-remains",
        "other-replaced",
        "archive",
    ] {
        let h = stale(Kind::Managed, fault);
        assert!(h.run(cleanup()).is_err(), "{fault}");
        assert_eq!(*h.calls.borrow(), ["--unregister B"]);
        assert!(h.archived.borrow().is_empty());
        if fault != "archive" {
            assert!(h.startup_cleared.borrow().is_empty());
        }
    }
}
