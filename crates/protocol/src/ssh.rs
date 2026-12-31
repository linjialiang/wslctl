//! Shared, read-only account and authorized_keys policy. No private key crosses WSL.
use serde::{Deserialize, Serialize};

pub const AUTHORIZE: &str = "--authorize-wsl-key";
pub const MAX_AUTHORIZED: usize = 1 << 20;
pub const MAX_PASSWD: usize = 1 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authorization {
    pub user: String,
    pub uid: u32,
    pub public: String,
}

pub fn valid_user(user: &str, uid: u32) -> bool {
    if uid == 0 {
        return user == "root";
    }
    (1000..u32::MAX).contains(&uid)
        && !matches!(uid, 65534 | 65535)
        && !matches!(user, "root" | "nobody")
        && user.len() <= 64
        && user
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn safe_home(path: &str, uid: u32) -> bool {
    if uid == 0 {
        path == "/root"
    } else {
        ["/home/", "/var/home/", "/usr/home/"].iter().any(|prefix| {
            path.strip_prefix(prefix).is_some_and(|leaf| {
                !matches!(leaf, "" | "." | "..")
                    && leaf.len() <= 255
                    && leaf
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        })
    }
}

/// Require a unique local passwd entry. Use the actual home, never $HOME or
/// a path supplied by the Windows caller.
pub fn home<'a>(passwd: &'a str, user: &str, uid: u32) -> Option<&'a str> {
    if !valid_user(user, uid) || passwd.len() > MAX_PASSWD {
        return None;
    }
    let mut found = None;
    for line in passwd
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let mut fields = line.split(':');
        let name = fields.next()?;
        let id = fields.nth(1)?.parse::<u32>().ok()?;
        if name != user && id != uid {
            continue;
        }
        if name != user || id != uid || found.is_some() {
            return None;
        }
        let path = fields.nth(2)?;
        let shell = fields.next()?;
        if fields.next().is_some()
            || !shell.starts_with('/')
            || matches!(shell.rsplit('/').next(), Some("nologin" | "false" | ""))
        {
            return None;
        }
        if !safe_home(path, uid) {
            return None;
        }
        found = Some(path);
    }
    found
}

/// The 51-byte OpenSSH wire encoding contains a fixed 19-byte header and
/// a 32-byte Ed25519 public key. Exclude options, comments and newlines.
pub fn payload(public: &str) -> Option<&str> {
    // Imported RSA public keys have already been decoded and re-encoded
    // by ssh-key on the host. Never accept options or embedded lines.
    if let Some(body) = public.strip_prefix("ssh-rsa ") {
        let plain = body.trim_end_matches('=');
        return ((372..=3000).contains(&body.len())
            && body.len().is_multiple_of(4)
            && body.len() - plain.len() <= 2
            && plain.starts_with("AAAAB3NzaC1yc2E")
            && plain
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b)))
        .then_some(body);
    }
    let body = public.strip_prefix("ssh-ed25519 ")?;
    (body.len() == 68
        && body.starts_with("AAAAC3NzaC1lZDI1NTE5AAAAI")
        && (b'A'..=b'P').contains(&body.as_bytes()[25])
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b)))
    .then_some(body)
}

/// A matching restricted key is a conflict. Adding an unrestricted line
/// alongside it would silently defeat its restrictions. Never edit options.
pub fn authorized(data: &[u8], public: &str) -> Option<bool> {
    let body = payload(public)?.as_bytes();
    let algorithm = public.split_once(' ')?.0.as_bytes();
    if data.len() > MAX_AUTHORIZED || data.contains(&0) {
        return None;
    }
    let mut found = false;
    for line in data.split(|b| *b == b'\n') {
        let line = line.trim_ascii_start();
        if line.starts_with(b"#") || !line.windows(body.len()).any(|w| w == body) {
            continue;
        }
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        if found || words.next() != Some(algorithm) || words.next() != Some(body) {
            return None;
        }
        found = true;
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    #[test]
    fn single_public_key_only() {
        assert!(payload(KEY).is_some());
        for key in [
            format!("{KEY}\n"),
            format!("{KEY} third-party"),
            format!("command=\"id\" {KEY}"),
            KEY.replace("AAAAIA", "AAAAI/"),
            KEY.replace("AAAAC", "AAAAB"),
        ] {
            assert!(payload(&key).is_none());
        }
    }
    #[test]
    fn restricted_or_duplicate_key_is_never_downgraded() {
        assert_eq!(
            authorized(format!("# {KEY}\r\n").as_bytes(), KEY),
            Some(false)
        );
        assert_eq!(
            authorized(format!("  {KEY} old comment\r\n").as_bytes(), KEY),
            Some(true)
        );
        for data in [
            format!("restrict {KEY}"),
            format!("from=\"one two\" {KEY}"),
            format!("{KEY}\n{KEY}"),
            format!("# foo\0\n{KEY}"),
        ] {
            assert_eq!(authorized(data.as_bytes(), KEY), None);
        }
    }
    #[test]
    fn bind_local_account_uniquely() {
        let passwd = "root:x:0:0::/root:/bin/sh\nuser:x:1000:1000::/var/home/actual:/bin/sh\n";
        assert_eq!(home(passwd, "user", 1000), Some("/var/home/actual"));
        assert_eq!(home(passwd, "root", 0), Some("/root"));
        for bad in [
            passwd.replace("/var/home/actual", "/mnt/c/other"),
            passwd.replace("actual", ".."),
            passwd.replace("bin/sh", "bin/false"),
            format!("{passwd}other:x:1000:1000::/home/other:/bin/sh"),
            format!("{passwd}user:x:2000:1000::/home/user:/bin/sh"),
        ] {
            assert_eq!(home(&bad, "user", 1000), None);
        }
        assert!(!valid_user("root", 1000));
        assert!(!valid_user("other", 0));
        assert!(!valid_user("-u", 1000));
    }
}
