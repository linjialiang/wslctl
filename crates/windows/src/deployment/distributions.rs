//! x64 installable artifacts from Microsoft's built-in WSL distribution catalog.
//! Do not install legacy Store-only entries or archives without a SHA-256 pin.
use super::{Result, debian::INVALID};
use std::collections::{BTreeMap, HashSet};

pub(crate) fn parse(bytes: &[u8]) -> Result<BTreeMap<String, (String, String)>> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let groups = json["ModernDistributions"].as_object().ok_or(INVALID)?;
    let mut files = BTreeMap::new();
    let mut names = HashSet::new();
    for group in groups.values() {
        for entry in group.as_array().ok_or(INVALID)? {
            let Some(name) = entry["Name"]
                .as_str()
                .filter(|s| crate::library::official_name(s))
            else {
                continue;
            };
            let amd64 = &entry["Amd64Url"];
            let (Some(url), Some(digest)) = (amd64["Url"].as_str(), amd64["Sha256"].as_str())
            else {
                continue;
            };
            let digest = digest.strip_prefix("0x").unwrap_or(digest);
            if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let Some((domain, _)) = url
                .strip_prefix("https://")
                .and_then(|url| url.split_once('/'))
            else {
                continue;
            };
            if !url.ends_with(".wsl")
                || !domain.contains('.')
                || !domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
                || url.contains(['#', '\\'])
                || url.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                continue;
            }
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(INVALID);
            }
            files.insert(
                name.to_owned(),
                (url.to_owned(), digest.to_ascii_lowercase()),
            );
        }
    }
    if files.is_empty() {
        return Err(INVALID);
    }
    Ok(files)
}

#[test]
fn windows_catalog_requires_unique_pinned_x64_sources() {
    let entry = serde_json::json!({"Name":"Debian","Amd64Url":{"Url":"https://salsa.debian.org/dist.wsl","Sha256":format!("0x{}","ab".repeat(32))}});
    let parse_entries = |entries| {
        parse(
            &serde_json::to_vec(&serde_json::json!({"ModernDistributions":{"Debian":entries}}))
                .unwrap(),
        )
    };
    let valid = parse_entries(vec![entry.clone()]).unwrap();
    assert_eq!(valid["Debian"].1, "ab".repeat(32));
    assert!(parse_entries(vec![entry.clone(), entry.clone()]).is_err());
    for (k, v) in [
        ("Url", "http://test.invalid/file"),
        ("Url", "https://a:b@host.invalid/file"),
        ("Sha256", "abc"),
    ] {
        let mut bad = entry.clone();
        bad["Amd64Url"][k] = serde_json::json!(v);
        assert!(parse_entries(vec![bad]).is_err());
    }
}
