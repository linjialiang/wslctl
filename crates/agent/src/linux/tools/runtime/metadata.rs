//! Resolve executable versions and expected hashes from the upstream projects.
//! Mirror selection changes the transport, never the trusted metadata.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha512;
use std::io::Read;

const FNM_PREFIX: &str = "https://github.com/Schniz/fnm/releases/download";
const NPM: &str = "https://registry.npmjs.org";
pub(super) const FNM_BYTES: u64 = 3_360_953;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    pub version: String,
    pub digest: String,
    pub size: Option<u64>,
    pub platform: Option<String>,
    pub engine: Option<String>,
}

pub(super) fn stable(s: &str) -> Option<Version> {
    let v = Version::parse(s).ok()?;
    (v.pre.is_empty() && v.build.is_empty() && v.major > 0 && v.to_string() == s && s.len() <= 32)
        .then_some(v)
}

fn valid_sri(s: &str) -> bool {
    s.strip_prefix("sha512-")
        .and_then(|v| STANDARD.decode(v).ok())
        .is_some_and(|bytes| bytes.len() == 64)
}

pub(super) fn matches(path: &Path, digest: &str) -> Result<bool> {
    let file = fs::File::open(path)?;
    // Bound reads even on an invalid or replaced cache file.
    if file.metadata()?.len() > 256 << 20 {
        return Ok(false);
    }
    let mut reader = io::BufReader::new(file.take((256 << 20) + 1));
    if digest.starts_with("sha512-") {
        let mut h = Sha512::new();
        io::copy(&mut reader, &mut h)?;
        Ok(format!("sha512-{}", STANDARD.encode(h.finalize())) == digest)
    } else {
        let mut h = Sha256::new();
        io::copy(&mut reader, &mut h)?;
        Ok(format!("{:x}", h.finalize()) == digest)
    }
}

fn valid_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn compatible(engine: &str, node: &str) -> bool {
    stable(node).is_some_and(|version| {
        engine.split("||").any(|rule| {
            VersionReq::parse(&rule.split_ascii_whitespace().collect::<Vec<_>>().join(", "))
                .is_ok_and(|req| req.matches(&version))
        })
    })
}

impl Pin {
    pub fn valid(&self, id: &str, node: &str) -> bool {
        let Some(v) = stable(&self.version) else {
            return false;
        };
        match id {
            "fnm" | "node" => {
                valid_hex(&self.digest)
                    && self.platform.is_none()
                    && self.engine.is_none()
                    && if id == "fnm" {
                        matches!(self.size, Some(1..=67_108_864))
                    } else {
                        self.size.is_none()
                    }
            }
            "pnpm" => {
                self.size.is_none()
                    && valid_sri(&self.digest)
                    && self.engine.as_ref().is_some_and(|e| compatible(e, node))
                    && if v.major >= 12 {
                        self.platform.as_ref().is_some_and(|s| valid_sri(s))
                    } else {
                        self.platform.is_none()
                    }
            }
            _ => false,
        }
    }

    pub fn assets(&self, id: &str, req: &Request) -> Vec<(String, &str)> {
        let v = &self.version;
        let base = req.sources.pnpm_url();
        let main = match id {
            "fnm" => format!("{FNM_PREFIX}/v{v}/fnm-linux.zip"),
            "node" => format!("{}/v{v}/node-v{v}-linux-x64.tar.gz", req.sources.node_url()),
            "pnpm" => format!("{base}/pnpm/-/pnpm-{v}.tgz"),
            _ => unreachable!(),
        };
        let mut result = vec![(main, self.digest.as_str())];
        if let Some(digest) = self.platform.as_deref() {
            result.push((
                format!("{base}/@pnpm/exe.linux-x64/-/exe.linux-x64-{v}.tgz"),
                digest,
            ));
        }
        result
    }
}

pub(super) fn bundled(c: &Component, id: &str) -> Result<Pin> {
    let get = |map: &std::collections::BTreeMap<String, String>, key: &str| {
        map.get(key).cloned().ok_or_else(|| integrity(id))
    };
    Ok(Pin {
        version: get(&c.versions, id)?,
        digest: match id {
            "fnm" => get(&c.sha256, "linux")?,
            "node" => get(&c.sha256, id)?,
            "pnpm" => get(&c.integrity, id)?,
            _ => return Err(integrity(id)),
        },
        size: (id == "fnm").then_some(FNM_BYTES),
        platform: (id == "pnpm")
            .then(|| get(&c.integrity, "pnpm-linux-x64"))
            .transpose()?,
        engine: (id == "pnpm").then(|| ">=18".to_owned()),
    })
}

fn get(req: &Request, id: &str, url: &str) -> Result<Value> {
    serde_json::from_slice(&transfer::metadata(req, id, url)?).map_err(|_| integrity(id))
}

fn github(doc: &Value) -> Option<Pin> {
    if doc.get("draft")?.as_bool()? || doc.get("prerelease")?.as_bool()? {
        return None;
    }
    let version = doc["tag_name"].as_str()?.strip_prefix('v')?;
    stable(version)?;
    let url = format!("{FNM_PREFIX}/v{version}/fnm-linux.zip");
    let mut assets = doc["assets"]
        .as_array()?
        .iter()
        .filter(|a| a["name"] == "fnm-linux.zip");
    let asset = assets.next()?;
    if assets.next().is_some() || asset["browser_download_url"] != url {
        return None;
    }
    let pin = Pin {
        version: version.to_owned(),
        size: Some(asset["size"].as_u64()?),
        digest: asset["digest"]
            .as_str()?
            .strip_prefix("sha256:")?
            .to_ascii_lowercase(),
        platform: None,
        engine: None,
    };
    pin.valid("fnm", "").then_some(pin)
}

fn latest_lts(doc: &Value) -> Option<Version> {
    doc.as_array()?
        .iter()
        .filter(|v| {
            v["lts"].as_str().is_some_and(|s| !s.is_empty())
                && v["files"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|s| s == "linux-x64"))
        })
        .filter_map(|v| stable(v["version"].as_str()?.strip_prefix('v')?))
        .max()
}
fn node_digest(doc: &str, v: &str) -> Option<String> {
    let target = format!("node-v{v}-linux-x64.tar.gz");
    let mut matches = doc.lines().filter_map(|line| {
        let mut parts = line.split_ascii_whitespace();
        let digest = parts.next()?;
        (parts.next()? == target && parts.next().is_none() && valid_hex(digest))
            .then(|| digest.to_ascii_lowercase())
    });
    let d = matches.next()?;
    matches.next().is_none().then_some(d)
}

fn npm_digest(doc: &Value, v: &str, native: bool) -> Option<String> {
    let (name, path) = if native {
        ("@pnpm/exe.linux-x64", "exe.linux-x64")
    } else {
        ("pnpm", "pnpm")
    };
    let expected = format!("{NPM}/{name}/-/{path}-{v}.tgz");
    let digest = doc["dist"]["integrity"].as_str()?;
    if doc["name"] != name
        || doc["version"] != v
        || doc["dist"]["tarball"] != expected
        || !valid_sri(digest)
        || doc["dependencies"]
            .as_object()
            .is_some_and(|deps| !deps.is_empty())
    {
        return None;
    }
    if native
        && (doc["os"] != serde_json::json!(["linux"])
            || doc["cpu"] != serde_json::json!(["x64"])
            || doc["libc"] != serde_json::json!(["glibc"]))
    {
        return None;
    }
    Some(digest.to_owned())
}

fn pnpm(req: &Request, node: &str) -> Result<Pin> {
    let invalid = || integrity("pnpm");
    let mut doc = get(req, "pnpm", &format!("{NPM}/pnpm/latest"))?;
    let current = stable(doc["version"].as_str().ok_or_else(invalid)?).ok_or_else(invalid)?;
    if !compatible(doc["engines"]["node"].as_str().ok_or_else(invalid)?, node) {
        let tags = get(req, "pnpm", &format!("{NPM}/-/package/pnpm/dist-tags"))?;
        let mut candidates: Vec<_> = tags
            .as_object()
            .ok_or_else(invalid)?
            .iter()
            .filter_map(|(k, v)| {
                let version = stable(v.as_str()?)?;
                (version < current
                    && version.major >= 8
                    && k == &format!("latest-{}", version.major))
                    .then_some(version)
            })
            .collect();
        candidates.sort_unstable();
        for release in candidates.into_iter().rev().take(8) {
            let alt = get(req, "pnpm", &format!("{NPM}/pnpm/{release}"))?;
            if alt["version"] != release.to_string() {
                return Err(invalid());
            }
            if compatible(alt["engines"]["node"].as_str().ok_or_else(invalid)?, node) {
                doc = alt;
                break;
            }
        }
    }
    let version = doc["version"].as_str().ok_or_else(invalid)?;
    let engine = doc["engines"]["node"].as_str().ok_or_else(invalid)?;
    if !compatible(engine, node) {
        return Err(issue("pnpm", "install", false));
    }
    let platform = if stable(version).ok_or_else(invalid)?.major >= 12 {
        if doc["optionalDependencies"]["@pnpm/exe.linux-x64"] != version {
            return Err(invalid());
        }
        let native = get(
            req,
            "pnpm",
            &format!("{NPM}/@pnpm%2fexe.linux-x64/{version}"),
        )?;
        Some(npm_digest(&native, version, true).ok_or_else(invalid)?)
    } else {
        None
    };
    Ok(Pin {
        version: version.to_owned(),
        digest: npm_digest(&doc, version, false).ok_or_else(invalid)?,
        platform,
        size: None,
        engine: Some(engine.to_owned()),
    })
}

pub(super) fn latest(req: &Request, id: &str, node: &str) -> Result<Pin> {
    let invalid = || integrity(id);
    match id {
        "fnm" => github(&get(
            req,
            id,
            "https://api.github.com/repos/Schniz/fnm/releases/latest",
        )?)
        .ok_or_else(invalid),
        "node" => {
            let version = latest_lts(&get(req, id, "https://nodejs.org/dist/index.json")?)
                .ok_or_else(invalid)?
                .to_string();
            let hashes = transfer::metadata(
                req,
                id,
                &format!("https://nodejs.org/dist/v{version}/SHASUMS256.txt"),
            )?;
            let digest = node_digest(
                std::str::from_utf8(&hashes).map_err(|_| invalid())?,
                &version,
            )
            .ok_or_else(invalid)?;
            Ok(Pin {
                version,
                digest,
                size: None,
                platform: None,
                engine: None,
            })
        }
        "pnpm" => pnpm(req, node),
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn lts_requires_stable_linux_x64_and_exact_single_digest() {
        let v = latest_lts(&json!([
            {"version":"v25.0.0","files":["linux-x64"],"lts":false},
            {"version":"v30.0.0-rc.1","files":["linux-x64"],"lts":"New"},
            {"version":"v18.5.0","files":["linux-x64"],"lts":"LTS"},
            {"version":"v22.0.0","files":["linux-arm64"],"lts":"LTS"},
            {"version":"v20.8.0","files":["linux-x64"],"lts":"LTS"}
        ]));
        assert_eq!(v.unwrap().to_string(), "20.8.0");
        let line = format!("{}  node-v20.8.0-linux-x64.tar.gz\n", "1".repeat(64));
        assert!(node_digest(&line, "20.8.0").is_some());
        assert!(node_digest(&line.repeat(2), "20.8.0").is_none());
        assert!(node_digest(&line, "20.8.2").is_none());
    }
    #[test]
    fn github_requires_trustworthy_release_and_asset() {
        let mut d = json!({"draft":false,"prerelease":false,"tag_name":"v1.39.0","assets":[{"name":"fnm-linux.zip","size":4,"digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":format!("{FNM_PREFIX}/v1.39.0/fnm-linux.zip")}]});
        assert!(github(&d).is_some());
        d["prerelease"] = json!(true);
        assert!(github(&d).is_none());
        d["prerelease"] = json!(false);
        d["assets"][0]["browser_download_url"] = json!("https://example.invalid");
        assert!(github(&d).is_none());
    }
    #[test]
    fn pnpm_platform_bounds_and_compatibility() {
        assert!(compatible(">=22.13", "22.14.0"));
        assert!(!compatible(">=22.13", "22.12.2"));
        assert!(compatible(">=18.0.0 <20 || >=22", "26.15.1"));
        let mut doc = json!({"name":"@pnpm/exe.linux-x64","version":"12.0.1","os":["linux"],"cpu":["x64"],"libc":["glibc"],
            "dist":{"tarball":"https://registry.npmjs.org/@pnpm/exe.linux-x64/-/exe.linux-x64-12.0.1.tgz","integrity":format!("sha512-{}",STANDARD.encode([11u8;64]))}});
        assert!(npm_digest(&doc, "12.0.1", true).is_some());
        doc["cpu"] = json!(["arm64"]);
        assert!(npm_digest(&doc, "12.0.1", true).is_none());
    }
}
