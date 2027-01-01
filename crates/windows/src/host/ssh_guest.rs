//! WSL-native account and SSH operations. Both helper and request travel over
//! private stdin pipes. Never put a secret on an argument list.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;
use wslctl_protocol::ssh;

fn unavailable() -> Failure {
    error(
        "ssh",
        "ssh.guest",
        "无法在指定实例内运行检查。请核对实例、基础命令及目录访问权限，稍后重新配置。",
    )
}
fn blocked() -> Failure {
    error(
        "ssh",
        "ssh.conflict",
        "请核对主目录、.ssh 权限及已有公钥限制。未放宽权限或替换已有授权。",
    )
}
fn incomplete() -> Failure {
    error(
        "ssh",
        "ssh.authorize",
        "未能确认公钥写入或临时文件清理结果。请重新检查账号，复用已保存的本机密钥补配授权。",
    )
}

pub(super) struct Guest<'a> {
    pub(super) guid: &'a str,
    pub(super) user: Option<&'a str>,
}

impl Guest<'_> {
    fn args<'a>(&'a self, cmd: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec!["--distribution-id", self.guid];
        if let Some(user) = self.user {
            args.extend(["--user", user]);
        }
        args.extend([
            "--cd",
            "/",
            "--exec",
            "/usr/bin/env",
            "-i",
            "LC_ALL=C",
            "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
        ]);
        args.extend(cmd);
        args
    }
    pub(super) fn run(&self, cmd: &[&str]) -> Result<Output> {
        if !debian::registration_id(self.guid) {
            return Err(unavailable());
        }
        run("wsl.exe", &self.args(cmd), 20).map_err(|_| unavailable())
    }
    pub(super) fn read(&self, cmd: &[&str]) -> Result<String> {
        let out = self.run(cmd)?;
        if out.code != 0 {
            return Err(unavailable());
        }
        Ok(out.text)
    }
    fn stat(&self, path: &str) -> Result<Option<Stat>> {
        let out = self.run(&["stat", "-c", "%f:%u:%h:%s:%d:%i", path])?;
        if out.code == 1 && out.diagnostic.contains("No such file or directory") {
            return Ok(None);
        }
        if out.code != 0 {
            return Err(blocked());
        }
        Stat::parse(&out.text).map(Some).ok_or_else(blocked)
    }
    fn directory(&self, path: &str, uid: u32, private: bool) -> Result<bool> {
        let Some(s) = self.stat(path)? else {
            return Ok(false);
        };
        let allowed = if private {
            s.mode & 0o7777 == 0o700
        } else {
            s.mode & 0o022 == 0
        };
        if s.uid != uid || s.mode & 0o170000 != 0o040000 || !allowed {
            return Err(blocked());
        }
        Ok(true)
    }
    fn preflight(&self, home: &str, uid: u32) -> Result<Option<(String, Stat)>> {
        for (end, _) in home.match_indices('/') {
            // Keep Unix path separators even on Windows. Check ancestors first.
            let path = if end == 0 { "/" } else { &home[..end] };
            if !self.directory(path, 0, false)? {
                return Err(blocked());
            }
        }
        if !self.directory(home, uid, false)? {
            return Err(blocked());
        }
        if !self.directory(&format!("{home}/.ssh"), uid, true)? {
            return Ok(None);
        }
        let file = format!("{home}/.ssh/authorized_keys");
        let Some(s) = self.stat(&file)? else {
            return Ok(None);
        };
        if !s.private_file(uid, 0o600) || s.size > ssh::MAX_AUTHORIZED as u64 {
            return Err(blocked());
        }
        Ok(Some((file, s)))
    }

    pub(super) fn check(&self, home: &str, uid: u32, public: &str) -> Result<bool> {
        let Some((file, s)) = self.preflight(home, uid)? else {
            return Ok(false);
        };
        let data = self.read(&["cat", &file])?;
        if self.stat(&file)?.as_ref() != Some(&s) {
            return Err(blocked());
        }
        ssh::authorized(data.as_bytes(), public).ok_or_else(blocked)
    }

    // Binary transfer must not acquire the JSON protocol's trailing newline.
    // Keep the write off the watchdog thread in case WSL stops reading stdin.
    fn transfer(&self, path: &str) -> Result<()> {
        let mut child = Command::new(native::system()?.join("wsl.exe"))
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args(self.args(&["dd", &format!("of={path}"), "conv=excl", "bs=65536"]))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| unavailable())?;
        let mut input = child.stdin.take().ok_or_else(incomplete)?;
        let writer = thread::spawn(move || input.write_all(guest::ELF));
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() && writer.is_finished() {
                        break;
                    }
                    if !status.success() {
                        return Err(incomplete());
                    }
                }
                Ok(None) => (),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(incomplete());
                }
            }
            if start.elapsed() >= Duration::from_secs(45) || native::stopped() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(incomplete());
            }
            thread::sleep(Duration::from_millis(50));
        }
        writer
            .join()
            .map_err(|_| incomplete())?
            .map_err(|_| incomplete())
    }

    // Cleanup must still run if cancellation was requested during upload.
    // Never recurse. The only arguments are our generated directory and helper.
    fn cleanup(&self, command: &str, path: &str) -> Result<()> {
        let mut child = Command::new(native::system()?.join("wsl.exe"))
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args(self.args(&[command, path]))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| incomplete())?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(incomplete())
                    };
                }
                Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                    thread::sleep(Duration::from_millis(50))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(incomplete());
                }
            }
        }
    }
    pub(super) fn invoke(
        &self,
        uid: u32,
        req: &impl serde::Serialize,
        action: &str,
        success: &str,
    ) -> Result<()> {
        if !debian::registration_id(self.guid) {
            return Err(invalid());
        }
        guest::available()?;
        let dir = self.read(&["mktemp", "-d", "/tmp/.wslctl-ssh.XXXXXXXXXXXX"])?;
        let dir = dir.trim_end();
        if !valid_temp(dir) {
            return Err(incomplete());
        }
        if !matches!(self.directory(dir, uid, true), Ok(true)) {
            self.cleanup("rmdir", dir)?;
            return Err(blocked());
        }
        let path = format!("{dir}/authorize");
        let result = (|| {
            self.transfer(&path)?;
            let s = self.stat(&path)?.ok_or_else(incomplete)?;
            if s.uid != uid
                || s.links != 1
                || s.mode & 0o170000 != 0o100000
                || s.size != guest::ELF.len() as u64
            {
                return Err(incomplete());
            }
            self.read(&["chmod", "700", &path])?;
            let digest = format!("{:x}", Sha256::digest(guest::ELF));
            if self
                .read(&["sha256sum", &path])?
                .split_ascii_whitespace()
                .next()
                != Some(digest.as_str())
                || self
                    .stat(&path)?
                    .is_none_or(|m| !m.private_file(uid, 0o700) || (m.dev, m.ino) != (s.dev, s.ino))
            {
                return Err(incomplete());
            }
            let request =
                zeroize::Zeroizing::new(serde_json::to_vec(req).map_err(|_| incomplete())?);
            let manage = action == wslctl_protocol::accounts::MANAGE && uid == 0;
            let out = run_with_progress(
                "wsl.exe",
                &self.args(&[&path, action]),
                if action == wslctl_protocol::accounts::MANAGE {
                    600
                } else {
                    30
                },
                &request,
                manage,
            )?;
            if manage
                && out.code == 1
                && let Ok(r) = serde_json::from_str::<wslctl_protocol::AptResult>(out.text.trim())
                && r.valid()
                && r.frontend == wslctl_protocol::AptFrontend::AptGet
                && matches!(
                    r.operation,
                    wslctl_protocol::AptOperation::Install | wslctl_protocol::AptOperation::Update
                )
            {
                let message = match r.failed_package.as_deref() {
                    Some("openssh-server") => "openssh-server 安装失败，SSH 配置未完成。",
                    Some("iproute2") => "iproute2 安装失败，SSH 配置未完成。",
                    None => {
                        "SSH 软件包安装失败，具体失败包未确认。请检查 APT 软件源和包管理器状态。"
                    }
                    _ => return Err(incomplete()),
                };
                progress::send(Event::AptFailure(r));
                return Err(error("accounts", "accounts.ssh-apt", message));
            }
            if out.code != 0 || out.text.trim() != success {
                return Err(incomplete());
            }
            Ok(())
        })();
        let _ = self.cleanup("unlink", &path);
        self.cleanup("rmdir", dir)?;
        result
    }
}

#[derive(PartialEq, Eq)]
struct Stat {
    mode: u32,
    uid: u32,
    links: u64,
    size: u64,
    dev: u64,
    ino: u64,
}
impl Stat {
    fn parse(raw: &str) -> Option<Self> {
        let mut row = raw.trim().split(':');
        let stat = Self {
            mode: u32::from_str_radix(row.next()?, 16).ok()?,
            uid: row.next()?.parse().ok()?,
            links: row.next()?.parse().ok()?,
            size: row.next()?.parse().ok()?,
            dev: row.next()?.parse().ok()?,
            ino: row.next()?.parse().ok()?,
        };
        row.next().is_none().then_some(stat)
    }
    fn private_file(&self, uid: u32, mode: u32) -> bool {
        self.uid == uid && self.mode == 0o100000 | mode && self.links == 1
    }
}

fn valid_temp(dir: &str) -> bool {
    dir.strip_prefix("/tmp/.wslctl-ssh.")
        .is_some_and(|s| s.len() == 12 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
}

pub(super) fn listening(guid: &str) -> Option<u16> {
    wizard::platform::gate().ok()?;
    let text = Guest {
        guid,
        user: Some("root"),
    }
    .read(&["ss", "-Hlntp"])
    .ok()?;
    unique_port(&text)
}

fn unique_port(text: &str) -> Option<u16> {
    let mut found = None;
    for line in text.lines() {
        let mut iter = line.split_ascii_whitespace();
        if iter.next() != Some("LISTEN") || !line.contains("(\"sshd\",pid=") {
            continue;
        }
        let (addr, port) = iter.nth(2)?.rsplit_once(':')?;
        if !matches!(addr, "0.0.0.0" | "127.0.0.1" | "*" | "[::]" | "[::1]") {
            continue;
        }
        let port = port.parse::<u16>().ok()?;
        if port == 0 || found.is_some_and(|old| old != port) {
            return None;
        }
        found = Some(port);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_unique_visible_sshd_port() {
        let row = "LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=123,fd=3))";
        assert_eq!(unique_port(row), Some(22));
        assert_eq!(
            unique_port(&format!("{row}\n{}", row.replace(":22", ":2200"))),
            None
        );
        assert_eq!(unique_port(&row.replace("sshd", "app")), None);
        assert_eq!(unique_port("LISTEN 0 128 0.0.0.0:22 0.0.0.0:*"), None);
    }
    #[test]
    fn temp_path_and_file_type_are_strict() {
        assert!(valid_temp("/tmp/.wslctl-ssh.abcd012345AB"));
        assert!(!valid_temp("/tmp/.wslctl-ssh.abcd/12345AB"));
        assert!(
            Stat::parse("8180:1000:1:56:1:2")
                .unwrap()
                .private_file(1000, 0o600)
        );
        assert!(
            !Stat::parse("a180:1000:1:56:1:2")
                .unwrap()
                .private_file(1000, 0o600)
        );
    }
}
