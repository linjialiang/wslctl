//! Read-only comparison of the same target files over the selected network.
use crate::{
    Failure, Result,
    management::{Instance, Kind},
    preferences::Settings,
};
#[cfg(any(windows, test))]
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use wslctl_engine::Sources;
#[cfg(any(windows, test))]
use wslctl_engine::{MIRRORS, PNPM_MIRRORS};

pub const UNAVAILABLE: Failure = Failure::new(
    "network",
    "network.sample",
    "网络测试失败，请检查代理、DNS、证书或镜像同步情况",
);
pub const LABELS: [&str; 6] = [
    "官方",
    "npmmirror",
    "腾讯云",
    "阿里云",
    "清华大学",
    "华为云",
];
pub const PNPM_LABELS: [&str; 6] = [
    "官方",
    "npmmirror",
    "腾讯云",
    "腾讯云 Cloud",
    "华为云",
    "华为云 Mirror",
];
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub source: &'static str,
    pub label: &'static str,
    pub checks: u8,
    pub required: u8,
    pub bytes_per_second: u64,
    pub note: &'static str,
}
impl Score {
    pub fn ready(&self) -> bool {
        self.checks == self.required && self.bytes_per_second > 0
    }
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub route: &'static str,
    pub node_version: String,
    pub pnpm_version: String,
    pub node_baseline: bool,
    pub pnpm_baseline: bool,
    pub node: Vec<Score>,
    pub pnpm: Vec<Score>,
    pub github: bool,
    pub github_file: bool,
}
impl Comparison {
    pub fn recommendation(&self) -> Sources {
        let best = |scores: &[Score]| {
            scores
                .iter()
                .find(|s| s.ready())
                .map(|s| s.source.to_owned())
        };
        Sources {
            docker: None,
            fnm: None,
            ohmyzsh: None,
            node: best(&self.node),
            pnpm: best(&self.pnpm),
        }
    }
    pub fn summary(&self) -> String {
        let mut out = format!(
            "{}    GitHub API {}   发布文件 {}\n",
            self.route,
            if self.github { "可达" } else { "未证实" },
            if self.github_file && !self.github {
                "仅证实随包版"
            } else if self.github_file {
                "可达"
            } else {
                "未证实"
            }
        );
        for (label, v, base, scores) in [
            (
                "Node.js",
                &self.node_version,
                self.node_baseline,
                &self.node,
            ),
            ("pnpm", &self.pnpm_version, self.pnpm_baseline, &self.pnpm),
        ] {
            out.push_str(&format!(
                "\n{label} {v}  {}\n",
                if base {
                    "随包基线，未确认最新"
                } else {
                    "官方版本"
                }
            ));
            for (n, s) in scores.iter().enumerate() {
                let rate = if !s.ready() {
                    "—".into()
                } else if s.bytes_per_second >= 1048576 {
                    format!("{:.2} MiB/s", s.bytes_per_second as f64 / 1048576.)
                } else {
                    format!("{:.1} KiB/s", s.bytes_per_second as f64 / 1024.)
                };
                out.push_str(&format!(
                    "{}   {}/{}   {}   {}{}\n",
                    s.label,
                    s.checks,
                    s.required,
                    rate,
                    s.note,
                    if n == 0 && s.ready() {
                        " · 推荐"
                    } else {
                        ""
                    }
                ));
            }
        }
        out
    }
}
pub const TARGET_CHANGED: Failure = Failure::new(
    "network",
    "network.target-changed",
    "测试对象已停止、身份变化或不可访问，请重新选择运行中的实例。",
);

#[cfg(windows)]
const GUEST_UNAVAILABLE: Failure = Failure::new(
    "network",
    "network.guest-unavailable",
    "实例测速失败，请检查 curl、代理和网络连接。",
);

/// Test the selected live registration only. No installation receipt or
/// particular distribution is required to run curl as its default user.
pub fn selectable(i: &Instance) -> bool {
    i.running
        && matches!(i.kind, Kind::Managed | Kind::Restored | Kind::External)
        && !wslctl_engine::protected_instance(&i.name)
}

pub fn same_target(current: &Instance, expected: &Instance) -> bool {
    selectable(current)
        && current.id == expected.id
        && current.name == expected.name
        && current.version == expected.version
        && current.location == expected.location
        && current.kind == expected.kind
}

pub fn targets() -> Result<Vec<Instance>> {
    #[cfg(windows)]
    {
        crate::host::wizard::platform::gate()?;
        Ok(order(crate::host::manager::network_targets()?))
    }
    #[cfg(not(windows))]
    Ok(Vec::new())
}

#[cfg(any(test, windows))]
fn order(mut items: Vec<Instance>) -> Vec<Instance> {
    items.sort_by_cached_key(|i| (!i.running, !selectable(i), i.name.to_lowercase()));
    items
}

fn select(items: &[Instance], name: &str) -> Result<Instance> {
    let mut matched = items.iter().filter(|i| i.name == name);
    let item = matched
        .next()
        .filter(|i| selectable(i))
        .ok_or(TARGET_CHANGED)?;
    if matched.next().is_some() {
        return Err(TARGET_CHANGED);
    }
    Ok(item.clone())
}

#[cfg(any(test, windows))]
fn verify(items: &[Instance], expected: &Instance) -> Result<()> {
    let current = select(items, &expected.name)?;
    if same_target(&current, expected) {
        Ok(())
    } else {
        Err(TARGET_CHANGED)
    }
}

#[cfg(any(windows, test))]
struct Sampler<'a> {
    #[cfg(windows)]
    settings: &'a Settings,
    cancelled: &'a AtomicBool,
    deadline: std::time::Instant,
    guest: Option<(&'a Instance, Option<String>)>,
}

#[cfg(any(windows, test))]
impl<'a> Sampler<'a> {
    #[cfg(windows)]
    fn new(
        settings: &'a Settings,
        target: Option<&'a Instance>,
        cancelled: &'a AtomicBool,
    ) -> Result<Self> {
        let guest = if let Some(i) = target {
            let _lock = crate::nat::probe_lock()?;
            verify(&targets()?, i)?;
            Some((i, settings.for_guest(&i.id)?))
        } else {
            None
        };
        Ok(Self {
            settings,
            guest,
            cancelled,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(120),
        })
    }
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || std::time::Instant::now() >= self.deadline
    }
    fn check(&self) -> Result<()> {
        if std::time::Instant::now() >= self.deadline {
            return Err(UNAVAILABLE);
        }
        self.check_target()
    }
    fn check_target(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(UNAVAILABLE);
        }
        if let Some((i, _)) = &self.guest {
            verify(&targets()?, i)?;
        }
        Ok(())
    }
    #[cfg(windows)]
    fn get(&self, url: &str, archive: bool, token: Option<&str>) -> Option<Vec<u8>> {
        // A route edit cancels outstanding comparisons. Check the selected
        // registration again before each invocation, never falling back to Windows.
        // Keep wslctl from stopping the selected instance between the
        // snapshot and curl. Release the lock between independent samples.
        let _lock = if self.guest.is_some() {
            crate::nat::probe_lock().ok()?
        } else {
            None
        };
        self.check().ok()?;
        if let Some((i, proxy)) = &self.guest {
            crate::host::guest_sample(&i.id, proxy.as_deref(), url, archive, token, || {
                self.stopped()
            })
        } else {
            wslctl_download::https::registry_sample_until(
                self.settings,
                url,
                archive,
                token,
                || self.stopped(),
            )
            .ok()
        }
    }
}

pub fn compare(settings: &Settings, distro: Option<&str>) -> Result<Comparison> {
    let target = distro.map(|name| select(&targets()?, name)).transpose()?;
    compare_at(settings, target.as_ref(), &AtomicBool::new(false))
}

pub fn compare_at(
    settings: &Settings,
    target: Option<&Instance>,
    cancelled: &AtomicBool,
) -> Result<Comparison> {
    settings.validate()?;
    if cancelled.load(Ordering::Relaxed) {
        return Err(UNAVAILABLE);
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Err(Failure::new(
            "host",
            "windows.unsupported",
            "镜像检测仅适用于 Windows x64",
        ))
    }
    #[cfg(windows)]
    {
        let sampler = Sampler::new(settings, target, cancelled)?;
        let result = run(
            if target.is_some() {
                "WSL 实测"
            } else {
                "Windows 预检"
            },
            &|url, archive| sampler.get(url, archive, None),
        )?;
        sampler.check()?;
        if target.is_some()
            && !result.github
            && !result.github_file
            && result
                .node
                .iter()
                .chain(&result.pnpm)
                .all(|s| s.checks == 0)
        {
            return Err(GUEST_UNAVAILABLE);
        }
        Ok(result)
    }
}
#[cfg(any(windows, test))]
type Read<'a> = dyn Fn(&str, bool) -> Option<Vec<u8>> + Sync + 'a;
#[cfg(any(windows, test))]
fn run(route: &'static str, get: &Read<'_>) -> Result<Comparison> {
    let c = wslctl_catalog::Catalog::embedded().map_err(|_| UNAVAILABLE)?;
    let f = c
        .base
        .items
        .iter()
        .find(|v| v.id == "fnm")
        .ok_or(UNAVAILABLE)?;
    let read = |url: &str| serde_json::from_slice::<Value>(&metadata(get, url)?).ok();
    let candidate = read("https://nodejs.org/dist/index.json").and_then(|j| {
        j.as_array()?
            .iter()
            .filter(|v| linux_lts(v))
            .filter_map(|v| stable(v["version"].as_str()?.strip_prefix('v')?))
            .max()
    });
    let live = candidate.and_then(|v| {
        let sha = node_hash(get, "https://nodejs.org/dist", &v)?;
        Some((v.to_string(), sha))
    });
    let node_baseline = live.is_none();
    let (node_version, node_sha) = live.unwrap_or_else(|| {
        (
            f.versions["node"].clone(),
            f.sha256.get("node").cloned().unwrap_or_default(),
        )
    });
    let live = pnpm_release(&read, &node_version);
    let pnpm_baseline = live.is_none();
    let (pnpm_version, app, platform) = live.unwrap_or_else(|| {
        (
            f.versions["pnpm"].clone(),
            f.integrity.get("pnpm").cloned().unwrap_or_default(),
            f.integrity.get("pnpm-linux-x64").cloned(),
        )
    });
    let evaluate = |i: usize| {
        let key = MIRRORS[i];
        let roots = Sources {
            docker: None,
            fnm: None,
            ohmyzsh: None,
            node: Some(key.into()),
            pnpm: Some(PNPM_MIRRORS[i].into()),
        };
        let mut node = Score {
            source: key,
            label: LABELS[i],
            checks: 0,
            required: 3,
            bytes_per_second: 0,
            note: "版本缺失或超时",
        };
        let mut pnpm = Score {
            source: PNPM_MIRRORS[i],
            label: PNPM_LABELS[i],
            required: if platform.is_some() { 4 } else { 2 },
            ..node.clone()
        };
        let root = roots.node_url();
        if read(&format!("{root}/index.json")).and_then(|j| {
            Some(
                j.as_array()?
                    .iter()
                    .any(|r| r["version"] == format!("v{node_version}") && linux_lts(r)),
            )
        }) == Some(true)
        {
            node.checks += 1;
            node.note = "校验清单不匹配或不可用";
            if node_hash(get, root, &node_version).as_ref() == Some(&node_sha) {
                node.checks += 1;
                measure(
                    get,
                    &mut node,
                    &format!("{root}/v{node_version}/node-v{node_version}-linux-x64.tar.gz"),
                );
            }
        }
        let root = roots.pnpm_url();
        for (name, file, hash) in [
            ("pnpm", "pnpm", Some(&app)),
            (
                "@pnpm%2fexe.linux-x64",
                "@pnpm/exe.linux-x64",
                platform.as_ref(),
            ),
        ] {
            let Some(hash) = hash else { continue };
            let native = file != "pnpm";
            let Some(p) = read(&format!("{root}/{name}/{pnpm_version}")) else {
                pnpm.note = if native {
                    "缺少 Linux x64 平台包或超时"
                } else {
                    "缺少目标包或超时"
                };
                break;
            };
            if !package_matches(
                &p,
                file,
                &pnpm_version,
                &node_version,
                platform.is_some(),
                i == 0,
            ) || integrity(&p).as_ref() != Some(hash)
            {
                pnpm.note = "版本或校验信息不符";
                break;
            }
            pnpm.checks += 1;
            let leaf = file.rsplit('/').next().unwrap_or(file);
            let file_url = format!("{root}/{file}/-/{leaf}-{pnpm_version}.tgz");
            if !measure(get, &mut pnpm, &file_url) {
                if native {
                    pnpm.note = "Linux x64 平台文件不可读";
                }
                break;
            }
        }
        (node, pnpm)
    };
    let (mut node, mut pnpm): (Vec<_>, Vec<_>) = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..MIRRORS.len())
            .map(|i| scope.spawn(move || evaluate(i)))
            .collect();
        jobs.into_iter().filter_map(|h| h.join().ok()).unzip()
    });
    rank(&mut node);
    rank(&mut pnpm);
    let github_asset = read("https://api.github.com/repos/Schniz/fnm/releases/latest")
        .and_then(|v| fnm_release(&v));
    let github = github_asset.is_some();
    let file = github_asset.unwrap_or_else(|| {
        format!(
            "https://github.com/Schniz/fnm/releases/download/v{}/fnm-linux.zip",
            f.versions["fnm"]
        )
    });
    let github_file =
        get(&file, true).is_some_and(|d| d.len() >= 1024 && d.starts_with(b"PK\x03\x04"));
    Ok(Comparison {
        node,
        pnpm,
        route,
        node_version,
        pnpm_version,
        node_baseline,
        pnpm_baseline,
        github,
        github_file,
    })
}
#[cfg(any(windows, test))]
fn metadata(get: &Read<'_>, url: &str) -> Option<Vec<u8>> {
    get(url, false).filter(|bytes| !bytes.is_empty() && bytes.len() <= 4 << 20)
}
#[cfg(any(windows, test))]
fn stable(s: &str) -> Option<semver::Version> {
    semver::Version::parse(s).ok().filter(|v| {
        v.pre.is_empty() && v.build.is_empty() && v.major > 0 && s.len() <= 32 && v.to_string() == s
    })
}
#[cfg(any(windows, test))]
fn linux_lts(v: &Value) -> bool {
    v["lts"].as_str().is_some_and(|s| !s.is_empty())
        && v["files"]
            .as_array()
            .is_some_and(|files| files.iter().any(|f| f == "linux-x64"))
}

#[cfg(any(windows, test))]
fn fnm_release(v: &Value) -> Option<String> {
    if v["draft"] != false || v["prerelease"] != false {
        return None;
    }
    let version = stable(v["tag_name"].as_str()?.strip_prefix('v')?)?;
    let expected =
        format!("https://github.com/Schniz/fnm/releases/download/v{version}/fnm-linux.zip");
    let mut matching = v["assets"]
        .as_array()?
        .iter()
        .filter(|a| a["name"] == "fnm-linux.zip");
    let asset = matching.next()?;
    let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    (matching.next().is_none()
        && asset["browser_download_url"] == expected
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && (1..=67_108_864).contains(&asset["size"].as_u64()?))
    .then_some(expected)
}

#[cfg(any(windows, test))]
fn compatible(v: &Value, node: &str) -> bool {
    let Some(node) = stable(node) else {
        return false;
    };
    v["engines"]["node"].as_str().is_some_and(|s| {
        s.split("||").any(|rule| {
            semver::VersionReq::parse(&rule.split_ascii_whitespace().collect::<Vec<_>>().join(", "))
                .is_ok_and(|req| req.matches(&node))
        })
    })
}

#[cfg(any(windows, test))]
fn package_matches(
    doc: &Value,
    file: &str,
    version: &str,
    node: &str,
    platform: bool,
    official: bool,
) -> bool {
    let leaf = file.rsplit('/').next().unwrap_or(file);
    if doc["name"] != file
        || doc["version"] != version
        || doc["dependencies"]
            .as_object()
            .is_some_and(|d| !d.is_empty())
        || (official
            && doc["dist"]["tarball"]
                != format!("https://registry.npmjs.org/{file}/-/{leaf}-{version}.tgz"))
    {
        return false;
    }
    if file == "pnpm" {
        compatible(doc, node)
            && (!platform || doc["optionalDependencies"]["@pnpm/exe.linux-x64"] == version)
    } else {
        doc["os"] == serde_json::json!(["linux"])
            && doc["cpu"] == serde_json::json!(["x64"])
            && doc["libc"] == serde_json::json!(["glibc"])
    }
}

// Follow the same stable-tag and platform rules as the guest downloader.
#[cfg(any(windows, test))]
fn pnpm_release(
    read: &impl Fn(&str) -> Option<Value>,
    node: &str,
) -> Option<(String, String, Option<String>)> {
    let mut package = read("https://registry.npmjs.org/pnpm/latest")?;
    let current = stable(package["version"].as_str()?)?;
    if !compatible(&package, node) {
        let tags = read("https://registry.npmjs.org/-/package/pnpm/dist-tags")?;
        let mut candidates: Vec<_> = tags
            .as_object()?
            .iter()
            .filter_map(|(key, val)| {
                let ver = stable(val.as_str()?)?;
                (ver < current && ver.major >= 8 && key == &format!("latest-{}", ver.major))
                    .then_some(ver)
            })
            .collect();
        candidates.sort_unstable();
        for candidate in candidates.into_iter().rev().take(8) {
            let older = read(&format!("https://registry.npmjs.org/pnpm/{candidate}"))?;
            if older["version"] != candidate.to_string() {
                return None;
            }
            if compatible(&older, node) {
                package = older;
                break;
            }
        }
    }
    let version = package["version"].as_str()?;
    let native = stable(version)?.major >= 12;
    if !package_matches(&package, "pnpm", version, node, native, true) {
        return None;
    }
    let app = integrity(&package)?;
    let platform = if native {
        let doc = read(&format!(
            "https://registry.npmjs.org/@pnpm%2fexe.linux-x64/{version}"
        ))?;
        if !package_matches(&doc, "@pnpm/exe.linux-x64", version, node, true, true) {
            return None;
        }
        Some(integrity(&doc)?)
    } else {
        None
    };
    Some((version.to_owned(), app, platform))
}

#[cfg(any(windows, test))]
fn integrity(v: &Value) -> Option<String> {
    use base64::Engine;
    let h = v["dist"]["integrity"].as_str()?;
    (base64::engine::general_purpose::STANDARD
        .decode(h.strip_prefix("sha512-")?)
        .ok()?
        .len()
        == 64)
        .then(|| h.to_owned())
}
#[cfg(any(windows, test))]
fn node_hash(get: &Read<'_>, root: &str, ver: &impl std::fmt::Display) -> Option<String> {
    let bytes = metadata(get, &format!("{root}/v{ver}/SHASUMS256.txt"))?;
    let mut matches = std::str::from_utf8(&bytes).ok()?.lines().filter_map(|l| {
        let mut parts = l.split_ascii_whitespace();
        let hash = parts.next()?;
        let path = parts.next()?;
        (path == format!("node-v{ver}-linux-x64.tar.gz")
            && parts.next().is_none()
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
    });
    let value = matches.next()?;
    matches.next().is_none().then_some(value)
}
#[cfg(any(windows, test))]
fn measure(get: &Read<'_>, score: &mut Score, url: &str) -> bool {
    let now = std::time::Instant::now();
    score.note = "无法读取目标文件";
    let Some(sample) = get(url, true).filter(|s| {
        (1024..=524288).contains(&s.len()) && s.starts_with(&[0x1f, 0x8b, 0x08]) && s[3] & 0xe0 == 0
    }) else {
        return false;
    };
    let speed = (sample.len() as f64 / now.elapsed().as_secs_f64().max(0.001)) as u64;
    score.checks += 1;
    score.bytes_per_second = if score.bytes_per_second == 0 {
        speed
    } else {
        speed.min(score.bytes_per_second)
    };
    score.note = "目标资源可读";
    true
}
#[cfg(any(windows, test))]
fn rank(scores: &mut [Score]) {
    use std::cmp::Reverse;
    scores.sort_by_key(|s| {
        Reverse((
            s.ready(),
            s.checks,
            s.bytes_per_second,
            s.source == "official",
        ))
    });
    // Prefer the official source when its measured rate is within five
    // percent of the fastest complete sample. Keep ordering deterministic.
    if let Some(best) = scores.first().filter(|s| s.ready())
        && let Some(pos) = scores.iter().position(|s| {
            s.ready()
                && s.source == "official"
                && u128::from(s.bytes_per_second) * 100 >= u128::from(best.bytes_per_second) * 95
        })
    {
        scores[..=pos].rotate_right(1);
        if pos > 0 {
            scores[0].note = "速度接近，优先官方";
        }
    }
}
#[test]
fn offline_and_invalid_responses_never_win() {
    let r = run("fixture", &|_, _| Some(b"<html>login".to_vec())).unwrap();
    assert!(r.node_baseline && r.pnpm_baseline);
    assert!(r.recommendation().is_empty());
    assert!(stable("1.2.3-rc.4").is_none());
    assert!(integrity(&json!({"dist":{"integrity":"wrong"}})).is_none());
}
#[test]
fn complete_artifacts_outrank_incomplete_fast_mirrors() {
    let mut r = run("fixture", &|_, _| None).unwrap();
    r.node[2].checks = 3;
    r.node[2].bytes_per_second = 1000;
    r.node[1].bytes_per_second = 999999;
    rank(&mut r.node);
    assert_eq!(r.recommendation().node.as_deref(), Some("tencent"));
}

#[cfg(test)]
mod fixtures {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    fn metadata(file: &str, ver: &str) -> Value {
        let leaf = file.rsplit('/').next().unwrap();
        let hash = STANDARD.encode([if file == "pnpm" { 7 } else { 19 }; 64]);
        json!({
            "name":file,"version":ver,"os":["linux"],"cpu":["x64"],"libc":["glibc"],
            "optionalDependencies":{"@pnpm/exe.linux-x64":ver},
            "engines":{"node":">=18"},
            "dist":{"tarball":format!("https://registry.npmjs.org/{file}/-/{leaf}-{ver}.tgz"),"integrity":format!("sha512-{hash}")}
        })
    }
    fn fixture(url: &str, archive: bool) -> Option<Vec<u8>> {
        if archive {
            if url == "https://github.com/Schniz/fnm/releases/download/v1.40.0/fnm-linux.zip" {
                let mut zip = vec![0; 1024];
                zip[..4].copy_from_slice(b"PK\x03\x04");
                return Some(zip);
            }
            if !url.ends_with(".tgz") && !url.ends_with("-linux-x64.tar.gz") {
                return None;
            }
            let mut sample = vec![0; 4096];
            sample[..3].copy_from_slice(&[31, 139, 8]);
            return Some(sample);
        }
        let doc = if url.ends_with("/index.json") {
            json!([
                {"version":"v28.0.0","lts":false,"files":["linux-x64"]},
                {"version":"v27.1.0","lts":"","files":["linux-x64"]},
                {"version":"v26.1.0","lts":"LTS","files":["linux-x64"]}])
        } else if url.ends_with("/v26.1.0/SHASUMS256.txt") {
            return Some(
                format!("{}  node-v26.1.0-linux-x64.tar.gz\n", "a".repeat(64)).into_bytes(),
            );
        } else if url.ends_with("/pnpm/latest") || url.ends_with("/pnpm/12.0.2") {
            metadata("pnpm", "12.0.2")
        } else if url.ends_with("/@pnpm%2fexe.linux-x64/12.0.2") {
            metadata("@pnpm/exe.linux-x64", "12.0.2")
        } else if url.ends_with("/releases/latest") {
            json!({"tag_name":"v1.40.0","draft":false,"prerelease":false,"assets":[{
                "name":"fnm-linux.zip","size":2048,"digest":format!("sha256:{}","a".repeat(64)),
                "browser_download_url":"https://github.com/Schniz/fnm/releases/download/v1.40.0/fnm-linux.zip"}]})
        } else {
            return None;
        };
        serde_json::to_vec(&doc).ok()
    }

    #[test]
    fn complete_samples_rank_by_rate_with_official_tie_preference() {
        let mut r = run("fixture", &fixture).unwrap();
        assert!(r.github && r.github_file);
        assert!(!r.node_baseline && !r.pnpm_baseline);
        assert_eq!(r.node_version, "26.1.0");
        assert_eq!(r.pnpm_version, "12.0.2");
        assert_eq!((r.node.len(), r.pnpm.len()), (6, 6));
        assert!(r.node.iter().chain(&r.pnpm).all(Score::ready));
        for s in &mut r.node {
            s.bytes_per_second = match s.source {
                "official" => 950,
                "tencent" => 1000,
                _ => 400,
            };
        }
        for s in &mut r.pnpm {
            s.bytes_per_second = match s.source {
                "official" => 949,
                "tencent" => 1000,
                _ => 400,
            };
        }
        rank(&mut r.node);
        rank(&mut r.pnpm);
        assert_eq!(r.recommendation().node.as_deref(), Some("official"));
        assert_eq!(r.recommendation().pnpm.as_deref(), Some("tencent"));
    }

    #[test]
    fn invalid_release_cannot_redirect_the_probe_or_claim_the_latest_archive() {
        let r = run("fixture", &|url, archive| {
            if url.ends_with("/releases/latest") {
                let mut release: Value = serde_json::from_slice(&fixture(url, archive)?).ok()?;
                release["assets"][0]["browser_download_url"] =
                    json!("https://example.invalid/file");
                return serde_json::to_vec(&release).ok();
            }
            assert!(!url.contains("example.invalid"));
            if url.ends_with("/fnm-linux.zip") {
                return fixture(
                    "https://github.com/Schniz/fnm/releases/download/v1.40.0/fnm-linux.zip",
                    archive,
                );
            }
            fixture(url, archive)
        })
        .unwrap();
        assert!(!r.github && r.github_file);
        assert!(r.summary().contains("仅证实随包版"));
    }

    #[test]
    fn missing_native_metadata_invalid_payload_and_wrong_architecture_do_not_win() {
        let r = run("fixture", &|url, archive| {
            if url.contains("@pnpm") {
                if url.starts_with("https://registry.npmmirror.com/") {
                    return None;
                }
                if url.starts_with("https://mirrors.tencent.com/") {
                    let mut bad = metadata("@pnpm/exe.linux-x64", "12.0.2");
                    bad["cpu"] = json!(["arm64"]);
                    return serde_json::to_vec(&bad).ok();
                }
                if archive {
                    return Some(b"<html>Error</html>".repeat(100));
                }
            }
            fixture(url, archive)
        })
        .unwrap();
        assert_eq!(r.pnpm.len(), 6);
        assert!(r.recommendation().pnpm.is_none());
        assert!(r.pnpm.iter().all(|s| s.required == 4 && !s.ready()));
        assert_eq!(r.pnpm[0].checks, 3);
        assert!(r.pnpm.iter().any(|s| s.checks == 2));
        assert!(r.recommendation().node.is_some());
    }

    #[test]
    fn no_partial_download_or_duplicate_node_digest_counts_as_a_valid_sample() {
        let r = run("fixture", &|url, archive| {
            let mut data = fixture(url, archive)?;
            if url.ends_with("/SHASUMS256.txt") && url.contains("npmmirror.com") {
                data.extend_from_within(..)
            }
            if url.ends_with("tar.gz") {
                data.truncate(512);
            }
            Some(data)
        })
        .unwrap();
        assert!(r.recommendation().node.is_none());
        assert_eq!(
            r.node
                .iter()
                .find(|s| s.source == "npmmirror")
                .unwrap()
                .checks,
            1
        );
    }

    #[test]
    fn incompatible_latest_pnpm_uses_latest_compatible_stable_tag() {
        let r = pnpm_release(
            &|url| {
                if url.ends_with("/pnpm/latest") {
                    let mut pkg = metadata("pnpm", "12.0.2");
                    pkg["engines"]["node"] = json!(">=28");
                    Some(pkg)
                } else if url.ends_with("/dist-tags") {
                    Some(json!({"next-12":"12.0.1","latest-11":"11.24.0","latest-10":"10.3.1"}))
                } else if url.ends_with("/pnpm/11.24.0") {
                    Some(metadata("pnpm", "11.24.0"))
                } else {
                    None
                }
            },
            "26.1.0",
        )
        .unwrap();
        assert_eq!(r.0, "11.24.0");
        assert!(r.2.is_none());
    }
}

/// Test just one selection from the draft. No ranking or changes to installed software.
pub fn sample(
    settings: &Settings,
    item: &str,
    target: Option<&Instance>,
    cancelled: &std::sync::Arc<AtomicBool>,
) -> Result<String> {
    settings.validate()?;
    if cancelled.load(Ordering::Relaxed) {
        return Err(UNAVAILABLE);
    }
    #[cfg(not(windows))]
    {
        let _ = (item, target);
        Err(UNAVAILABLE)
    }
    #[cfg(windows)]
    {
        use crate::network::ProbeGuard;
        use std::time::{Duration, Instant};
        // WSL inventory uses several wsl.exe commands. Include all of them in
        // the same time budget and leave time to recheck the guest's identity.
        let deadline = Instant::now() + Duration::from_secs(30);
        let transfer_end = if target.is_some() {
            deadline - Duration::from_secs(3)
        } else {
            deadline
        };
        let transfer = ProbeGuard::until(cancelled, transfer_end);
        let mut sampler = transfer.run(|| Sampler::new(settings, target, cancelled))?;
        sampler.deadline = transfer_end;
        let result = sample_with(settings, item, &|url, archive, token| {
            transfer
                .run(|| sampler.get(url, archive, token))
                .filter(|_| !sampler.stopped())
        });
        // A slow registry must not invalidate samples completed before the
        // shared deadline. Cancellation or a changed registration still does.
        ProbeGuard::until(cancelled, deadline).run(|| sampler.check_target())?;
        result.map_err(|e| {
            if target.is_some() {
                GUEST_UNAVAILABLE
            } else {
                e
            }
        })
    }
}

#[cfg(any(test, windows))]
type RegistryRead<'a> = dyn Fn(&str, bool, Option<&str>) -> Option<Vec<u8>> + Sync + 'a;

#[cfg(any(test, windows))]
fn sample_with(settings: &Settings, item: &str, get: &RegistryRead<'_>) -> Result<String> {
    if item != "docker-test" {
        return row_speed(settings, item, &|url, archive| get(url, archive, None));
    }
    let catalog = wslctl_catalog::Catalog::embedded().map_err(|_| UNAVAILABLE)?;
    let digest = &catalog
        .base
        .items
        .iter()
        .find(|i| i.id == "docker")
        .ok_or(UNAVAILABLE)?
        .sha256["gitea"];
    registry_speeds(settings.sources.docker_mirrors(), &|root| {
        registry_speed(root, digest, get)
    })
}

#[cfg(any(test, windows))]
const DOCKER_HUB: &str = "https://registry-1.docker.io";

#[cfg(any(test, windows))]
fn registry_speeds(
    roots: &[&str],
    measure: &(impl Fn(&str) -> Result<f64> + Sync),
) -> Result<String> {
    // A missing mirror list means Docker Hub. Keep old single-mirror tasks
    // pinned to their own site, including when that site cannot be reached.
    if roots.len() <= 1 {
        let root = roots.first().copied().unwrap_or(DOCKER_HUB);
        return measure(root).map(format_speed);
    }
    std::thread::scope(|scope| {
        let probes: Vec<_> = roots
            .iter()
            .map(|root| scope.spawn(move || measure(root)))
            .collect();
        let mut count = 0;
        let mut fastest = 0.0_f64;
        for probe in probes {
            if let Ok(Ok(speed)) = probe.join() {
                count += 1;
                fastest = fastest.max(speed);
            }
        }
        if count == 0 {
            return Err(UNAVAILABLE);
        }
        Ok(format!(
            "{count}/{} · {}",
            roots.len(),
            format_speed(fastest)
        ))
    })
}

#[cfg(any(test, windows))]
fn registry_speed(root: &str, digest: &str, get: &RegistryRead<'_>) -> Result<f64> {
    use sha2::{Digest, Sha256};
    // Use fixed anonymous pull challenges for the supported registries only.
    // Never follow a realm supplied by an untrusted registry or a guest.
    let auth = match root {
        DOCKER_HUB => Some(
            "https://auth.docker.io/token?service=registry.docker.io&scope=repository:gitea/gitea:pull",
        ),
        "https://docker.m.daocloud.io" => Some(
            "https://m.daocloud.io/auth/token?service=docker.m.daocloud.io&scope=repository:gitea/gitea:pull",
        ),
        "https://docker.1ms.run" => Some(
            "https://docker.1ms.run/openapi/v1/auth/token?service=docker.1ms.run&scope=repository:gitea/gitea:pull",
        ),
        _ => None,
    };
    let token = if let Some(url) = auth {
        let body = get(url, false, None).ok_or(UNAVAILABLE)?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| UNAVAILABLE)?;
        Some(
            v["token"]
                .as_str()
                .or_else(|| v["access_token"].as_str())
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 16384
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=,".contains(&b))
                })
                .ok_or(UNAVAILABLE)?
                .to_owned(),
        )
    } else {
        None
    };
    let fetch = |url: &str, archive| get(url, archive, token.as_deref());
    let manifest = fetch(
        &format!("{root}/v2/gitea/gitea/manifests/sha256:{digest}"),
        false,
    )
    .ok_or(UNAVAILABLE)?;
    if format!("{:x}", Sha256::digest(&manifest)) != digest {
        return Err(UNAVAILABLE);
    }
    let manifest: Value = serde_json::from_slice(&manifest).map_err(|_| UNAVAILABLE)?;
    let layer = manifest["layers"]
        .as_array()
        .and_then(|layers| {
            layers.iter().find(|l| {
                l["size"].as_u64().unwrap_or(0) > 524288
                    && l["mediaType"].as_str().is_some_and(|s| s.ends_with("gzip"))
            })
        })
        .ok_or(UNAVAILABLE)?;
    let hash = layer["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(UNAVAILABLE)?;
    transfer_speed(
        &format!("{root}/v2/gitea/gitea/blobs/sha256:{hash}"),
        b"\x1f\x8b\x08",
        &fetch,
    )
}

#[cfg(any(test, windows))]
fn row_speed(settings: &Settings, item: &str, get: &Read<'_>) -> Result<String> {
    let sources = &settings.sources;
    let catalog = wslctl_catalog::Catalog::embedded().map_err(|_| UNAVAILABLE)?;
    let versions = &catalog
        .base
        .items
        .iter()
        .find(|i| i.id == "fnm")
        .ok_or(UNAVAILABLE)?
        .versions;
    let (url, signature): (String, &[u8]) = match item {
        "apt-test" => {
            let root = settings.apt().hosts().ok_or(UNAVAILABLE)?.0;
            (
                format!("https://{root}/debian/dists/stable/main/binary-amd64/Packages.xz"),
                b"\xfd7zXZ\0",
            )
        }
        "fnm-test" if sources.fnm.as_deref() != Some("builtin") => (
            format!(
                "https://github.com/Schniz/fnm/releases/download/v{}/fnm-linux.zip",
                versions["fnm"]
            ),
            b"PK\x03\x04",
        ),
        "ohmyzsh-test" if sources.ohmyzsh.as_deref() != Some("builtin") => (
            "https://codeload.github.com/ohmyzsh/ohmyzsh/tar.gz/refs/heads/master".into(),
            b"\x1f\x8b\x08",
        ),
        "node-test" if sources.node.as_deref() != Some("builtin") => {
            let v = &versions["node"];
            (
                format!("{}/v{v}/node-v{v}-linux-x64.tar.gz", sources.node_url()),
                b"\x1f\x8b\x08",
            )
        }
        "pnpm-test" if sources.pnpm.as_deref() != Some("builtin") => (
            format!(
                "{}/pnpm/-/pnpm-{}.tgz",
                sources.pnpm_url(),
                versions["pnpm"]
            ),
            b"\x1f\x8b\x08",
        ),
        _ => return Err(UNAVAILABLE),
    };
    transfer_speed(&url, signature, get).map(format_speed)
}

#[cfg(any(test, windows))]
fn transfer_speed(url: &str, signature: &[u8], get: &Read<'_>) -> Result<f64> {
    let start = std::time::Instant::now();
    let data = get(url, true)
        .filter(|d| (1024..=524288).contains(&d.len()) && d.starts_with(signature))
        .ok_or(UNAVAILABLE)?;
    Ok(data.len() as f64 / start.elapsed().as_secs_f64().max(0.001) / 1024.0)
}

#[cfg(any(test, windows))]
fn format_speed(speed: f64) -> String {
    if speed >= 1024.0 {
        format!("{:.2} MiB/s", speed / 1024.0)
    } else {
        format!("{speed:.1} KiB/s")
    }
}

#[test]
fn single_source_does_not_visit_alternates_or_time_a_login_page() {
    let mut prefs = Settings::default();
    prefs.sources.node = Some("npmmirror".into());
    let check = |url: &str, archive: bool| {
        assert!(archive && url.starts_with("https://npmmirror.com/mirrors/node/"));
        let mut sample = vec![0; 4096];
        sample[..3].copy_from_slice(&[31, 139, 8]);
        Some(sample)
    };
    assert!(
        row_speed(&prefs, "node-test", &check)
            .unwrap()
            .ends_with("iB/s")
    );
    assert!(row_speed(&prefs, "pnpm-test", &|_, _| Some(vec![65; 4096])).is_err());
    assert!(
        registry_speed(
            "https://docker.xuanyuan.me",
            "invalid",
            &|_, archive, token| {
                assert!(!archive && token.is_none());
                Some(vec![0; 4096])
            }
        )
        .is_err()
    );
    prefs.sources.fnm = Some("builtin".into());
    prefs.sources.ohmyzsh = Some("builtin".into());
    prefs.sources.node = Some("builtin".into());
    prefs.sources.pnpm = Some("builtin".into());
    for id in ["fnm-test", "ohmyzsh-test", "node-test", "pnpm-test"] {
        assert!(row_speed(&prefs, id, &|_, _| panic!()).is_err());
    }
}

#[test]
fn only_live_unchanged_registrations_can_be_tested() {
    let item = |name: &str, running, kind| Instance {
        id: name.into(),
        name: name.into(),
        location: format!(r"D:\{name}"),
        running,
        kind,
        version: 2,
        default: false,
    };
    let rows = order(vec![
        item("Debian", false, Kind::Managed),
        item("Docker", true, Kind::Protected),
        item("Work", true, Kind::External),
        item("Linked", true, Kind::Linked),
        item("Lab", true, Kind::Restored),
        item("Broken", true, Kind::Unknown),
    ]);
    assert_eq!(
        rows.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["Lab", "Work", "Broken", "Docker", "Linked", "Debian"]
    );
    assert!(rows[2..].iter().all(|i| select(&rows, &i.name).is_err()));
    let selected = select(&rows, "Work").unwrap();
    verify(&rows, &selected).unwrap();
    assert!(verify(&[], &selected).is_err());
    for replacement in [
        Instance {
            id: "replacement".into(),
            ..selected.clone()
        },
        Instance {
            version: 1,
            ..selected.clone()
        },
        Instance {
            running: false,
            ..selected.clone()
        },
        Instance {
            location: "D:\\new".into(),
            ..selected.clone()
        },
        Instance {
            kind: Kind::Protected,
            ..selected.clone()
        },
    ] {
        assert!(verify(&[replacement], &selected).is_err());
    }
}

#[test]
fn group_reports_the_fastest_completed_registry_without_reordering_or_falling_back() {
    use wslctl_engine::DOCKER_DOMESTIC_MIRRORS as roots;
    let measure = |root: &str| match root {
        "https://docker.m.daocloud.io" => Ok(620.0),
        "https://docker.1ms.run" => Ok(1024.0 * 8.25),
        "https://docker.xuanyuan.me" => Ok(1024.0),
        _ => panic!("unexpected registry"),
    };
    assert_eq!(
        registry_speeds(&roots, &measure).unwrap(),
        "3/3 · 8.25 MiB/s"
    );
    assert_eq!(
        registry_speeds(&roots, &|root| {
            if root == roots[1] {
                Err(UNAVAILABLE)
            } else {
                measure(root)
            }
        })
        .unwrap(),
        "2/3 · 1.00 MiB/s"
    );
    assert!(registry_speeds(&roots, &|_| Err(UNAVAILABLE)).is_err());
    assert_eq!(
        registry_speeds(&roots[..1], &measure).unwrap(),
        "620.0 KiB/s"
    );
    assert_eq!(
        registry_speeds(&[], &|root| {
            assert_eq!(root, DOCKER_HUB);
            Ok(42.0)
        })
        .unwrap(),
        "42.0 KiB/s"
    );
}

#[test]
fn timeout_keeps_completed_samples_but_cancellation_invalidates_every_result() {
    let cancelled = AtomicBool::new(false);
    let sampler = Sampler {
        #[cfg(windows)]
        settings: &Settings::default(),
        cancelled: &cancelled,
        deadline: std::time::Instant::now(),
        guest: None,
    };
    assert!(sampler.stopped());
    assert!(sampler.check().is_err());
    assert!(sampler.check_target().is_ok());
    cancelled.store(true, Ordering::Release);
    assert!(sampler.check_target().is_err());
}

#[test]
fn domestic_registries_only_receive_their_own_tokens_and_verified_layer_requests() {
    use sha2::{Digest, Sha256};
    let mut settings = Settings::default();
    settings.sources.docker = Some("domestic".into());
    let layer = "a".repeat(64);
    let manifest = serde_json::to_vec(&json!({
        "layers": [{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip",
                    "size": 1048576, "digest": format!("sha256:{layer}")}]
    }))
    .unwrap();
    let digest = format!("{:x}", Sha256::digest(&manifest));
    let get = |url: &str, archive: bool, token: Option<&str>| {
        if url.starts_with("https://m.daocloud.io/auth/token?") {
            assert!(token.is_none() && !archive);
            return Some(br#"{"token":"dao"}"#.to_vec());
        }
        if url.starts_with("https://docker.1ms.run/openapi/v1/auth/token?") {
            assert!(token.is_none() && !archive);
            return Some(br#"{"access_token":"one"}"#.to_vec());
        }
        let (root, path) = url.split_once("/v2/gitea/gitea/").unwrap();
        match root {
            "https://docker.m.daocloud.io" => assert_eq!(token, Some("dao")),
            "https://docker.1ms.run" => assert_eq!(token, Some("one")),
            "https://docker.xuanyuan.me" => assert!(token.is_none()),
            _ => panic!("unexpected registry"),
        }
        if !archive {
            assert_eq!(path, format!("manifests/sha256:{digest}"));
            return Some(manifest.clone());
        }
        assert_eq!(path, format!("blobs/sha256:{layer}"));
        let mut data = vec![0; 4096];
        data[..3].copy_from_slice(&[0x1f, 0x8b, 0x08]);
        Some(data)
    };
    let result = registry_speeds(settings.sources.docker_mirrors(), &|root| {
        registry_speed(root, &digest, &get)
    })
    .unwrap();
    assert!(result.starts_with("3/3 · "));
    assert!(sample_with(&settings, "docker-test", &|_, _, _| None).is_err());
}

#[test]
fn registry_authentication_and_samples_use_the_selected_transport() {
    let mut settings = Settings::default();
    let calls = std::sync::Mutex::new(Vec::new());
    let sample = |url: &str, archive: bool, token: Option<&str>| {
        assert!(!archive);
        calls.lock().unwrap().push(url.to_owned());
        if url.starts_with("https://auth.docker.io/") {
            assert!(token.is_none());
            return Some(br#"{"token":"abc.xyz-123="}"#.to_vec());
        }
        if url.starts_with("https://registry-1.docker.io/") {
            assert_eq!(token, Some("abc.xyz-123="));
        } else {
            if url.starts_with("https://m.daocloud.io/auth/token?") {
                assert!(token.is_none());
                return Some(br#"{"token":"abc.123,xyz"}"#.to_vec());
            }
            assert!(url.starts_with("https://docker.m.daocloud.io/"));
            assert_eq!(token, Some("abc.123,xyz"));
        }
        None
    };
    assert!(sample_with(&settings, "docker-test", &sample).is_err());
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert!(
        sample_with(&settings, "docker-test", &|url, _, _| {
            assert!(url.starts_with("https://auth.docker.io/"));
            Some(br#"{"token":"bad\nheader"}"#.to_vec())
        })
        .is_err()
    );
    settings.sources.docker = Some("daocloud".into());
    assert!(sample_with(&settings, "docker-test", &sample).is_err());
    assert_eq!(calls.lock().unwrap().len(), 4);
}
