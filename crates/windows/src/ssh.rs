//! Local Windows sign-in keys. No developer or server packages are installed by this API.
use crate::{Failure, Result};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub user: String,
    pub uid: u32,
    pub public_key: Option<String>,
    pub fingerprint: Option<String>,
    pub encrypted: bool,
    pub authorized: bool,
    pub listening_port: Option<u16>,
    pub identity_file: String,
    pub created: bool,
    /// Opaque binding to the exact registration, account and key previewed by the user.
    #[serde(skip)]
    pub binding: String,
}
pub struct Request<'a> {
    pub name: &'a str,
    pub registration: Option<&'a str>,
    pub binding: Option<&'a str>,
    pub root: bool,
    pub apply: bool,
    pub passphrase: &'a str,
}
pub fn run(req: Request<'_>) -> Result<Status> {
    if wslctl_engine::validate_new_instance(req.name).is_err()
        || wslctl_engine::protected_instance(req.name)
        || req.passphrase.len() > 1024
        || req.passphrase.contains(['\n', '\r', '\0'])
        || !req.apply && !req.passphrase.is_empty()
    {
        return Err(Failure::new(
            "ssh",
            "ssh.input",
            "请核对实例名及密钥口令，口令上限为 1024 字节，不能包含换行。",
        ));
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    return crate::host::manager::keys::run(req);
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    Err(Failure::new(
        "host",
        "windows.unsupported",
        "SSH 密钥管理仅支持 Windows x64",
    ))
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod material {
    use super::*;
    use sha2::{Digest, Sha256};
    use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, rand_core::OsRng};
    use zeroize::Zeroizing;
    pub const CONFLICT: Failure = Failure::new(
        "ssh",
        "ssh.identity",
        "实例、账号或密钥发生变化，或文件权限不安全。请保留原文件并重新检查。",
    );
    pub const KEY: Failure = Failure::new(
        "ssh",
        "ssh.key",
        "无法安全创建登录密钥。请核对当前 Windows 用户的 .ssh 目录权限及可用空间。",
    );
    pub struct Pair {
        pub private: Zeroizing<String>,
        pub public: String,
        pub fingerprint: String,
        pub encrypted: bool,
    }
    pub fn generate(password: &str) -> Result<Pair> {
        let key = PrivateKey::random(&mut OsRng, Algorithm::Ed25519).map_err(|_| KEY)?;
        let key = if password.is_empty() {
            key
        } else {
            key.encrypt(&mut OsRng, password.as_bytes())
                .map_err(|_| KEY)?
        };
        parse(key.to_openssh(LineEnding::LF).map_err(|_| KEY)?)
    }
    pub fn parse(private: Zeroizing<String>) -> Result<Pair> {
        let k = PrivateKey::from_openssh(private.as_bytes()).map_err(|_| CONFLICT)?;
        if k.algorithm() != Algorithm::Ed25519 || !k.comment().is_empty() {
            return Err(CONFLICT);
        }
        let public = k.public_key().to_openssh().map_err(|_| CONFLICT)?;
        let fingerprint = k.fingerprint(HashAlg::Sha256).to_string();
        Ok(Pair {
            private,
            public,
            fingerprint,
            encrypted: k.is_encrypted(),
        })
    }
    pub fn bind(scope: &str, user: &str, uid: u32, key: Option<&Pair>) -> String {
        let digest = key
            .map(|k| format!("{:x}", Sha256::digest(k.private.as_bytes())))
            .unwrap_or_default();
        format!(
            "{:x}",
            Sha256::digest(format!("v1\0{scope}\0{user}\0{uid}\0{digest}"))
        )
    }
    #[test]
    fn sign_in_key_round_trip_and_binding_do_not_expose_secrets() {
        for pass in ["", "fixture passphrase"] {
            let k = generate(pass).unwrap();
            assert_eq!(k.encrypted, !pass.is_empty());
            assert!(k.public.starts_with("ssh-ed25519 ") && k.fingerprint.starts_with("SHA256:"));
            assert!(wslctl_protocol::ssh::payload(&k.public).is_some());
            let other = parse(k.private.clone()).unwrap();
            assert_eq!(k.public, other.public);
            if k.encrypted {
                assert!(!k.private.contains(pass));
                let opened = PrivateKey::from_openssh(k.private.as_bytes())
                    .unwrap()
                    .decrypt(pass)
                    .unwrap();
                assert_eq!(opened.public_key().to_openssh().unwrap(), k.public);
            }
            let id = bind("instance-A", "dev", 1000, Some(&k));
            for change in [
                bind("instance-B", "dev", 1000, Some(&k)),
                bind("instance-A", "dev", 1001, Some(&k)),
                bind("instance-A", "other", 1000, Some(&k)),
                bind("instance-A", "dev", 1000, None),
            ] {
                assert_ne!(id, change)
            }
            let s = Status {
                user: "dev".into(),
                uid: 1000,
                public_key: Some(k.public),
                fingerprint: Some(k.fingerprint),
                encrypted: k.encrypted,
                authorized: true,
                listening_port: None,
                created: true,
                identity_file: "id_ed25519".into(),
                binding: id.clone(),
            };
            let report = serde_json::to_string(&s).unwrap();
            assert!(
                !report.contains(&id)
                    && !report.contains("PRIVATE KEY")
                    && !report.contains("fixture")
            );
        }
    }
}
