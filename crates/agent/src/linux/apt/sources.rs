//! Only replace known Debian binary stanzas. A custom/ambiguous stanza requires human review.
use super::*;
use AptIssue::SourceConflict;
use std::collections::BTreeMap;
use wslctl_protocol::AptKeyring;

pub(super) const MANAGED: &str = "wslctl.sources";
pub(super) fn render(
    source: AptSource,
    code: &str,
    components: &[String],
    bootstrap: bool,
    ring: AptKeyring,
) -> Result<String> {
    wslctl_protocol::apt_sources_with_keyring(source, code, components, bootstrap, ring)
        .ok_or_else(|| io::Error::other(SourceConflict))
}

fn known_uri(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    matches!(scheme, "http" | "https")
        && (AptSource::ONLINE
            .iter()
            .any(|s| s.hosts().is_some_and(|(a, b)| host == a || host == b))
            || host.ends_with(".debian.org"))
        && !host.contains(['@', ':'])
        && matches!(path.trim_end_matches('/'), "debian" | "debian-security")
}

fn replace_suite(s: &str, code: &str) -> Result<bool> {
    for base in [code, "stable"] {
        if s == base || s == format!("{base}-updates") || s == format!("{base}-security") {
            return Ok(true);
        }
        if s == format!("{base}-backports") {
            return Ok(false);
        }
    }
    Err(io::Error::other(SourceConflict))
}

fn legacy(text: &str, code: &str) -> Result<String> {
    let mut output = String::new();
    for line in text.split_inclusive('\n') {
        let clean = line.split('#').next().unwrap_or_default().trim();
        if clean.split_ascii_whitespace().next() == Some("deb") {
            let mut rest = clean[3..].trim_start();
            if rest.starts_with('[') {
                rest = rest
                    .split_once(']')
                    .ok_or_else(|| io::Error::other(SourceConflict))?
                    .1;
            }
            let mut fields = rest.split_ascii_whitespace();
            let uri = fields
                .next()
                .ok_or_else(|| io::Error::other(SourceConflict))?;
            let suite = fields
                .next()
                .ok_or_else(|| io::Error::other(SourceConflict))?;
            if known_uri(uri) && replace_suite(suite, code)? {
                output.push_str("# wslctl: ");
            }
        }
        output.push_str(line);
    }
    Ok(output)
}

fn fields(stanza: &str) -> Result<BTreeMap<String, Vec<&str>>> {
    let mut values = BTreeMap::new();
    let mut name = String::new();
    for line in stanza
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
    {
        let data = if line.starts_with([' ', '\t']) {
            line
        } else {
            let (k, v) = line
                .split_once(':')
                .ok_or_else(|| io::Error::other(SourceConflict))?;
            name = k.to_ascii_lowercase();
            if name.is_empty() || values.insert(name.clone(), Vec::new()).is_some() {
                return Err(io::Error::other(SourceConflict));
            }
            v
        };
        values
            .get_mut(&name)
            .ok_or_else(|| io::Error::other(SourceConflict))?
            .extend(data.split_ascii_whitespace());
    }
    Ok(values)
}

// The WSL image's default file may contain only backports after an older
// installation. Remove it as a unit, but never silently discard another
// repository which a user has put in the same file.
pub(super) fn validate_default(text: &str, code: &str) -> Result<()> {
    let mut stanza = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        if !line.trim().is_empty() {
            stanza.push_str(line);
            stanza.push('\n');
            continue;
        }
        let values = fields(&stanza)?;
        if !values.is_empty() {
            if !values
                .get("uris")
                .is_some_and(|uris| !uris.is_empty() && uris.iter().all(|u| known_uri(u)))
                || !values.get("types").is_some_and(|kinds| {
                    !kinds.is_empty() && kinds.iter().all(|k| matches!(*k, "deb" | "deb-src"))
                })
            {
                return Err(io::Error::other(SourceConflict));
            }
            for suite in values
                .get("suites")
                .filter(|s| !s.is_empty())
                .ok_or_else(|| io::Error::other(SourceConflict))?
            {
                // Both normal repositories and this specific file's backports are removed.
                replace_suite(suite, code)?;
            }
        }
        stanza.clear();
    }
    Ok(())
}

fn replace_fields(stanza: &str, kind: &str, suites: Option<&str>) -> String {
    let mut output = String::new();
    let mut skip = false;
    for line in stanza.split_inclusive('\n') {
        if line.starts_with([' ', '\t']) && skip {
            continue;
        }
        if !line.starts_with('#') {
            skip = false;
        }
        if let Some((k, _)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("types") {
                output.push_str(&format!("Types: {kind}\n"));
                skip = true;
                continue;
            }
            if k.eq_ignore_ascii_case("suites")
                && let Some(list) = suites
            {
                output.push_str(&format!("Suites: {list}\n"));
                skip = true;
                continue;
            }
        }
        output.push_str(line);
    }
    output
}

fn stanza(text: &str, code: &str) -> Result<String> {
    let values = fields(text)?;
    if values.get("enabled").is_some_and(|v| {
        v.len() == 1
            && matches!(
                v[0].to_ascii_lowercase().as_str(),
                "no" | "false" | "off" | "0"
            )
    }) || !values.get("types").is_some_and(|v| v.contains(&"deb"))
        || !values
            .get("uris")
            .is_some_and(|v| v.iter().any(|u| known_uri(u)))
    {
        return Ok(text.to_owned());
    }
    let types = &values["types"];
    if values["uris"].iter().any(|u| !known_uri(u))
        || types.iter().any(|k| !matches!(*k, "deb" | "deb-src"))
    {
        return Err(io::Error::other(SourceConflict));
    }
    let suites = values
        .get("suites")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| io::Error::other(SourceConflict))?;
    let mut keep = Vec::new();
    for suite in suites {
        if !replace_suite(suite, code)? {
            keep.push(*suite);
        }
    }
    if keep.len() == suites.len() {
        return Ok(text.to_string());
    }
    let mut output = String::new();
    if types.contains(&"deb-src") {
        output.push_str(&replace_fields(text, "deb-src", None));
    }
    if !keep.is_empty() {
        if !output.is_empty() {
            output.push_str("\n\n");
        }
        output.push_str(&replace_fields(text, "deb", Some(&keep.join(" "))));
    }
    if output.is_empty() {
        // Comment every line, including continuations, to preserve the original for review.
        for line in text.split_inclusive('\n') {
            output.push_str("# wslctl: ");
            output.push_str(line);
        }
    }
    Ok(output)
}

pub(super) fn reconcile(name: &str, original: &str, code: &str) -> Result<String> {
    if !name.ends_with(".sources") {
        return legacy(original, code);
    }
    let mut output = String::new();
    let mut start = 0;
    let mut end = 0;
    for line in original.split_inclusive('\n') {
        if line.trim().is_empty() {
            output.push_str(&stanza(&original[start..end], code)?);
            output.push_str(line);
            start = end + line.len();
        }
        end += line.len();
    }
    output.push_str(&stanza(&original[start..], code)?);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_pins_all_three_suites_and_keyring() {
        let c = Catalog::embedded().unwrap();
        for source in [AptSource::Official, AptSource::Ustc] {
            for code in ["bookworm", "trixie"] {
                let text = render(
                    source,
                    code,
                    &c.base.items[0].components,
                    false,
                    AptKeyring::Pgp,
                )
                .unwrap();
                assert_eq!(text.matches("Signed-By: ").count(), 3);
                assert_eq!(text.matches("debian-archive-keyring.pgp\n").count(), 3);
                assert_eq!(text.matches("Check-Valid-Until: yes\n").count(), 3);
                assert_eq!(text.matches("Valid-Until-Max: 15552000\n").count(), 1);
                assert_eq!(text.matches("Valid-Until-Max: 864000\n").count(), 2);
                let parts = &c.base.items[0].components;
                let old = wslctl_protocol::apt_sources(source, code, parts, false).unwrap();
                for version in [&old, &text] {
                    assert!(wslctl_protocol::matches_apt_sources(
                        version, source, code, parts
                    ));
                    assert!(!wslctl_protocol::matches_apt_sources(
                        &version.replace("Check-Valid-Until: yes", "Check-Valid-Until: no"),
                        source,
                        code,
                        parts
                    ));
                }
                assert_eq!(text.matches("https://").count(), 3);
                assert_eq!(text.matches("non-free-firmware").count(), 3);
                for suffix in ["", "-updates", "-security"] {
                    assert!(text.contains(&format!("Suites: {code}{suffix}\n")));
                }
                assert_eq!(
                    text.matches("mirrors.ustc.edu.cn").count(),
                    if source == AptSource::Ustc { 3 } else { 0 }
                );
                assert_eq!(
                    render(
                        source,
                        code,
                        &c.base.items[0].components,
                        true,
                        AptKeyring::Pgp
                    )
                    .unwrap()
                    .matches("Components: main\n")
                    .count(),
                    3
                );
            }
        }
    }
    #[test]
    fn deb822_preserves_source_only_backports_and_third_party() {
        let third = "Types: deb\nURIs: https://other.example/apt\nSuites: release\n";
        let disabled =
            "Enabled: No\nTypes: deb\nURIs: https://deb.debian.org/debian\nSuites: bookworm\n";
        let text = format!(
            "Types: deb deb-src\nURIs: https://deb.debian.org/debian\nSuites: trixie trixie-updates\n trixie-backports\nComponents: main\n\n{third}\n{disabled}"
        );
        let result = reconcile("demo.sources", &text, "trixie").unwrap();
        assert!(result.contains(third) && result.contains(disabled));
        assert!(
            result.contains("Types: deb-src\n") && result.contains("Suites: trixie-backports\n")
        );
        assert_eq!(
            result,
            reconcile("demo.sources", &result, "trixie").unwrap()
        );
    }
    #[test]
    fn reject_mixed_or_changed_distribution() {
        let sample = "Types: deb\nURIs: https://deb.debian.org/debian\n https://example.org/third\nSuites: trixie";
        assert!(reconcile("test.sources", sample, "trixie").is_err());
        assert!(
            reconcile(
                "test.list",
                "deb https://deb.debian.org/debian bookworm main",
                "trixie"
            )
            .is_err()
        );
        let text = "deb [arch=amd64] http://mirrors.ustc.edu.cn/debian trixie main\ndeb-src https://deb.debian.org/debian trixie main\ndeb https://a.example/repo custom main";
        let after = reconcile("test.list", text, "trixie").unwrap();
        assert_eq!(after, format!("# wslctl: {text}"));
        assert_eq!(reconcile("test.list", &after, "trixie").unwrap(), after);
    }
}
