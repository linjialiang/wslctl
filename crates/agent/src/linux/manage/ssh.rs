//! Prepare OpenSSH only for an explicitly selected instance.
use super::*;
const FILE: &str = "/etc/ssh/sshd_config.d/00-wslctl.conf";

fn fragment(port: u16) -> String {
    format!(
        "# Managed by wslctl\nPort {port}\nPubkeyAuthentication yes\nPermitRootLogin prohibit-password\n"
    )
}
fn install(proxy: Option<&str>) -> Result<()> {
    if Path::new("/usr/sbin/sshd").is_file() && Path::new("/usr/bin/ss").is_file() {
        return Ok(());
    }
    require(proxy.is_none_or(wslctl_engine::valid_proxy))?;
    // Honor the selected transport for both the index and package downloads.
    if Path::new("/usr/bin/apt-get").is_file() {
        for job in [
            &["update"][..],
            &[
                "--no-remove",
                "-y",
                "--no-install-recommends",
                "install",
                "openssh-server",
                "iproute2",
            ],
        ] {
            crate::linux::apt::check_routes()?;
            let mut cmd = command("root", &["apt-get"]);
            cmd.args(wslctl_protocol::APT_ARGS)
                .args(wslctl_protocol::apt_proxy_args(proxy).map_err(io::Error::other)?);
            require(cmd.args(job).stdout(Stdio::null()).status()?.success())?;
        }
        return Ok(());
    }
    if Path::new("/usr/bin/dnf").is_file() {
        return apply(&[
            "dnf",
            "-y",
            &format!("--setopt=proxy={}", proxy.unwrap_or("")),
            &format!("--setopt=*.proxy={}", proxy.unwrap_or("")),
            "install",
            "openssh-server",
            "iproute",
        ]);
    }
    Err(io::ErrorKind::Unsupported.into())
}

fn active(unit: &str) -> bool {
    apply(&["systemctl", "is-active", "--quiet", unit]).is_ok()
}
fn restart(unit: &str, socket: bool) -> Result<()> {
    apply(&["sshd", "-t"])?;
    apply(&["systemctl", "daemon-reload"])?;
    if socket {
        apply(&["systemctl", "restart", "ssh.socket"])?;
    }
    apply(&["systemctl", "enable", unit])?;
    apply(&["systemctl", "restart", unit])?;
    require(active(unit))
}
fn valid(text: &str, port: u16) -> bool {
    let values = text
        .lines()
        .filter_map(|l| l.strip_prefix("port "))
        .collect::<Vec<_>>();
    values == [port.to_string()]
        && text.lines().any(|l| l == "pubkeyauthentication yes")
        && text.lines().any(|l| {
            matches!(
                l,
                "permitrootlogin prohibit-password" | "permitrootlogin without-password"
            )
        })
}
pub(super) fn configure(port: u16, proxy: Option<&str>) -> Result<()> {
    require(port != 0 && fs::read_to_string("/proc/1/comm")?.trim() == "systemd")?;
    install(proxy)?;
    secure_directory("/etc/ssh")?;
    secure_directory("/etc/ssh/sshd_config.d")?;
    let unit = if Path::new("/usr/lib/systemd/system/ssh.service").exists()
        || Path::new("/lib/systemd/system/ssh.service").exists()
    {
        "ssh.service"
    } else {
        "sshd.service"
    };
    let socket = active("ssh.socket");
    let old = read(FILE)?;
    if let Some(s) = &old {
        let old_port = s
            .lines()
            .find_map(|s| s.strip_prefix("Port "))
            .and_then(|v| v.parse().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        require(s == &fragment(old_port))?;
    }
    let new = fragment(port);
    apply(&["ssh-keygen", "-A"])?;
    apply(&["mkdir", "-p", "/run/sshd"])?;
    if old.as_ref() != Some(&new) {
        replace(FILE, old.as_deref(), &new)?;
    }
    let result = (|| {
        let settings = run(&[
            "sshd",
            "-T",
            "-C",
            "user=root,host=localhost,addr=127.0.0.1",
        ])?;
        require(valid(&settings, port))?;
        restart(unit, socket)?;
        require(run(&["ss", "-Hlntp", "sport", "=", &format!(":{port}")])?.contains("sshd"))
    })();
    if result.is_err() && old.as_ref() != Some(&new) && read(FILE)?.as_ref() == Some(&new) {
        if let Some(s) = old {
            replace(FILE, Some(&new), &s)?;
        } else {
            fs::remove_file(FILE)?;
        }
        let _ = restart(unit, socket);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn port_and_effective_root_policy_must_match() {
        let text = "port 22\npubkeyauthentication yes\npermitrootlogin without-password";
        assert!(valid(text, 22));
        assert!(!valid(text, 23));
        assert!(!valid(&text.replace("without-password", "yes"), 22));
        assert!(!valid(&format!("{text}\nport 24"), 22));
    }
}
