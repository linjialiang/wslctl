//! Idempotent post-registration setup. All writes consume the last guest snapshot.
//! A sealed checkpoint precedes each password change. On retry, confirmed credentials are retained.
use super::{Row, Setup};
use crate::{
    Failure, Result,
    accounts::{self, Action, Snapshot},
};
use zeroize::Zeroize;

pub const CREATE_INTERRUPTED: Failure = Failure::new(
    "accounts",
    "accounts.create-interrupted",
    "创建用户时中断，未设置新用户密码。请核实身份后在「账号管理」手动重置密码并配置密钥。",
);

fn invalid() -> Failure {
    Failure::new(
        "accounts",
        "accounts.identity",
        "实例或账号身份发生变化，请刷新并核实用户。",
    )
}

pub fn default_shell(s: &Snapshot) -> Option<usize> {
    ["/bin/bash", "/bin/sh", "/usr/bin/bash", "/bin/zsh"]
        .iter()
        .find_map(|opt| s.shells.iter().position(|path| path == opt))
        .or_else(|| {
            s.shells
                .iter()
                .position(|v| !v.ends_with("/false") && !v.ends_with("/nologin"))
        })
}

fn record(s: &mut Setup, snap: &Snapshot, save: &impl Fn(&Setup) -> Result<()>) -> Result<()> {
    if s.registration.is_empty() || snap.registration != s.registration {
        return Err(invalid());
    }
    s.ssh_ready = s.port.is_some() && snap.port == s.port && snap.reachable;
    for user in &snap.users {
        let existing = s
            .rows
            .iter()
            .position(|r| r.uid == user.uid || r.user == user.name);
        let r = if let Some(index) = existing {
            &mut s.rows[index]
        } else {
            s.rows.push(Row::new(&user.name, user.uid));
            s.rows.last_mut().ok_or_else(invalid)?
        };
        if r.uid != user.uid || r.user != user.name || (!r.home.is_empty() && r.home != user.home) {
            return Err(invalid());
        }
        r.home.clone_from(&user.home);
        r.shell.clone_from(&user.shell);
        r.status.clone_from(&user.password);
        r.public.clone_from(&user.public_key);
        r.private.clone_from(&user.private_key);
        r.login = if user.alias.is_empty() {
            String::new()
        } else {
            format!("ssh {}", user.alias)
        };
    }
    if s.rows.len() != snap.users.len() {
        return Err(invalid());
    }
    save(s)
}

pub fn provision(
    s: &mut Setup,
    mut snap: Snapshot,
    apply: impl Fn(&Snapshot, Action<'_>) -> Result<Snapshot>,
    save: impl Fn(&Setup) -> Result<()>,
) -> Result<()> {
    if s.ready || s.minimal || s.primary.is_empty() || s.instance.is_empty() {
        return Err(invalid());
    }
    if snap.initialization_required {
        return Err(Failure::new(
            "accounts",
            "accounts.init",
            "请先在终端完成发行版初始化，然后重新检查。",
        ));
    }
    record(s, &snap, &save)?;
    let requested = std::iter::once(s.primary.clone())
        .chain(s.extra.clone())
        .collect::<Vec<_>>();
    // A name alone cannot prove the account belongs to this installation. Never
    // adopt it for password, default-user or SSH changes after an interrupted create.
    if s.interrupted_user().is_some() {
        return Err(CREATE_INTERRUPTED);
    }
    for username in &requested {
        if !snap.users.iter().any(|u| u.name == *username) {
            let shell = snap
                .shells
                .get(default_shell(&snap).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            s.creating = Some(username.clone());
            save(s)?;
            snap = apply(
                &snap,
                Action::Create {
                    user: username,
                    shell,
                },
            )?;
            record(s, &snap, &|_| Ok(()))?;
            let r = s
                .rows
                .iter_mut()
                .find(|u| u.user == *username)
                .ok_or_else(invalid)?;
            r.password = accounts::random_password()?;
            s.creating = None;
            if let Err(e) = save(s) {
                s.creating = Some(username.clone());
                return Err(e);
            }
        }
    }
    for index in 0..s.rows.len() {
        let row = &mut s.rows[index];
        if row.applied {
            continue;
        }
        // A staged secret is not proof the old password can still be replaced.
        if row.uid == 0 && (!s.root_password || !matches!(row.status.as_str(), "locked" | "empty"))
        {
            row.password.zeroize();
            continue;
        }
        // A native OOBE password (including a locked account) is not ours to replace.
        let managed = !s.native
            && row.user == s.primary
            && row.status == "locked"
            && snap.users.iter().any(|x| x.name == s.primary && x.primary);
        if row.password.is_empty() && (row.uid == 0 || managed) {
            row.password = accounts::random_password()?;
            save(s)?;
        }
        let row = &s.rows[index];
        if row.password.is_empty() {
            continue;
        }
        snap = apply(&snap, Action::Password(row.uid, &row.password))?;
        s.rows[index].applied = true;
        record(s, &snap, &save)?;
    }
    if s.native {
        let user = snap
            .users
            .iter()
            .find(|u| u.name == s.primary)
            .ok_or_else(invalid)?;
        if !user.default {
            snap = apply(&snap, Action::Default(user.uid))?;
            record(s, &snap, &save)?;
        }
    }
    if let Some(p) = s.port {
        snap = apply(&snap, Action::EnableSsh(p))?;
        record(s, &snap, &save)?;
        for row in 0..s.rows.len() {
            let uid = s.rows[row].uid;
            if uid != 0 && !requested.contains(&s.rows[row].user) {
                continue;
            }
            let user = snap
                .users
                .iter()
                .find(|u| u.uid == uid)
                .ok_or_else(invalid)?;
            if user.authorized && !user.alias.is_empty() {
                continue;
            }
            snap = apply(&snap, Action::Authorize(uid, ""))?;
            record(s, &snap, &save)?;
        }
    }
    s.ready = true;
    save(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::User;
    use std::cell::{Cell, RefCell};

    fn fixture(name: &str, id: u32) -> User {
        User {
            uid: id,
            name: name.into(),
            shell: "/bin/bash".into(),
            home: format!("/home/{name}"),
            password: "locked".into(),
            primary: id == 1000,
            default: id == 1000,
            authorized: false,
            alias: String::new(),
            private_key: String::new(),
            public_key: String::new(),
            fingerprint: String::new(),
            encrypted: false,
            ..Default::default()
        }
    }
    fn snapshot() -> Snapshot {
        Snapshot {
            users: vec![fixture("root", 0), fixture("dev", 1000)],
            shells: vec!["/bin/false".into(), "/bin/bash".into()],
            port: Some(22),
            reachable: true,
            initialization_required: false,
            scope: "trusted".into(),
            registration: "guid".into(),
        }
    }
    fn setup() -> Setup {
        Setup {
            instance: "work".into(),
            registration: "guid".into(),
            primary: "dev".into(),
            extra: vec!["extra".into()],
            port: Some(22),
            ..Setup::default()
        }
    }
    #[test]
    fn interrupted_create_does_not_adopt_an_unverified_user() {
        let mut plan = setup();
        let checkpoint = RefCell::new(Vec::new());
        let after_create = RefCell::new(snapshot());
        let save = |s: &Setup| {
            *checkpoint.borrow_mut() = serde_json::to_vec(s).unwrap();
            Ok(())
        };
        let result = provision(
            &mut plan,
            snapshot(),
            |view, action| {
                let Action::Create { user, .. } = action else {
                    panic!("unexpected write");
                };
                let saved: Setup = serde_json::from_slice(&checkpoint.borrow()).unwrap();
                assert_eq!(saved.creating.as_deref(), Some(user));
                let mut next = view.clone();
                next.users.push(fixture(user, 1001));
                *after_create.borrow_mut() = next.clone();
                Ok(next)
            },
            |s| {
                if s.rows.iter().any(|r| r.user == "extra") {
                    return Err(invalid()); // Guest creation succeeded, checkpoint failed.
                }
                save(s)
            },
        );
        assert!(result.is_err());
        for _ in 0..2 {
            let mut resumed: Setup = serde_json::from_slice(&checkpoint.borrow()).unwrap();
            let failure = provision(
                &mut resumed,
                after_create.borrow().clone(),
                |_, _| panic!("no changes to an unverified account"),
                save,
            )
            .unwrap_err();
            assert_eq!(failure.reason, "accounts.create-interrupted");
            assert_eq!(resumed.interrupted_user(), Some("extra"));
            assert!(!resumed.ready);
            assert!(resumed.rows.iter().all(|r| r.shown_password().is_empty()));
        }
    }
    #[test]
    fn root_requires_opt_in_and_known_locked_or_empty_password() {
        for status in ["locked", "empty", "set", "unknown"] {
            for requested in [true, false] {
                for staged in [true, false] {
                    let mut plan = setup();
                    plan.native = true;
                    plan.port = None;
                    plan.extra.clear();
                    plan.root_password = requested;
                    let mut view = snapshot();
                    view.users[0].password = status.into();
                    if staged {
                        record(&mut plan, &view, &|_| Ok(())).unwrap();
                        plan.rows[0].password = "pending".into();
                    }
                    let expected = requested && matches!(status, "locked" | "empty");
                    provision(
                        &mut plan,
                        view,
                        |snap, op| {
                            assert!(expected);
                            assert!(matches!(op, Action::Password(0, value) if !value.is_empty()));
                            let mut next = snap.clone();
                            next.users[0].password = "set".into();
                            Ok(next)
                        },
                        |_| Ok(()),
                    )
                    .unwrap();
                    assert!(plan.ready);
                    assert_eq!(plan.rows[0].applied, expected);
                    assert_eq!(!plan.rows[0].password.is_empty(), expected);
                }
            }
        }
    }
    #[test]
    fn interruption_preserves_applied_passwords_on_resume() {
        let mut plan = setup();
        let checkpoint = RefCell::new(Vec::new());
        let current = RefCell::new(snapshot());
        let fail = Cell::new(true);
        let change = |s: &Snapshot, op: Action<'_>| {
            assert_eq!(*current.borrow(), *s);
            let mut next = s.clone();
            match op {
                Action::Create { user, shell } => {
                    assert_eq!(shell, "/bin/bash");
                    next.users.push(fixture(user, 1001))
                }
                Action::Password(uid, value) => {
                    assert_ne!(uid, 0);
                    let row = next.users.iter_mut().find(|u| u.uid == uid).unwrap();
                    assert_eq!(row.password, "locked");
                    assert!(!value.is_empty());
                    let plan: Setup = serde_json::from_slice(&checkpoint.borrow()).unwrap();
                    assert!(
                        plan.rows
                            .iter()
                            .any(|r| r.uid == uid && r.password == value && !r.applied)
                    );
                    row.password = "set".into();
                }
                Action::EnableSsh(22) => {
                    if fail.replace(false) {
                        return Err(invalid());
                    }
                }
                Action::Authorize(uid, "") => {
                    let row = next.users.iter_mut().find(|u| u.uid == uid).unwrap();
                    row.authorized = true;
                    row.alias = format!("work-{}", row.name);
                }
                _ => panic!("unexpected operation"),
            }
            *current.borrow_mut() = next.clone();
            Ok(next)
        };
        let save = |s: &Setup| {
            *checkpoint.borrow_mut() = serde_json::to_vec(s).unwrap();
            Ok(())
        };
        assert!(provision(&mut plan, snapshot(), change, save).is_err());
        assert!(!plan.ready && !fail.get());
        let mut resumed: Setup = serde_json::from_slice(&checkpoint.borrow()).unwrap();
        let snap = current.borrow().clone();
        provision(&mut resumed, snap, change, save).unwrap();
        assert!(resumed.ready && resumed.ssh_ready);
        assert_eq!(resumed.rows[0].login, "ssh work-root");
        assert_eq!(resumed.rows[0].shown_password(), "");
        for index in 1..3 {
            assert!(!plan.rows[index].shown_password().is_empty());
            assert_eq!(
                resumed.rows[index].shown_password(),
                plan.rows[index].shown_password()
            );
        }
    }
    #[test]
    fn native_initialization_and_snapshot_changes_stop_writes() {
        let mut plan = setup();
        plan.native = true;
        plan.extra.clear();
        plan.port = None;
        let mut snap = snapshot();
        snap.initialization_required = true;
        let run = |s: &mut Setup, view: Snapshot| {
            provision(s, view, |_, _| panic!("unexpected write"), |_| Ok(()))
        };
        assert!(run(&mut plan, snap.clone()).is_err());
        snap.initialization_required = false;
        snap.registration = "other".into();
        assert!(run(&mut plan, snap).is_err());
        run(&mut plan, snapshot()).unwrap();
        assert!(plan.rows.iter().all(|r| r.password.is_empty()));
        plan.ready = false;
        let mut changed = snapshot();
        changed.users[1].home = "/home/reused".into();
        assert!(run(&mut plan, changed).is_err());
    }
}
