//! Resolve new service settings once, before saving or elevating a task.
//! Only the DPAPI ciphertext lives outside the guest. It is never part of a report.
use super::*;
use crate::initial_password::unavailable;
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::mpsc,
};
use wslctl_engine::Gitea;

pub(super) fn defaults(sw: &mut Software, previous: &Software) -> Result<()> {
    if sw.selection.has("git") && !previous.selection.has("git") {
        sw.git_credential_store.get_or_insert(true);
    }
    if sw.selection.has("docker")
        && !previous.selection.has("docker")
        && sw.sources.docker.is_none()
    {
        sw.sources.docker = Some(
            crate::preferences::load()?
                .sources
                .docker
                .unwrap_or_else(|| "official".into()),
        );
    }
    if sw.selection.has("gitea") {
        if let Some(old) = &previous.gitea {
            if sw.gitea.as_ref().is_some_and(|new| new != old) {
                return Err(failure("software.selection"));
            }
            sw.gitea = Some(old.clone());
        } else {
            sw.gitea.get_or_insert_with(Gitea::default);
        }
    }
    Ok(())
}

fn binding(task: &Task) -> Result<String> {
    let key = serde_json::to_vec(&(
        "wslctl-gitea",
        native::sid()?,
        task.registration.as_deref().ok_or(STATE)?,
        task.started_ns(),
        &task.target.distro,
        task.software.gitea.as_ref().ok_or(STATE)?,
    ))
    .map_err(|_| STATE)?;
    Ok(format!("{:x}", Sha256::digest(key)))
}

fn password(task: &Task, reveal: bool) -> Result<String> {
    let key = binding(task)?;
    let dir = native::local()?.join("state-v3");
    let path = dir.join(format!("gitea-{key}.dpapi"));
    path_check(&path)?;
    crate::initial_password::access(&path, &key, reveal, native::dpapi)
}

pub(super) fn prepare(task: &Task) -> Result<String> {
    password(task, false)
}

pub fn gitea_initial_password(distro: &str, registration: Option<&str>) -> Result<String> {
    crate::nat::require()?;
    let dir = native::local()?.join("state-v3");
    path_check(&dir.join("task.lock"))?;
    let _lock = Store::lock(&dir).map_err(storage)?;
    let (task, upgrade) = wizard::settings(distro)?;
    if upgrade.is_some()
        || !task.software.effective().has("gitea")
        || registration.is_some_and(|id| task.registration.as_deref() != Some(id))
    {
        return Err(unavailable());
    }
    manager::ensure_managed(&task)?;
    password(&task, true)
}

pub(super) fn report(mut info: Value, sw: &Software) -> Value {
    let installed = sw.effective();
    let config = sw.gitea.as_ref().filter(|_| installed.has("gitea"));
    info["gitCredentialStore"] = json!(
        sw.git_credential_store
            .filter(|_| installed.has("git") && !sw.pending)
    );
    info["dockerSource"] = json!(
        sw.sources
            .docker
            .as_ref()
            .filter(|_| installed.has("docker"))
    );
    info["gitea"] = json!(config);
    info["giteaUrl"] = json!(config.map(Gitea::url));
    info["giteaFingerprint"] = json!(sw.gitea_fingerprint);
    info["giteaReachable"] = json!(config.map(reachable));
    info
}

/// A bounded Windows-side TCP check. Isolation by NAT or firewall is reported
/// separately from the authenticated in-guest health check.
fn reachable(config: &Gitea) -> bool {
    let (send, recv) = mpsc::channel();
    let config = config.clone();
    thread::spawn(move || {
        let address = match config.lan_host.as_deref() {
            None => Ipv4Addr::LOCALHOST,
            Some(host) => {
                let Ok(mut addresses) = (host, config.web_port).to_socket_addrs() else {
                    return;
                };
                let Some(SocketAddr::V4(addr)) =
                    addresses.find(|a| matches!(a, SocketAddr::V4(v) if v.ip().is_private()))
                else {
                    return;
                };
                *addr.ip()
            }
        };
        if [config.web_port, config.ssh_port].into_iter().all(|port| {
            TcpStream::connect_timeout(&(address, port).into(), Duration::from_secs(2)).is_ok()
        }) {
            let _ = send.send(());
        }
    });
    recv.recv_timeout(Duration::from_secs(5)).is_ok()
}
