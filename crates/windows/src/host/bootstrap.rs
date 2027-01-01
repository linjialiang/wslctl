//! Windows runtime installation. Only the confirmed install/resume path can
//! reach this code. Probes never call the inbox bootstrap stub.
use super::*;
use crate::runtime::{self as policy, Action, DIGEST, Outcome, Source, UNKNOWN, UpdateCommand};
use sha2::{Digest, Sha256};
use wslctl_storage::RuntimeUpdate;

pub(super) fn present() -> Result<bool> {
    match RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\WslService")
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => native::wsl_package(),
        Err(_) => Err(UNKNOWN),
    }
}

fn stage(label: &'static str) {
    progress::send(Event::Stage(label));
}

fn local_error(io: io::Error) -> Failure {
    download_err(
        "wslMsi",
        download::Transfer::local(download::Cause::TempRead, &io).into(),
    )
}

fn local_copy(path: &str) -> Result<tempfile::TempPath> {
    Source::parse(path)?;
    let path = Path::new(path);
    path_check(path)?;
    let mut source = File::options()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| {
            error(
                "runtime",
                "windows.msi-path",
                "无法读取指定的本地 MSI，请核对路径和权限。",
            )
        })?;
    let metadata = source.metadata().map_err(local_error)?;
    if !metadata.is_file() || !(1..=4u64 << 30).contains(&metadata.len()) {
        return Err(DIGEST);
    }
    // Never give msiexec the user's directory or companion files. Reopen the
    // private copy with write/delete sharing denied before hashing and trust checks.
    let mut out = tempfile::Builder::new()
        .suffix(".msi")
        .tempfile()
        .map_err(local_error)?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("msixbundle"))
    {
        if metadata.len() != download::runtime_pins().assets[2].size {
            return Err(DIGEST);
        }
        crate::msix::extract(source, &mut out, native::checkpoint)?;
        return Ok(out.into_temp_path());
    }
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        native::checkpoint()?;
        let n = source.read(&mut buf).map_err(local_error)?;
        if n == 0 {
            break;
        }
        io::Write::write_all(&mut out, &buf[..n]).map_err(|e| {
            download_err(
                "wslMsi",
                download::Transfer::local(download::Cause::TempWrite, &e).into(),
            )
        })?;
    }
    Ok(out.into_temp_path())
}

impl Windows<'_> {
    /// This path is deliberately separate from compatible-runtime reuse.
    /// A repair MSI never substitutes for a successful mandatory update.
    pub(super) fn required_update(&self, update: RuntimeUpdate) -> Result<Outcome> {
        mark("update.required", None);
        self.update_from(update, policy::selected())
    }
    fn update_from(&self, mut step: RuntimeUpdate, mut source: Source) -> Result<Outcome> {
        loop {
            native::checkpoint()?;
            let result = match step {
                _ if step != RuntimeUpdate::Verify
                    && crate::offline::available()
                    && matches!(source, Source::Local(_)) =>
                {
                    let Source::Local(ref path) = source else {
                        unreachable!()
                    };
                    return self.offline_runtime(path);
                }
                RuntimeUpdate::Verify => policy::update_result(0, verify_updated),
                _ if crate::preferences::load()?.controlled()? => {
                    let local = if let Source::Local(path) = &source {
                        Some(path.as_str())
                    } else {
                        None
                    };
                    self.install_msi(local, true).and_then(|out| match out {
                        Outcome::Ready(_) => policy::update_result(0, verify_updated),
                        _ => Ok(Outcome::UpdateRestart),
                    })
                }
                RuntimeUpdate::Required | RuntimeUpdate::Retry => match &source {
                    Source::Native => run_update(UpdateCommand::Native),
                    Source::Web => run_update(UpdateCommand::Web),
                    Source::Github | Source::Local(_) => {
                        let path = if let Source::Local(path) = &source {
                            Some(path.as_str())
                        } else {
                            None
                        };
                        self.install_msi(path, true).and_then(|v| match v {
                            Outcome::Restart(_) | Outcome::UpdateRestart => Ok(v),
                            Outcome::Ready(_) => run_update(UpdateCommand::Native),
                        })
                    }
                },
            };
            match result {
                Ok(Outcome::Ready(v)) => {
                    crate::diagnostics::runtime_version(v);
                    mark("update.verified", None);
                    return Ok(Outcome::Ready(v));
                }
                Err(e)
                    if matches!(
                        e.reason,
                        "windows.wsl-update"
                            | "windows.transfer"
                            | "windows.metadata"
                            | "windows.msi-path"
                            | "windows.wsl-version"
                    ) =>
                {
                    crate::diagnostics::runtime_failure(e.reason);
                    if !self.wizard {
                        return Err(e);
                    }
                    native::checkpoint()?;
                    stage("等待选择 WSL 安装方式");
                    source = policy::recover(e)?;
                    step = RuntimeUpdate::Retry;
                    crate::network::reset_failure();
                }
                other => return other,
            }
        }
    }
    fn offline_runtime(&self, path: &str) -> Result<Outcome> {
        if let Action::Reuse(v) = policy::plan(installed_runtime()?)?
            && v >= download::bundled_msi().version
        {
            return Ok(Outcome::Ready(v));
        }
        self.install_msi(Some(path), true).map(|out| match out {
            Outcome::Restart(_) => Outcome::UpdateRestart,
            other => other,
        })
    }
    pub(super) fn prepare_runtime(&self) -> Result<Outcome> {
        let mut source = policy::selected();
        loop {
            native::checkpoint()?;
            stage("查询本机 WSL 版本");
            if let Source::Local(ref path) = source
                && crate::offline::available()
            {
                return self.offline_runtime(path);
            }
            let action = policy::plan(runtime()?)?;
            if let Action::Reuse(v) = action {
                stage("复用本机 WSL 运行时");
                return Ok(Outcome::Ready(v));
            }
            let result = match source {
                Source::Native
                    if action == Action::Install && crate::preferences::load()?.controlled()? =>
                {
                    self.install_msi(None, false)
                }
                Source::Native if action == Action::Install => install_native(),
                // Once an update is needed, retries must not skip it by
                // falling back through the compatible-version reuse check.
                Source::Native | Source::Web => {
                    return self.update_from(RuntimeUpdate::Retry, source);
                }
                Source::Github => self.install_msi(None, false),
                Source::Local(ref path) => self.install_msi(Some(path), false),
            };
            match result {
                Ok(outcome) => return Ok(outcome),
                Err(e)
                    if self.wizard
                        && matches!(
                            e.reason,
                            "windows.wsl-native"
                                | "windows.transfer"
                                | "windows.metadata"
                                | "windows.msi-path"
                        ) =>
                {
                    native::checkpoint()?;
                    crate::diagnostics::runtime_failure(e.reason);
                    stage("等待选择 WSL 安装方式");
                    source = policy::recover(e)?;
                    crate::network::reset_failure();
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn latest_msi(&self) -> Result<download::Msi> {
        stage("从 GitHub 查询 WSL 稳定版本");
        let asset = download::msi_release(&self.source("wslRelease")?)
            .map_err(|e| download_err("wslRelease", e))?;
        if asset.version < policy::MINIMUM {
            return Err(DIGEST);
        }
        Ok(asset)
    }

    fn install_msi(&self, local: Option<&str>, repair: bool) -> Result<Outcome> {
        let (file, mut expected) = if let Some(path) = local {
            stage("读取本地 WSL x64 MSI");
            (local_copy(path)?, download::bundled_msi())
        } else {
            crate::diagnostics::mark("runtime.github", None);
            let asset = self.latest_msi()?;
            stage("从 GitHub 下载 Microsoft WSL x64 MSI");
            let file = https::msi(
                &crate::preferences::load()?,
                &asset.url,
                downloaded,
                attempt,
                native::stopped,
            )
            .map_err(|e| download_err("wslMsi", e))?
            .into_temp_path();
            (file, asset)
        };
        path_check(&file)?;
        let mut guard = File::options()
            .read(true)
            .share_mode(1)
            .open(&file)
            .map_err(local_error)?;
        stage("核对 WSL x64 MSI 大小与 SHA-256");
        let size = guard.metadata().map_err(local_error)?.len();
        let mut hash = Sha256::new();
        let mut buf = vec![0; 256 * 1024];
        loop {
            native::checkpoint()?;
            let n = guard.read(&mut buf).map_err(local_error)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let digest = format!("{:x}", hash.finalize());
        if local.is_some() && (size != expected.size || digest != expected.sha256) {
            if crate::offline::available() {
                return Err(DIGEST);
            }
            expected = self.latest_msi()?;
            stage("核对 WSL x64 MSI 大小与 SHA-256");
        }
        if size != expected.size || digest != expected.sha256 {
            return Err(DIGEST);
        }
        stage("验证 Microsoft 安装包签名");
        native::checkpoint()?;
        if !native::microsoft(&file, local.is_some() && crate::offline::available()) {
            return Err(error(
                "runtime",
                "windows.signature",
                "WSL MSI 未通过 Microsoft 发布者签名校验",
            ));
        }
        // Version may have changed during the download. Never downgrade.
        if let Action::Reuse(v) = policy::plan(installed_runtime()?)?
            && (!repair
                || v > expected.version
                || (local.is_some() && crate::offline::available() && v == expected.version))
        {
            stage("复用本机 WSL 运行时");
            return Ok(Outcome::Ready(v));
        }
        stage("等待 Windows Installer 安装 WSL");
        let result = run(
            "msiexec.exe",
            &["/i", file.to_str().ok_or(STATE)?, "/qn", "/norestart"],
            0,
        )?;
        match result.code {
            3010 => Ok(Outcome::Restart(Some(expected.version))),
            1618 => Err(policy::BUSY),
            0 if installed_runtime()? == Runtime::Installed(expected.version) => {
                Ok(Outcome::Ready(expected.version))
            }
            _ => Err(error(
                "runtime",
                "windows.msi",
                "WSL MSI 安装或版本复核失败，请保留任务并查看报告。",
            )),
        }
    }
}

fn verify_updated() -> Result<Runtime> {
    stage("核对更新后的 WSL 版本");
    probe_version()
}

fn run_update(command: UpdateCommand) -> Result<Outcome> {
    stage(command.stage());
    let start = Instant::now();
    let result = native::update_console(command, || {
        progress::send(Event::Waiting {
            seconds: start.elapsed().as_secs(),
        })
    });
    mark("update.duration", Some(start.elapsed().as_millis() as u64));
    let code = result?;
    crate::diagnostics::command_exit("wsl.exe", code as i32);
    mark("update.exit", Some(code.into()));
    policy::update_result(code, verify_updated)
}

fn install_native() -> Result<Outcome> {
    stage("通过微软安装 WSL 运行时（不安装发行版）");
    // Wait for a mutating system command to finish before allowing recovery.
    let code = match run("wsl.exe", &["--install", "--no-distribution"], 0) {
        Ok(out) => out.code as u32,
        Err(e)
            if e.reason == "windows.command"
                && !native::system()?
                    .join("wsl.exe")
                    .try_exists()
                    .map_err(|_| UNKNOWN)? =>
        {
            return Err(policy::NATIVE_FAILED);
        }
        Err(e) => return Err(e),
    };
    crate::diagnostics::mark("wsl.runtime.exit", Some(code.into()));
    policy::native_result(code, || {
        native::checkpoint()?;
        runtime()
    })
}
