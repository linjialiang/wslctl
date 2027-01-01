//! New installations, re-registration of an existing WSL 2 disk and login policy.
use crate::{Failure, Result, validate_location};
use serde_json::Value;
use wslctl_storage::Target;

#[derive(Debug)]
pub enum Request {
    Online,
    Features {
        reopen: bool,
    },
    Prepare {
        /// None for CLI. Login continuation is only registered for the GUI.
        reopen: Option<bool>,
        update: bool,
        continuation: Option<String>,
    },
    Native {
        distribution: String,
        target: Target,
    },
    Scan {
        root: String,
    },
    Link {
        name: String,
        path: String,
        expected: Option<String>,
    },
    Startup {
        name: String,
        enabled: bool,
        expected: Option<String>,
    },
}

pub const DIRECTORY: Failure = Failure::new(
    "import",
    "library.directory",
    "请选择本机固定盘上的普通目录（如 D:\\WSL），不能使用驱动器根目录、链接、受保护目录或已注册实例的目录。",
);
pub fn target(root: &str, name: &str) -> Result<Target> {
    wslctl_engine::validate_new_instance(name)
        .map_err(|e| Failure::new("import", "library.name", e))?;
    let root = root.trim_end_matches('\\');
    let location = format!("{root}\\{name}");
    if !validate_location(root) || !safe_dir(&location) {
        return Err(DIRECTORY);
    }
    Ok(Target {
        distro: name.to_owned(),
        location,
    })
}
pub(crate) fn safe_dir(s: &str) -> bool {
    validate_location(s)
        && !s.split('\\').any(|part| {
            wslctl_engine::protected_instance(part)
                || matches!(
                    part.to_ascii_lowercase().as_str(),
                    "docker" | "dockerdesktop" | "podman"
                )
        })
}
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) fn official_name(name: &str) -> bool {
    name.len() <= 64
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !name.contains("..")
        && !wslctl_engine::protected_instance(name)
}
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn bundle_near_executable() -> Option<String> {
    if !crate::offline::available() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let pins = wslctl_download::runtime_pins();
    [2, 0].into_iter().find_map(|index| {
        let path = exe.with_file_name(&pins.assets[index].name);
        path.is_file().then_some(())?;
        Some(path.to_str()?.to_owned())
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn platform() -> Result<(bool, crate::runtime::Action)> {
    crate::host::manager::library::platform()
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn catalog(notify: impl FnOnce(crate::runtime::Action)) -> Result<Value> {
    crate::host::manager::library::catalog(notify)
}

pub fn execute(req: Request, dry: bool) -> Result<Value> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let op = match req {
            Request::Online | Request::Scan { .. } => "",
            Request::Features { .. } | Request::Prepare { .. } => "prepare-wsl",
            Request::Native { .. } => "install-native",
            Request::Link { .. } => "link",
            Request::Startup { .. } => "autostart",
        };
        crate::diagnostics::trace(
            if dry { "" } else { op },
            || crate::host::manager::library::execute(req, dry),
            crate::diagnostics::outcome,
        )
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (req, dry);
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "需要 Windows x64",
        ))
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn start(name: &str, id: &str) -> Result<()> {
    crate::host::manager::library::start(name, id)
}
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn login(token: &str) -> Result<()> {
    crate::host::manager::library::login(token)
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod policy {
    use super::*;
    use crate::management::Instance;
    use sha2::{Digest, Sha256};

    /// A change detector, not proof of a trusted Linux image. Filesystem
    /// validation remains with the system WSL importer.
    pub fn disk_stamp(
        magic: &[u8],
        id: (u32, u32, u32),
        bytes: u64,
        modified: u64,
    ) -> Option<String> {
        if bytes < 1024 * 1024 || magic != b"vhdxfile" {
            return None;
        }
        Some(format!(
            "{:x}",
            Sha256::digest(format!("{id:?}:{bytes}:{modified}"))
        ))
    }
    pub fn link_args<'a>(name: &'a str, path: &'a str) -> Result<[&'a str; 3]> {
        if wslctl_engine::validate_new_instance(name).is_err()
            || !safe_dir(path)
            || !path.rsplit_once('\\').is_some_and(|(root, file)| {
                safe_dir(root) && file.eq_ignore_ascii_case("ext4.vhdx")
            })
        {
            return Err(DIRECTORY);
        }
        Ok(["--import-in-place", name, path])
    }
    pub fn select<'a>(
        all: &'a [Instance],
        name: &str,
        expected: Option<&str>,
    ) -> Result<&'a Instance> {
        let mut matches = all.iter().filter(|i| i.name.eq_ignore_ascii_case(name));
        if let Some(i) = matches.next()
            && matches.next().is_none()
            && i.name == name
            && i.backup()
            && !wslctl_engine::protected_instance(name)
            && expected.is_none_or(|id| id == i.id)
            && crate::deployment::debian::registration_id(&i.id)
        {
            return Ok(i);
        }
        Err(STARTUP)
    }
    pub const STARTUP: Failure = Failure::new(
        "state",
        "library.startup",
        "无法核实实例或登录启动项。请刷新清单，检查当前账号、安装包目录与启动项权限。",
    );
    pub fn token(sid: &str, i: &Instance) -> String {
        let mut h = Sha256::new();
        for field in [sid, &i.id, &i.name, &i.location, &i.version.to_string()] {
            h.update(field);
            h.update([0]);
        }
        format!("{:x}", h.finalize())
    }
    pub fn command(exe: &str, token: &str) -> Result<String> {
        let cmd = format!("\"{exe}\" --start-instance {token}");
        if !validate_location(exe)
            || exe.contains('%')
            || cmd.encode_utf16().count() >= 260
            || token.len() != 64
            || !token.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(STARTUP);
        }
        Ok(cmd)
    }
    pub fn owned(cmd: &str, t: &str) -> bool {
        cmd.strip_prefix('"')
            .and_then(|s| s.split_once('"'))
            .is_some_and(|(p, _)| command(p, t).is_ok_and(|expected| cmd == expected))
    }
}

#[cfg(test)]
mod tests {
    use super::{policy::*, *};
    use crate::management::{Instance, Kind};
    #[test]
    fn root_is_not_the_instance() {
        assert_eq!(
            target(r"D:\开发 环境\WSL\", "Ubuntu-lab").unwrap().location,
            r"D:\开发 环境\WSL\Ubuntu-lab"
        );
        for root in [
            r"C:\",
            r"D:\WSL\..",
            r"\\server\WSL",
            r"D:\docker\wsl",
            r"D:\x:bad",
            r"D:\WSL\NUL",
        ] {
            assert!(target(root, "lab").is_err());
        }
        for name in ["COM1", "..", "Docker-Desktop", "-d", "two words"] {
            assert!(target(r"D:\WSL", name).is_err());
        }
        for name in ["--help", "..", "one two", "a/b", "xyz\\abc"] {
            assert!(!official_name(name));
        }
    }
    #[test]
    fn import_is_in_place_and_detects_disk_changes() {
        let path = r"D:\开发 工作\Debian-X\ext4.vhdx";
        assert_eq!(
            link_args("Debian-X", path).unwrap(),
            ["--import-in-place", "Debian-X", path]
        );
        for bad in [
            r"D:\ext4.vhdx",
            r"D:\WSL\fake.vhdx",
            r"D:\docker\ext4.vhdx",
            r"D:\WSL\..\ext4.vhdx",
            r"D:\a\ext4.vhdx:alt",
        ] {
            assert!(link_args("old", bad).is_err());
        }
        let stamp = |id, ms| disk_stamp(b"vhdxfile", (0, 1, id), 1 << 30, ms).unwrap();
        assert_ne!(stamp(1, 0), stamp(2, 0));
        assert_ne!(stamp(1, 0), stamp(1, 1));
        assert!(disk_stamp(b"notavhdx", (0, 1, 1), 1 << 30, 0).is_none());
        assert!(disk_stamp(b"vhdxfile", (0, 1, 1), 8, 0).is_none());
    }
    #[test]
    fn login_is_bound_to_one_registration() {
        let mut i = Instance {
            name: "Ubuntu-x".into(),
            id: "{00000000-1111-2222-3333-444444444444}".into(),
            location: r"D:\WSL\Ubuntu-x".into(),
            kind: Kind::Linked,
            version: 2,
            running: false,
            default: true,
        };
        let t = token("sid", &i);
        let cmd = command(r"D:\My Apps\wslctl.exe", &t).unwrap();
        assert!(owned(&cmd, &t));
        assert!(!owned(&(cmd.clone() + " --other"), &t));
        assert!(!owned(&cmd, &token("other", &i)));
        assert!(command(r"D:\%env%\app.exe", &t).is_err());
        assert!(select(std::slice::from_ref(&i), &i.name, Some(&i.id)).is_ok());
        assert!(select(std::slice::from_ref(&i), &i.name, Some("old")).is_err());
        i.running = true;
        assert_eq!(t, token("sid", &i));
        i.location.push('2');
        assert_ne!(t, token("sid", &i));
        i.kind = Kind::Protected;
        assert!(select(&[i], "Ubuntu-x", None).is_err());
    }
}
