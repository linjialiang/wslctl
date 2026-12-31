//! Manage one checksummed Host block, preserving all other OpenSSH directives.
use crate::{Failure, Result};
use sha2::{Digest, Sha256};

pub(crate) const CONFLICT: Failure = Failure::new(
    "accounts",
    "accounts.config",
    "SSH 别名冲突。请备份 Windows 用户的 .ssh/config，改名重复的 Host，或核实旧实例已弃用后移除对应的 # wslctl 至 # /wslctl 整段，再重试。",
);

fn marker(id: &str, content: &str) -> String {
    format!("# wslctl {id} {:x}\n", Sha256::digest(content.as_bytes()))
}

/// Validate the exact stanza (including its checksum) and scan for competing
/// explicit Host entries, even if the expected marker already exists.
pub(crate) fn owned(existing: &str, id: &str, alias: &str) -> Result<bool> {
    render(existing, id, alias, Some(""))?;
    let start = format!("# wslctl {id} ");
    Ok(existing
        .trim_start_matches('\u{feff}')
        .lines()
        .any(|l| l.starts_with(&start)))
}

/// A block by itself cannot prove ownership after a registration or account
/// has been deleted. Require a corresponding local record, even on removal.
pub(crate) fn preflight(
    text: &str,
    id: &str,
    name: &str,
    enable: bool,
    recorded: bool,
) -> Result<()> {
    let exists = if enable {
        owned(text, id, name)?
    } else {
        render(text, id, name, None)? != text
    };
    if exists && !recorded {
        return Err(CONFLICT);
    }
    Ok(())
}

pub(crate) fn render(
    existing: &str,
    id: &str,
    alias: &str,
    section: Option<&str>,
) -> Result<String> {
    if existing.contains('\0') || existing.contains('\u{fffd}') {
        return Err(CONFLICT);
    }
    let input = existing.strip_prefix('\u{feff}').unwrap_or(existing);
    let start = format!("# wslctl {id} ");
    let end = format!("# /wslctl {id}\n");
    let mut text = String::new();
    let mut block = String::new();
    let mut found = false;
    let mut header = None;
    for line in input.split_inclusive('\n') {
        if line.starts_with(&start) {
            if found || header.is_some() {
                return Err(CONFLICT);
            }
            header = Some(line);
        } else if line == end {
            if header.take() != Some(marker(id, &block).as_str())
                || !alias.is_empty() && !block.starts_with(&format!("Host {alias}\n"))
            {
                return Err(CONFLICT);
            }
            found = true;
        } else if header.is_some() {
            block.push_str(line);
        } else {
            let line_start = line.split('#').next().unwrap_or_default().trim_start();
            let mut fields = line_start.split(|c: char| c.is_ascii_whitespace() || c == '=');
            if section.is_some()
                && fields
                    .next()
                    .is_some_and(|f| f.eq_ignore_ascii_case("host"))
                && fields.any(|field| field.trim_matches(['"', '\'']).eq_ignore_ascii_case(alias))
            {
                return Err(CONFLICT);
            }
            text.push_str(line);
        }
    }
    if header.is_some() {
        return Err(CONFLICT);
    }
    let mut next = String::new();
    if input != existing {
        next.push('\u{feff}');
    }
    if let Some(section) = section {
        if alias.is_empty()
            || alias
                .bytes()
                .any(|b| !(b.is_ascii_alphanumeric() || b"._-".contains(&b)))
        {
            return Err(CONFLICT);
        }
        // Restore the global scope before the user's original global options.
        let block = format!("Host {alias}\n{section}Host *\n");
        next.push_str(&marker(id, &block));
        next.push_str(&block);
        next.push_str(&end);
    }
    next.push_str(&text);
    Ok(next)
}

pub(crate) fn canonical(public: &str) -> Result<String> {
    let text = public.trim_end_matches(['\r', '\n']);
    if text.contains(['\r', '\n', '\0']) {
        return Err(super::INPUT);
    }
    let parsed = ssh_key::PublicKey::from_openssh(text).map_err(|_| super::INPUT)?;
    let plain = ssh_key::PublicKey::new(parsed.key_data().clone(), "")
        .to_openssh()
        .map_err(|_| super::INPUT)?;
    if wslctl_protocol::ssh::payload(&plain).is_none() {
        return Err(super::INPUT);
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_only_owned_host_sections() {
        let old = "# original\r\nForwardAgent no\r\nHost dev\r\n  Port 999\r\n";
        let a = render(old, "scope1", "my-root", Some("  Port 22\n")).unwrap();
        let b = render(&a, "scope2", "my-dev", Some("  Port 22\n")).unwrap();
        let c = render(&b, "scope1", "my-root", Some("  Port 222\n")).unwrap();
        assert!(c.contains("Host my-root\n  Port 222\n"));
        assert_eq!(
            render(&render(&c, "scope2", "", None).unwrap(), "scope1", "", None).unwrap(),
            old
        );
        assert!(render(&a.replace("Port 22", "Port 9"), "scope1", "", None).is_err());
        assert!(render(&a, "scope2", "MY-root", Some("")).is_err());
        assert!(render(old, "scope2", "dev", Some("")).is_err());
        assert!(render(old, "scope2", "bad\nHost *", Some("")).is_err());
        assert!(render("Host=DeV other", "scope2", "dev", Some("")).is_err());
    }
    #[test]
    fn stale_alias_is_not_adopted_by_a_reinstalled_registration() {
        let old = render(
            "Host personal\n",
            "old-1001",
            "box-dev",
            Some("  Port 22\n"),
        )
        .unwrap();
        assert!(owned(&old, "old-1001", "box-dev").unwrap());
        assert!(owned(&old, "new-1001", "box-dev").is_err());
        assert!(owned(&old, "old-1001", "box-reused").is_err());
        assert!(owned(&old.replace("22", "23"), "old-1001", "box-dev").is_err());
        assert!(owned(&format!("{old}Host 'BOX-DEV'\n"), "old-1001", "box-dev").is_err());
        assert_eq!(render(&old, "new-1001", "", None).unwrap(), old);
        assert!(!owned("Host personal\n", "new-1001", "box-dev").unwrap());
    }
    #[test]
    fn orphan_marker_cannot_be_taken_over_or_removed() {
        let text = render("Host personal\n", "id", "box-dev", Some("  Port 22\n")).unwrap();
        for enable in [true, false] {
            assert!(preflight(&text, "id", "box-dev", enable, false).is_err());
            assert!(preflight(&text, "id", "box-dev", enable, true).is_ok());
        }
        // A matching UID record cannot claim another user's explicit Host line.
        assert!(preflight("Host BOX-DEV", "id", "box-dev", true, true).is_err());
    }
    #[test]
    fn accepts_public_material_only() {
        let pair = crate::ssh::material::generate("").unwrap();
        assert_eq!(
            canonical(&format!("{} test.user\r\n", pair.public)).unwrap(),
            pair.public
        );
        assert!(canonical(&format!("{}\n{}", pair.public, pair.public)).is_err());
        assert!(canonical(&pair.private).is_err());
    }
}
