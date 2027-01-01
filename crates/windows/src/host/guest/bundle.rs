//! Send only the selected, missing software via dedicated, binary stdin.
//! The helper's JSON request and pause/switch channel remain separate.
use super::*;
use wslctl_protocol::bundle::FILES;

pub(super) fn unavailable() -> Failure {
    error(
        "guest",
        "base.bundle",
        "缺少所选内置资源。请使用 wslctl-offline.exe，或在开始新任务前选择在线来源。",
    )
}

fn transfer_error() -> Failure {
    error(
        "guest",
        "base.bundle-transfer",
        "内置软件传输失败。请检查实例状态和可用空间后重试。",
    )
}

impl Guest<'_> {
    fn should_stage(&self, id: &str, user: &str, req: &Request) -> Result<bool> {
        if !req.needs_bundle(id) {
            return Ok(false);
        }
        if req.update {
            return Ok(true);
        }
        let target = match id {
            "fnm" => "/usr/local/bin/fnm".into(),
            "ohmyzsh" => "/opt/wslctl-ohmyzsh".into(),
            "node" | "pnpm" => format!("/home/{user}/.fnm/aliases/default/bin/{id}"),
            _ => return Err(failure()),
        };
        self.identity()?;
        match run("wsl.exe", &self.args(&["/usr/bin/test", "-e", &target]), 15)?.code {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(transfer_error()),
        }
    }

    fn send_file(&self, path: &str, bytes: &'static [u8]) -> Result<()> {
        self.identity()?;
        native::checkpoint()?;
        let mut p = Command::new(native::system()?.join("wsl.exe"))
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args(self.args(&[
                "/usr/bin/dd",
                &format!("of={path}"),
                "bs=256K",
                "conv=excl",
                "status=none",
            ]))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| transfer_error())?;
        let mut input = p.stdin.take().ok_or_else(transfer_error)?;
        let send = thread::spawn(move || input.write_all(bytes));
        let start = Instant::now();
        loop {
            match p.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() || !send.join().is_ok_and(|r| r.is_ok()) {
                        return Err(transfer_error());
                    }
                    break;
                }
                Ok(None) if !native::stopped() && start.elapsed() < Duration::from_secs(120) => {
                    thread::sleep(Duration::from_millis(60));
                }
                _ => {
                    let _ = p.kill();
                    let _ = p.wait();
                    native::checkpoint()?;
                    return Err(transfer_error());
                }
            }
        }
        self.identity()?;
        self.cmd(&["/usr/bin/chmod", "600", path])?;
        if self.cmd(&["/usr/bin/stat", "-c", "%s", path])? != bytes.len().to_string() {
            return Err(transfer_error());
        }
        Ok(())
    }

    // Cancellation must still allow removal of our own temporary files.
    // No glob, recursion, user-provided command or path is accepted.
    fn cleanup(&self, dir: &str, names: &[&str]) -> Result<()> {
        let paths: Vec<_> = names.iter().map(|name| format!("{dir}/{name}")).collect();
        let mut args = vec!["/usr/bin/rm", "-f", "--"];
        args.extend(paths.iter().map(String::as_str));
        for cmd in [&args[..], &["/usr/bin/rmdir", "--", dir]] {
            self.identity()?;
            let mut child = Command::new(native::system()?.join("wsl.exe"))
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                .args(self.args(cmd))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| transfer_error())?;
            let start = Instant::now();
            loop {
                match child.try_wait() {
                    Ok(Some(s)) if s.success() => break,
                    Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(transfer_error());
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn with_payload<T>(
        &self,
        req: &mut Request,
        user: &str,
        invoke: impl FnOnce(&Request) -> Result<T>,
    ) -> Result<T> {
        let mut names = Vec::new();
        for id in ["fnm", "ohmyzsh", "node", "pnpm"] {
            if self.should_stage(id, user, req)? {
                names.extend(
                    FILES
                        .iter()
                        .filter(|(key, _)| *key == id)
                        .map(|(_, file)| *file),
                );
            }
        }
        if names.is_empty() {
            return invoke(req);
        }
        if !crate::offline::available() {
            return Err(unavailable());
        }
        self.identity()?;
        self.matches(AGENT)?;
        let dir = self.temporary()?;
        let token = dir.strip_prefix("/opt/.wslctl.").ok_or_else(failure)?;
        let result = (|| {
            for name in &names {
                let data = crate::offline::bytes(name).ok_or_else(unavailable)?;
                self.send_file(&format!("{dir}/{name}"), data)?;
            }
            req.bundle = Some(token.to_owned());
            invoke(req)
        })();
        req.bundle = None;
        let cleaned = self.cleanup(&dir, &names);
        result.and_then(|r| cleaned.map(|()| r))
    }
}
