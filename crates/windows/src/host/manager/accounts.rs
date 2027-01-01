//! Inspect the requested registration only. Bind every write to both Windows
//! identity and the Linux account observed by the GUI/CLI.
use super::{
    super::ssh_guest::{self, Guest},
    *,
};
use crate::{
    accounts::{Action, INPUT, PORT, Snapshot, User, available},
    library::policy::{select, token},
    ssh::material::CONFLICT,
};
use wslctl_protocol::accounts::{self as policy, Change, Edit, Identity};
mod credentials;

const FAILED: Failure = Failure::new(
    "accounts",
    "accounts.change",
    "账号变更未完成。请核对发行版工具、账号占用、主目录和权限，刷新后再试。",
);
const PROTECTED: Failure = Failure::new(
    "accounts",
    "accounts.protected",
    "不能删除 root、默认用户或主账号。请先更换默认用户并重启目标实例。",
);
const SSH: Failure = Failure::new(
    "accounts",
    "accounts.ssh",
    "SSH 服务配置未通过验证，请检查 systemd、软件源、端口和现有 sshd 配置。",
);

struct Context<'a> {
    h: &'a WindowsManager,
    instance: &'a Instance,
    all: &'a [Instance],
    scope: String,
    root: Guest<'a>,
}
fn record(u: &User) -> Identity {
    Identity {
        uid: u.uid,
        name: u.name.clone(),
        home: u.home.clone(),
        shell: u.shell.clone(),
    }
}

use crate::accounts::discovery::{default_from, oobe_pending};
impl Context<'_> {
    fn verify(&self) -> Result<()> {
        let t = Target {
            distro: self.instance.name.clone(),
            location: self.instance.location.clone(),
        };
        if identity(&t)? != self.instance.id {
            return Err(CONFLICT);
        }
        Ok(())
    }
    fn effective_uid(&self) -> Option<u32> {
        Guest {
            guid: self.root.guid,
            user: None,
        }
        .read(&["id", "-u"])
        .ok()?
        .trim()
        .parse()
        .ok()
    }
    fn read_optional(&self, path: &str) -> Result<String> {
        let out = self.root.run(&["cat", path])?;
        if out.code == 0 {
            Ok(out.text)
        } else if out.diagnostic.contains("No such file or directory") {
            Ok(String::new())
        } else {
            Err(FAILED)
        }
    }
    fn task(&self) -> Result<Option<Task>> {
        if self.instance.kind != Kind::Managed {
            return Ok(None);
        }
        let path = self.h.receipt(&self.instance.name, false);
        let bytes = checked_read(&path)?.ok_or(CONFLICT)?;
        let task: Task = serde_json::from_slice(&bytes).map_err(|_| CONFLICT)?;
        if !task.matches_completed(&self.h.sid, &self.instance.name, self.root.guid) {
            return Err(CONFLICT);
        }
        Ok(Some(task))
    }
    fn snapshot(&self) -> Result<Snapshot> {
        self.verify()?;
        let users = policy::users(&self.root.read(&["cat", "/etc/passwd"])?).ok_or(FAILED)?;
        let configured = default_from(&self.read_optional("/etc/wsl.conf")?)?;
        let primary = self.task()?.and_then(|t| t.base_user);
        let init = oobe_pending(
            &self.read_optional("/etc/wsl-distribution.conf")?,
            &users,
            configured.as_deref(),
            primary.as_deref(),
        );
        let default_uid = if init || configured.is_some() {
            None
        } else {
            self.effective_uid()
        };
        let passwd = self.root.read(&["passwd", "-Sa"]).unwrap_or_default();
        let contents = self.read_optional("/etc/shells")?;
        let mut choices = contents
            .lines()
            .map(str::trim)
            .chain([
                "/bin/sh",
                "/bin/false",
                "/usr/bin/false",
                "/sbin/nologin",
                "/usr/sbin/nologin",
                "/bin/nologin",
                "/usr/bin/nologin",
            ])
            .filter(|p| policy::shell_path(p))
            .collect::<Vec<_>>();
        choices.sort();
        choices.dedup();
        if choices.len() > 64 {
            return Err(FAILED);
        }
        let mut args = vec!["stat", "-Lc", "%n:%u:%f", "--"];
        args.extend_from_slice(&choices);
        let output = self.root.run(&args)?;
        let mut shells = vec![];
        for line in output.text.lines() {
            if let Some((path, m)) = line.split_once(":0:")
                && choices.contains(&path)
                && let Ok(n) = u32::from_str_radix(m, 16)
                && n & 0o170022 == 0o100000
                && n & 0o111 != 0
            {
                shells.push(path.to_owned());
            }
        }
        let port = ssh_guest::listening(self.root.guid);
        let reachable = port.is_some_and(|p| credentials::verified(&self.root, p));
        let debian = self
            .root
            .read(&["cat", "/etc/os-release"])
            .is_ok_and(|s| policy::debian(&s));
        let mut list = vec![];
        for user in users {
            let state = passwd
                .lines()
                .find_map(|line| {
                    let mut words = line.split_ascii_whitespace();
                    if words.next() != Some(user.name.as_str()) {
                        return None;
                    }
                    match words.next()? {
                        "L" | "LK" => Some("locked"),
                        "P" | "PS" => Some("set"),
                        "NP" => Some("empty"),
                        _ => None,
                    }
                })
                .unwrap_or("unknown");
            let default = configured
                .as_ref()
                .map_or(default_uid == Some(user.uid), |n| *n == user.name);
            let mirrors = if debian {
                self.read_optional(&policy::Mirrors::path(user.uid))
                    .ok()
                    .and_then(|s| policy::Mirrors::read(&user, &s))
            } else {
                None
            };
            let view = User {
                mirrors,
                uid: user.uid,
                default,
                primary: primary.as_ref() == Some(&user.name),
                password: state.into(),
                home: user.home,
                name: user.name,
                shell: user.shell,
                ..Default::default()
            };
            list.push(view.inspected(|u| credentials::inspect(self, u)));
        }
        self.verify()?;
        Ok(Snapshot {
            users: list,
            shells,
            port,
            reachable,
            initialization_required: init,
            scope: self.scope.clone(),
            registration: self.instance.id.clone(),
        })
    }
    fn change(&self, c: Change) -> Result<()> {
        self.verify()?;
        let error = if matches!(c, Change::Ssh { .. }) {
            SSH
        } else {
            FAILED
        };
        self.root
            .invoke(0, &c, policy::MANAGE, "applied")
            .map_err(|e| {
                if matches!(c, Change::Ssh { .. }) && e.reason == "accounts.ssh-apt" {
                    e
                } else {
                    error
                }
            })?;
        self.verify()
    }
    fn default_account(&self, store: &Store, snapshot: &Snapshot, user: &User) -> Result<()> {
        if user.uid == 0 || !policy::interactive(&user.shell) {
            return Err(INPUT);
        }
        let previous = snapshot
            .users
            .iter()
            .find(|u| u.primary && u.uid != user.uid);
        let task = if let Some(old) = previous {
            old.verified()?;
            let mut task = self.task()?.ok_or(CONFLICT)?;
            if task.base_user.as_ref() != Some(&old.name) || task.version_id.is_none() {
                return Err(CONFLICT);
            }
            task.base_user = Some(user.name.clone());
            task.validate(&self.h.sid).map_err(|_| CONFLICT)?;
            Some(task)
        } else {
            None
        };
        self.change(Change::Modify {
            user: record(user),
            edit: Edit::Default {
                replace: previous.map(record),
            },
        })?;
        if let Some(task) = task {
            store.replace_completed(&task).map_err(storage)?;
        }
        Ok(())
    }
    fn apply(&self, store: &Store, s: &Snapshot, action: Action<'_>) -> Result<()> {
        if s.initialization_required {
            return Err(FAILED);
        }
        let find = |uid| {
            s.users
                .iter()
                .find(|u| u.uid == uid)
                .ok_or(INPUT)?
                .verified()
        };
        let shell = |path: &str| {
            if s.shells.iter().any(|v| v == path) {
                Ok(path.to_owned())
            } else {
                Err(INPUT)
            }
        };
        let modify = |u: &User, edit| {
            self.change(Change::Modify {
                user: record(u),
                edit,
            })
        };
        match action {
            Action::Create { user, shell: path } => {
                if wslctl_engine::validate_new_user(user).is_err() {
                    return Err(INPUT);
                }
                self.change(Change::Create {
                    name: user.to_owned(),
                    shell: shell(path)?,
                })
            }
            Action::Default(uid) => self.default_account(store, s, find(uid)?),
            Action::Delete(uid) => {
                let user = find(uid)?;
                if uid == 0
                    || user.primary
                    || user.default
                    || self.effective_uid().is_none_or(|v| v == uid)
                {
                    return Err(PROTECTED);
                }
                modify(user, Edit::CheckDelete)?;
                credentials::delete(self, user)?;
                modify(user, Edit::Delete)
            }
            Action::Mirrors(uid, node, pnpm) => {
                let user = find(uid)?;
                let expected = user.mirrors.clone().ok_or(INPUT)?;
                let desired = policy::Mirrors::new(node, pnpm).ok_or(INPUT)?;
                modify(user, Edit::Mirrors { expected, desired })
            }
            Action::Shell(uid, path) if uid > 0 => modify(find(uid)?, Edit::Shell(shell(path)?)),
            Action::Password(uid, password) if policy::valid_password(password) => {
                modify(find(uid)?, Edit::Password(password.to_owned()))
            }
            Action::DisablePassword(uid) => modify(find(uid)?, Edit::DisablePassword),
            Action::Authorize(uid, _)
            | Action::Rotate(uid, _)
            | Action::Bind(uid, _)
            | Action::Clear { uid, .. } => credentials::key(self, find(uid)?, s.port, action),
            Action::EnableSsh(port) => {
                if Some(port) != s.port {
                    available(port)?;
                }
                credentials::check_reserved(self.h, self.all, Some(self.root.guid), port)?;
                let proxy = if self.root.run(&["test", "-x", "/usr/sbin/sshd"])?.code == 0
                    && self.root.run(&["test", "-x", "/usr/bin/ss"])?.code == 0
                {
                    None
                } else {
                    let route = crate::preferences::guest_endpoint(self.root.guid)?;
                    if self.root.run(&["test", "-x", "/usr/bin/apt-get"])?.code == 0 {
                        wslctl_protocol::apt_proxy_args(route.as_deref())
                            .map_err(|_| crate::preferences::APT_PROXY)?;
                    }
                    route
                };
                self.change(Change::Ssh { port, proxy })?;
                if ssh_guest::listening(self.root.guid) != Some(port) {
                    return Err(SSH);
                }
                credentials::sync_port(self, s, port)?;
                // Only publish software for a verified managed Debian receipt,
                // never for a native, restored or older un-upgraded instance.
                if let Some(mut task) = self.task()?
                    && task.base_user.is_some()
                    && task.version_id.is_some()
                    && task.validate(&self.h.sid).is_ok()
                    && !task.software.effective().has("ssh")
                {
                    let installed = self.root.read(&[
                        "dpkg-query",
                        "-W",
                        "-f=${db:Status-Status}\\n",
                        "openssh-server",
                        "iproute2",
                    ])?;
                    if installed.lines().collect::<Vec<_>>() != ["installed", "installed"] {
                        return Err(SSH);
                    }
                    task.software
                        .add_components(&wslctl_engine::Selection::parse("ssh").map_err(|_| SSH)?);
                    self.verify()?;
                    store.replace_completed(&task).map_err(storage)?;
                }
                Ok(())
            }
            _ => Err(INPUT),
        }
    }
}
pub(crate) fn unreserved(port: u16) -> Result<()> {
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    let all = h.snapshot()?;
    credentials::check_reserved(&h, &all, None, port)
}
pub(crate) fn run(
    name: &str,
    id: Option<&str>,
    request: Option<(&Snapshot, Action<'_>)>,
) -> Result<Snapshot> {
    wizard::platform::gate()?;
    let h = WindowsManager {
        state: native::local()?.join("state-v3"),
        sid: native::sid()?,
    };
    path_check(&h.state.join("task.lock"))?;
    let lock = if request.is_some() {
        Some(Store::lock(&h.state).map_err(|_| busy())?)
    } else {
        None
    };
    if wizard::checked_task(&h.state, &h.sid)?.is_some() {
        return Err(busy());
    }
    let all = h.snapshot()?;
    validate_snapshot(&all)?;
    let i = select(&all, name, id).map_err(|_| CONFLICT)?;
    // A read of a stopped guest would start it, including a linked original disk.
    if i.version != 2 || i.kind == Kind::Linked && (!i.running || request.is_some()) {
        return Err(CONFLICT);
    }
    let ctx = Context {
        h: &h,
        instance: i,
        all: &all,
        scope: token(&h.sid, i),
        root: Guest {
            guid: &i.id,
            user: Some("root"),
        },
    };
    let before = ctx.snapshot()?;
    let Some((expected, action)) = request else {
        return Ok(before);
    };
    if expected.scope != before.scope
        || expected.users != before.users
        || expected.port != before.port
        || before.initialization_required
    {
        return Err(CONFLICT);
    }
    ctx.apply(lock.as_ref().ok_or(CONFLICT)?, &before, action)?;
    let after = ctx.snapshot()?;
    if let Action::Mirrors(uid, node, pnpm) = action {
        let desired = policy::Mirrors::new(node, pnpm).ok_or(INPUT)?;
        return after
            .users
            .iter()
            .any(|u| u.uid == uid && u.mirrors.as_ref() == Some(&desired))
            .then_some(after)
            .ok_or(CONFLICT);
    }
    // Keep verified UID/home identity even when key generation was disabled.
    let changed = match action {
        Action::Create { user, .. } => after.users.iter().find(|u| u.name == user),
        Action::Default(uid)
        | Action::Shell(uid, _)
        | Action::Password(uid, _)
        | Action::DisablePassword(uid) => after.users.iter().find(|u| u.uid == uid),
        _ => return Ok(after),
    }
    .ok_or(CONFLICT)?;
    credentials::remember(&ctx, changed)?;
    Ok(after)
}
