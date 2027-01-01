//! Account actions are always tied to a fresh instance and user snapshot.
//! Never put a password or passphrase in a serializable response.
use crate::{Failure, Result};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub users: Vec<User>,
    pub shells: Vec<String>,
    pub port: Option<u16>,
    pub reachable: bool,
    pub initialization_required: bool,
    #[serde(skip)]
    pub(crate) scope: String,
    #[serde(skip)]
    pub(crate) registration: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub uid: u32,
    pub name: String,
    pub home: String,
    pub shell: String,
    #[serde(rename = "passwordStatus")]
    pub password: String,
    pub default: bool,
    pub primary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirrors: Option<wslctl_protocol::accounts::Mirrors>,
    pub authorized: bool,
    pub alias: String,
    pub private_key: String,
    pub public_key: String,
    pub fingerprint: String,
    pub encrypted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_issue: Option<&'static str>,
    pub pending_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_action: Option<&'static str>,
    #[serde(skip)]
    pub(crate) binding: String,
}
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
impl User {
    /// Preserve the Linux account list even if this UID's credential binding
    /// cannot be trusted. Do not expose any partially read key information.
    pub(crate) fn inspected(mut self, inspect: impl FnOnce(&mut Self) -> Result<()>) -> Self {
        let mut view = self.clone();
        match inspect(&mut view) {
            Ok(()) => view,
            Err(e) => {
                self.key_issue = Some(e.reason);
                self
            }
        }
    }
    pub(crate) fn verified(&self) -> Result<&Self> {
        match self.key_issue {
            None => Ok(self),
            Some(reason) if reason == alias::CONFLICT.reason => Err(alias::CONFLICT),
            Some(_) => Err(crate::ssh::material::CONFLICT),
        }
    }
}
#[derive(Clone, Copy)]
pub enum Action<'a> {
    Create { user: &'a str, shell: &'a str },
    Default(u32),
    Delete(u32),
    Mirrors(u32, &'a str, &'a str),
    Shell(u32, &'a str),
    Password(u32, &'a str),
    DisablePassword(u32),
    Authorize(u32, &'a str),
    Rotate(u32, &'a str),
    Bind(u32, &'a str),
    Clear { uid: u32, delete_files: bool },
    EnableSsh(u16),
}
pub fn random_password() -> Result<String> {
    let mut bytes = zeroize::Zeroizing::new([0u8; 20]);
    getrandom::fill(bytes.as_mut()).map_err(|_| INPUT)?;
    const LETTERS: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";
    let mut value = String::with_capacity(24);
    value.push('a');
    for b in bytes.iter() {
        value.push(LETTERS[(b & 63) as usize] as char);
    }
    value.push_str("B2!");
    Ok(value)
}
pub(crate) const INPUT: Failure = Failure::new(
    "accounts",
    "accounts.input",
    "请检查用户名、登录 Shell、密码及密钥设置。",
);
pub(crate) const PORT: Failure = Failure::new(
    "accounts",
    "accounts.port",
    "SSH 端口无效或已被占用，请选择其他可用端口。",
);
pub fn check_port(port: u16) -> Result<()> {
    available(port)?;
    #[cfg(all(windows, target_arch = "x86_64"))]
    crate::host::manager::accounts::unreserved(port)?;
    Ok(())
}
pub(crate) fn available(port: u16) -> Result<()> {
    if port == 0 || std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_err() {
        return Err(PORT);
    }
    Ok(())
}
pub fn list(name: &str, id: Option<&str>) -> Result<Snapshot> {
    run(name, id, None)
}
pub fn apply(
    name: &str,
    id: Option<&str>,
    expected: &Snapshot,
    action: Action<'_>,
) -> Result<Snapshot> {
    run(name, id, Some((expected, action)))
}
fn run(name: &str, id: Option<&str>, request: Option<(&Snapshot, Action<'_>)>) -> Result<Snapshot> {
    if wslctl_engine::validate_new_instance(name).is_err()
        || wslctl_engine::protected_instance(name)
    {
        return Err(INPUT);
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    return crate::host::manager::accounts::run(name, id, request);
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (id, request);
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "SSH 密钥管理仅支持 Windows x64",
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn credential_error_is_isolated_but_still_protects_that_uid() {
        let users = [1000, 1001].map(|uid| {
            super::User {
                uid,
                ..Default::default()
            }
            .inspected(|u| {
                u.authorized = true;
                u.binding = "test".into();
                if uid == 1000 {
                    Err(super::alias::CONFLICT)
                } else {
                    Ok(())
                }
            })
        });
        assert_eq!(users[0].uid, 1000);
        assert_eq!(users[0].verified().unwrap_err().reason, "accounts.config");
        assert!(users[0].binding.is_empty() && !users[0].authorized);
        assert!(users[1].verified().unwrap().authorized);
    }
    #[test]
    fn fresh_passwords_are_compatible_with_private_pipe() {
        let a = super::random_password().unwrap();
        assert_ne!(a, super::random_password().unwrap());
        assert!(wslctl_protocol::accounts::valid_password(&a));
        assert!(super::check_port(0).is_err());
    }
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod alias;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod discovery;
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
pub(crate) mod transactions;
