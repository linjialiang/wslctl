//! Recovery for exactly one saved, registered installation. Do not derive
//! authorization from a display name, paths typed by the user or a report.
use super::*;
use install::{account_probe, exists, probe};
const DIR: &str = "/var/lib/wslctl";
const OWNER: &str = "/var/lib/wslctl/base-user";
const ACCOUNT: &str = "/var/lib/wslctl/account";
const SOURCES: &str = "/etc/apt/sources.list.d/wslctl.sources";

fn changed() -> Failure {
    failure("state.changed")
}
pub(crate) fn pending_registered(dir: &Path, sid: &str, expected: Option<&str>) -> Result<Task> {
    path_check(&dir.join("pending.json"))?;
    let s = recovery::inspect(dir, sid, false)?;
    if expected.is_some_and(|e| s.token != e) {
        return Err(changed());
    }
    let t = match s.code {
        "state.version" => preview_import(dir, sid, &s.token, false)?,
        "state.pending" => s.task.ok_or_else(changed)?,
        _ => return Err(changed()),
    };
    valid(&Catalog::embedded().map_err(|_| STATE)?, &t.target)?;
    if !matches!(t.phase, Phase::Inspect | Phase::Verify)
        || t.registration.as_deref() != Some(identity(&t.target)?.as_str())
    {
        return Err(invalid());
    }
    if let Some(u) = &t.base_user {
        wslctl_engine::validate_user_syntax(u).map_err(|_| invalid())?;
    }
    manager::ensure_unclaimed(&t, dir)?;
    Ok(t)
}
fn read_pending(token: Option<&str>) -> Result<(File, Task)> {
    let d = native::local()?.join("state-v3");
    let lock = d.join("task.lock");
    path_check(&lock)?;
    let guard = Store::read_lock(&lock).map_err(storage)?;
    let task = pending_registered(&d, &native::sid()?, token)?;
    Ok((guard, task))
}
fn write_pending(token: &str) -> Result<(Store, Task)> {
    let d = native::local()?.join("state-v3");
    path_check(&d.join("task.lock"))?;
    let store = Store::lock(&d).map_err(storage)?;
    let t = pending_registered(&d, &native::sid()?, Some(token))?;
    if t.validate(&native::sid()?).is_err() || t.phase != Phase::Verify {
        return Err(changed());
    }
    install::verify(&t)?;
    crate::nat::require_running(t.registration.as_deref().ok_or_else(invalid)?)?;
    Ok((store, t))
}
pub fn registered_progress(token: &str) -> Result<(Target, String)> {
    let (_guard, t) = read_pending(Some(token))?;
    Ok((t.target, t.registration.ok_or_else(invalid)?))
}
pub fn abandon_for_removal(token: &str, id: &str) -> Result<()> {
    crate::nat::require()?;
    if registered_progress(token)?.1 != id {
        return Err(changed());
    }
    // Quarantine reacquires the exclusive lock and checks the file fingerprint.
    reset_progress(token).map(drop)
}
pub fn confirm_release(token: &str) -> Result<()> {
    crate::nat::require()?;
    let (store, mut t) = write_pending(token)?;
    if t.release_confirmed || t.codename.as_deref() == Some("trixie") || t.base_user.is_none() {
        return Err(changed());
    }
    t.release_confirmed = true;
    store.save(&t).map_err(storage)
}
fn text(t: &Task, args: &[&str]) -> Result<String> {
    let out = probe(t, args)?;
    if out.code != 0 {
        return Err(account_probe());
    }
    Ok(out.text)
}
fn marker(t: &Task, path: &str) -> Result<Option<String>> {
    if !exists(t, path)? {
        return Ok(None);
    }
    if text(t, &["/usr/bin/stat", "-c", "%u:%f:%h", path])?.trim() != "0:81a4:1" {
        return Err(account_probe());
    }
    Ok(Some(text(t, &["/bin/cat", path])?))
}
#[derive(PartialEq, Eq)]
pub(super) enum Binding {
    Vacant,
    Reserved,
    Bound,
}
pub(super) fn check_markers(t: &Task) -> Result<Binding> {
    if !exists(t, DIR)? {
        return Ok(Binding::Vacant);
    }
    let mode = text(t, &["/usr/bin/stat", "-c", "%u:%f", DIR])?;
    if !matches!(mode.trim(), "0:41ed" | "0:41c0" | "0:41e8") {
        return Err(account_probe());
    }
    let owner = marker(t, OWNER)?;
    let binding = marker(t, ACCOUNT)?;
    if owner.is_none() && binding.is_none() {
        return Ok(Binding::Vacant);
    }
    let user = t.base_user.as_deref().ok_or_else(account_probe)?;
    if owner.as_deref() != Some(user) {
        return Err(account_probe());
    }
    let Some(binding) = binding else {
        return Ok(Binding::Reserved);
    };
    let uid = text(t, &["/usr/bin/id", "-u", user])?
        .trim()
        .parse::<u32>()
        .map_err(|_| account_probe())?;
    let group = text(t, &["/usr/bin/id", "-gn", user])?;
    let home = text(
        t,
        &["/usr/bin/stat", "-c", "%u:%f", &format!("/home/{user}")],
    )?;
    if !(1000..65534).contains(&uid)
        || binding != format!("{user}:{uid}")
        || group.trim() != user
        || !home.trim().starts_with(&format!("{uid}:4"))
    {
        return Err(account_probe());
    }
    Ok(Binding::Bound)
}
fn collision(t: &Task, binding: &Binding) -> Result<Option<Failure>> {
    if *binding == Binding::Bound || !t.allowed_changes().1 {
        return Ok(None);
    }
    match install::check_vacant(t, t.base_user.as_deref().ok_or_else(changed)?) {
        Err(e)
            if matches!(
                e.reason,
                "account.taken"
                    | "account.group"
                    | "account.home"
                    | "account.reserved"
                    | "account.uid"
            ) =>
        {
            Ok(Some(e))
        }
        Err(e) => Err(e),
        Ok(()) => Ok(None),
    }
}
fn move_marker(t: &Task, from: &str, to: &str) -> Result<()> {
    if exists(t, to)? || marker(t, from)?.as_ref() != t.base_user.as_ref() {
        return Err(changed());
    }
    text(t, &["/usr/bin/mv", "-T", "--no-clobber", "--", from, to])?;
    if exists(t, from)? || marker(t, to)?.as_ref() != t.base_user.as_ref() {
        return Err(changed());
    }
    Ok(())
}
pub(super) fn resolve_locked(store: &Store, t: &Task, user: Option<&str>) -> Result<()> {
    crate::nat::require_running(t.registration.as_deref().ok_or_else(invalid)?)?;
    let binding = check_markers(t)?;
    if collision(t, &binding)?.is_none() {
        return Err(changed());
    }
    let next = if let Some(new) = user {
        install::check_vacant(t, new)?;
        t.revised(None, Some(new)).map_err(storage)?
    } else {
        t.distribution_only().map_err(storage)?
    };
    manager::ensure_unclaimed(t, &native::local()?.join("state-v3"))?;
    if store.pending(&native::sid()?).map_err(storage)?.as_ref() != Some(t)
        || Some(identity(&t.target)?) != t.registration
        || binding != check_markers(t)?
    {
        return Err(changed());
    }
    let archived = format!("{OWNER}.reserved-{}", t.started_ns());
    if binding == Binding::Reserved {
        move_marker(t, OWNER, &archived)?;
    }
    let result = if user.is_some() {
        store.save(&next)
    } else {
        store.complete(&next)
    };
    if let Err(e) = result {
        if binding == Binding::Reserved {
            move_marker(t, &archived, OWNER)?;
        }
        return Err(storage(e));
    }
    Ok(())
}
pub fn resolve_account(token: &str, user: Option<&str>) -> Result<()> {
    crate::nat::require()?;
    let (store, t) = write_pending(token)?;
    resolve_locked(&store, &t, user)
}

fn repair_error() -> Failure {
    error(
        "guest",
        "base.apt.repair",
        "未通过修复条件检查、模拟执行或修复后复检。请保留进度，重新检查包管理状态。",
    )
}
fn apt_base(tool: &'static str, managed: bool) -> Vec<&'static str> {
    let mut args = vec![
        "/usr/bin/env",
        "-i",
        "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
        "HOME=/root",
        "USER=root",
        "LC_ALL=C",
        "DEBIAN_FRONTEND=noninteractive",
        "UCF_FORCE_CONFFOLD=1",
        tool,
        "-o",
        "Dir::Cache::pkgcache=",
        "-o",
        "Dir::Cache::srcpkgcache=",
        "-o",
        "APT::Get::AllowUnauthenticated=false",
        "-o",
        "Acquire::AllowInsecureRepositories=false",
        "-o",
        "Acquire::AllowDowngradeToInsecureRepositories=false",
        "-o",
        "Acquire::https::Verify-Peer=true",
        "-o",
        "Acquire::https::Verify-Host=true",
        "-o",
        "Acquire::Check-Date=true",
        "-o",
        "Acquire::Check-Valid-Until=true",
        "-o",
        "Acquire::https::Timeout=30",
        "-o",
        "Acquire::http::Timeout=30",
    ];
    if managed {
        args.extend([
            "-o",
            "Dir::Etc::sourcelist=/etc/apt/sources.list.d/wslctl.sources",
            "-o",
            "Dir::Etc::sourceparts=-",
        ]);
    }
    args
}
fn apt_args(simulate: bool, fix: bool, managed: bool) -> Vec<&'static str> {
    let mut args = apt_base("/usr/bin/apt", managed);
    args.extend_from_slice(wslctl_protocol::APT_ARGS);
    if fix {
        args.extend([
            if simulate { "--simulate" } else { "-y" },
            "--no-remove",
            "--fix-broken",
            "install",
        ]);
    } else {
        args.extend_from_slice(wslctl_protocol::APT_CHECK);
    }
    args
}
fn managed_sources(t: &Task, code: &str) -> Result<&'static str> {
    if t.software.apt_source == AptSource::Keep {
        return Ok("existing");
    }
    if !exists(t, SOURCES)? {
        return Ok("missing");
    }
    let cat = Catalog::embedded().map_err(|_| STATE)?;
    let matches = marker(t, SOURCES)?.is_some_and(|text| {
        wslctl_protocol::matches_apt_sources(
            &text,
            t.software.apt_source,
            code,
            &cat.base.items[0].components,
        )
    });
    Ok(if matches { "matched" } else { "different" })
}
fn repair_args(kind: &str, simulate: bool) -> Result<Vec<&'static str>> {
    match kind {
        "dpkg" => {
            let mut args = vec![
                "/usr/bin/env",
                "-i",
                "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
                "HOME=/root",
                "USER=root",
                "LC_ALL=C",
                "DEBIAN_FRONTEND=noninteractive",
                "UCF_FORCE_CONFFOLD=1",
                "/usr/bin/dpkg",
                "--force-confold",
            ];
            if simulate {
                args.push("--no-act");
            }
            args.extend(["--configure", "--pending"]);
            Ok(args)
        }
        "dependencies" => Ok(apt_args(simulate, true, true)),
        _ => Err(repair_error()),
    }
}
fn package_status(t: &Task) -> Result<(Option<crate::health::Packages>, i32, bool)> {
    let states = probe(
        t,
        &[
            "/usr/bin/env",
            "LC_ALL=C",
            "/usr/bin/dpkg-query",
            "-W",
            r"-f=${Package}\t${db:Status-Status}\t${Version}\n",
        ],
    )?;
    let packages = crate::health::Packages::parse(states.code, &states.text, &states.diagnostic);
    let audit = probe(t, &["/usr/bin/env", "LC_ALL=C", "/usr/bin/dpkg", "--audit"])?;
    let clean =
        audit.code == 0 && audit.text.trim().is_empty() && audit.diagnostic.trim().is_empty();
    Ok((packages, audit.code, clean))
}
pub(crate) fn check_resume(t: &Task) -> Result<()> {
    progress::send(Event::Stage("检查目标实例包管理器"));
    let (packages, audit_exit, clean) = package_status(t)?;
    crate::health::resume(packages.as_ref(), audit_exit, clean)
}

struct Inspection {
    report: Value,
    repair: Option<&'static str>,
    ca_pending: bool,
}
pub(super) fn health(t: &Task) -> Result<Value> {
    Ok(inspect_health(t, None)?.report)
}
fn inspect_health(t: &Task, repair_result: Option<(i32, bool)>) -> Result<Inspection> {
    use crate::health;
    crate::diagnostics::apt_source(t.software.apt_source);
    let info = install::verify(t)?;
    progress::send(Event::Stage("检查目标实例包管理器"));
    let binding = check_markers(t)?;
    let conflict = collision(t, &binding)?;
    let uid_free = if binding == Binding::Bound {
        false
    } else {
        match install::check_uid(t) {
            Ok(()) => true,
            Err(e) if e.reason == "account.uid" => false,
            Err(e) => return Err(e),
        }
    };
    let locks = probe(
        t,
        &["/usr/bin/lslocks", "-rn", "-o", "PATH", "--notruncate"],
    )?;
    let locked =
        (locks.code == 0 && locks.text.len() < 1024 * 1024 && locks.diagnostic.trim().is_empty())
            .then(|| health::busy(&locks.text));
    let free = |mode: &str| -> Result<Option<u64>> {
        let out = probe(t, &["/usr/bin/df", mode, "/"])?;
        Ok((out.code == 0).then(|| health::free(&out.text)).flatten())
    };
    let kib = free("-Pk")?;
    let inodes = free("-Pi")?;
    let bytes = native::free(&t.target.location[..3])?;
    let (packages, audit_exit, clean) = package_status(t)?;
    let sources = managed_sources(t, &info.codename)?;
    let managed = t.software.apt_source != AptSource::Keep;
    let ca_package_state = packages.as_ref().map(|p| p.ca);
    let ca_installed = ca_package_state == Some(health::PackageState::Installed);
    let ca_installed_version = packages.as_ref().and_then(|p| p.installed_version.clone());
    let mut query = apt_base("/usr/bin/apt-cache", managed);
    query.extend(["policy", "ca-certificates"]);
    let ca_candidate_version = probe(t, &query)
        .ok()
        .filter(|out| out.code == 0)
        .and_then(|out| health::ca_candidate(&out.text));
    let ca_bundle_present = probe(
        t,
        &[
            "/usr/bin/stat",
            "-c",
            "%u:%f:%s",
            "/etc/ssl/certs/ca-certificates.crt",
        ],
    )
    .ok()
    .map(|out| out.code == 0 && health::bundle_present(&out.text));
    let check = probe(t, &apt_args(true, false, managed))?;
    let confirmed = info.codename == "trixie" || t.release_confirmed || t.base_user.is_none();
    let account_ok = matches!(
        t.guest_step,
        None | Some(wslctl_storage::GuestStep::Prepare)
    ) || binding == Binding::Bound;
    let candidate = if confirmed
        && account_ok
        && locked == Some(false)
        && bytes > 0
        && kib.is_some_and(|v| v > 0)
        && inodes.is_some_and(|v| v > 0)
        && audit_exit == 0
    {
        packages
            .as_ref()
            .and_then(|p| p.repair(clean, check.code, &check.diagnostic))
            .filter(|kind| *kind == "dpkg" || sources == "matched")
    } else {
        None
    };
    let mut simulation_exit = None;
    let mut repair = None;
    if let Some(kind) = candidate {
        let out = probe(t, &repair_args(kind, true)?)?;
        simulation_exit = Some(out.code);
        if out.code == 0 && (kind == "dpkg" || health::safe_plan(&out.text)) {
            repair = Some(kind);
        }
    }
    let stats = health::Health {
        locked,
        audit_clean: clean,
        audit_exit,
        check_exit: check.code,
        ca_installed,
        ca_package_state,
        ca_installed_version,
        ca_candidate_version,
        ca_bundle_present,
        repair_exit: repair_result.map(|(code, _)| code),
        recheck_passed: repair_result.map(|(_, require_ca)| {
            health::rechecked(
                packages.as_ref(),
                clean,
                check.code,
                require_ca,
                ca_bundle_present,
            )
        }),
        source_matches: managed.then_some(sources == "matched"),
        free_kib: kib,
        free_inodes: inodes,
        host_free_bytes: bytes,
        account_bound: binding == Binding::Bound,
        account_conflict: conflict.is_some(),
        simulation_exit,
    };
    let mut report = json!(stats);
    crate::diagnostics::guest_health(stats);
    report["versionId"] = json!(info.version_id);
    report["codename"] = json!(info.codename);
    report["releaseConfirmed"] = json!(confirmed);
    report["conflict"] = json!(conflict.map(|e| e.reason));
    report["canRename"] = json!(uid_free && conflict.is_some());
    report["sources"] = json!(sources);
    report["aptSource"] = json!(t.software.apt_source);
    report["repair"] = json!(repair);
    report["canWrite"] = json!(t.phase == Phase::Verify && t.validate(&native::sid()?).is_ok());
    Ok(Inspection {
        report,
        repair,
        ca_pending: ca_package_state.is_some_and(health::PackageState::pending),
    })
}
pub fn inspect_guest(token: Option<&str>, name: &str) -> Result<Value> {
    crate::nat::require()?;
    crate::diagnostics::trace(
        "inspect-guest",
        || {
            let (_guard, t) = read_pending(token)?;
            if name != t.target.distro {
                return Err(invalid());
            }
            crate::diagnostics::bind_task(t.started_ns());
            health(&t)
        },
        crate::diagnostics::outcome,
    )
}
pub fn repair_guest(token: &str, kind: &str) -> Result<Value> {
    crate::nat::require()?;
    crate::diagnostics::trace(
        "repair-guest",
        || {
            let (_guard, t) = write_pending(token)?;
            crate::diagnostics::bind_task(t.started_ns());
            let before = inspect_health(&t, None)?;
            if before.repair != Some(kind) {
                return Err(repair_error());
            }
            progress::send(Event::Stage("修复目标实例包管理器"));
            let mut write = repair_args(kind, false)?;
            let flags;
            if kind == "dependencies" {
                let keys = install::probe(
                    &t,
                    &[
                        "/usr/bin/env",
                        "-i",
                        "PATH=/usr/bin:/bin",
                        "/usr/bin/apt-config",
                        "dump",
                        "--format",
                        "%f%n",
                    ],
                )?;
                if keys.code != 0 || !wslctl_protocol::apt_routes_supported(&keys.text) {
                    return Err(repair_error());
                }
                let route = crate::preferences::guest_endpoint(
                    t.registration.as_deref().ok_or_else(repair_error)?,
                )?;
                flags = wslctl_protocol::apt_proxy_args(route.as_deref());
                write.extend(flags.iter().map(String::as_str));
            }
            let code = install::probe_timeout(&t, &write, 0)?.code;
            // Even on a failed repair retain both native exit and fresh health.
            crate::diagnostics::repair_exit(code);
            let report = inspect_health(&t, Some((code, before.ca_pending)))?.report;
            if code != 0 || report["recheckPassed"] != true {
                return Err(repair_error());
            }
            Ok(report)
        },
        crate::diagnostics::outcome,
    )
}
