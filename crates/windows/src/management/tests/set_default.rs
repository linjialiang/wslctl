use super::*;
use serde_json::json;

fn request(name: &str) -> Request {
    Request::SetDefault { name: name.into() }
}

#[test]
fn preview_then_switch_once_without_touching_sessions_or_disks() {
    for kind in [Kind::Managed, Kind::External, Kind::Restored, Kind::Linked] {
        for running in [true, false] {
            let h = Fake::new("sort-default-first");
            let name = "Debian 工作";
            h.items.borrow_mut()[1] = Instance {
                running,
                ..item(name, kind)
            };
            let before = h.snapshot().unwrap();
            let plan = perform(&h, request(name), true, None).unwrap();
            assert_eq!(
                plan,
                json!({
                    "previousDefault": "A", "newDefault": name, "wouldChange": true, "changed": false
                })
            );
            assert!(h.calls.borrow().is_empty());
            assert_eq!(h.snapshot().unwrap(), before);
            let result = perform(&h, request(name), false, Some(before.clone())).unwrap();
            assert_eq!(
                result,
                json!({
                    "previousDefault": "A", "newDefault": name, "wouldChange": true, "changed": true
                })
            );
            let mut expected = before;
            expected[0].default = false;
            expected[1].default = true;
            expected.swap(0, 1);
            assert_eq!(h.snapshot().unwrap(), expected);
            assert_eq!(
                h.run(request(name)).unwrap(),
                json!({
                    "previousDefault": name, "newDefault": name, "wouldChange": false, "changed": false
                })
            );
            assert_eq!(*h.calls.borrow(), ["--set-default Debian 工作"]);
            assert!(h.archived.borrow().is_empty() && h.startup_cleared.borrow().is_empty());
        }
    }
}

#[test]
fn only_an_exact_eligible_registration_can_be_promoted() {
    let h = Fake::new("");
    for name in ["", "b", "missing", "docker-desktop"] {
        assert!(h.run(request(name)).is_err());
    }
    for kind in [Kind::Unknown, Kind::Protected] {
        h.items.borrow_mut()[1].kind = kind;
        assert!(perform(&h, request("B"), true, None).is_err());
        assert!(h.run(request("B")).is_err());
    }
    h.items.borrow_mut()[1].kind = Kind::External;
    h.items.borrow_mut().push(item("b", Kind::External));
    assert!(h.run(request("B")).is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn reject_a_changed_registration_or_default_before_writing() {
    for change in ["id", "location", "owner", "version", "default"] {
        let h = Fake::new("");
        let before = h.snapshot().unwrap();
        match change {
            "id" => h.items.borrow_mut()[1].id.push('x'),
            "location" => h.items.borrow_mut()[1].location.push('x'),
            "owner" => h.items.borrow_mut()[1].kind = Kind::Managed,
            "version" => h.items.borrow_mut()[1].version = 1,
            _ => {
                h.items.borrow_mut()[0].default = false;
                h.items.borrow_mut()[1].default = true;
            }
        }
        assert!(
            perform(&h, request("B"), false, Some(before)).is_err(),
            "{change}"
        );
        assert!(h.calls.borrow().is_empty(), "{change}");
    }
    // A noninteractive CLI invocation also checks for a replacement just before writing.
    let h = Fake::new("replace-before-default");
    assert!(h.run(request("B")).is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn an_unconfirmed_switch_never_retries_or_rolls_back_by_name() {
    for fault in [
        "default",
        "default-failed",
        "default-read-failed",
        "default-target-replaced",
        "late",
        "default-cancelled",
        "default-read-cancelled",
    ] {
        let h = Fake::new(fault);
        let err = h.run(request("B")).unwrap_err();
        if fault.ends_with("-cancelled") {
            assert_eq!(err.code, 130);
        } else {
            assert_eq!(err.reason, "instance.set-default", "{fault}");
        }
        assert_eq!(*h.calls.borrow(), ["--set-default B"]);
    }
}
