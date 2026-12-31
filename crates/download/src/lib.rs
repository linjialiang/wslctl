//! Bounded HTTPS transfers. The caller independently verifies the MSI publisher.
use serde::Deserialize;
#[cfg(any(windows, test))]
use std::io::Write;
use thiserror::Error;
mod transfer;
pub use transfer::{Cause, Transfer};
pub const MAX_ATTEMPTS: u8 = 3;

#[derive(Debug, Error)]
pub enum Error {
    #[error("已停止下载")]
    Cancelled,
    #[error("下载失败或响应超过大小限制")]
    Transfer(Transfer),
    #[error("上游清单缺少可核实的 x64 正式版本或下载地址")]
    Metadata,
}
impl From<Transfer> for Error {
    fn from(issue: Transfer) -> Self {
        Self::Transfer(issue)
    }
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Msi {
    pub version: [u32; 3],
    pub url: String,
    pub size: u64,
    pub sha256: String,
}
/// Microsoft's official x64 asset metadata, pinned for offline selection.
/// https://api.github.com/repos/microsoft/WSL/releases/tags/3.0.5
pub fn bundled_msi() -> Msi {
    Msi {
        version: [3, 0, 5],
        url: "https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.x64.msi".into(),
        size: 367_788_032,
        sha256: "2313efc5873e3f8552f42e77f950fabd913c0289078fa89d2100f3421a525eaa".into(),
    }
}
pub fn msi_release(raw: &[u8]) -> Result<Msi> {
    let (version, url) = release(raw)?;
    let r: Release = serde_json::from_slice(raw).map_err(|_| Error::Metadata)?;
    let mut matching = r
        .assets
        .into_iter()
        .filter(|a| a.browser_download_url == url && url.ends_with(&format!("/{}", a.name)));
    let item = matching.next().ok_or(Error::Metadata)?;
    if matching.next().is_some() {
        return Err(Error::Metadata);
    }
    let digest = item
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Error::Metadata)?;
    let size = item
        .size
        .filter(|n| (1..=4u64 << 30).contains(n))
        .ok_or(Error::Metadata)?;
    Ok(Msi {
        version,
        url,
        size,
        sha256: digest.to_ascii_lowercase(),
    })
}
pub fn release(raw: &[u8]) -> Result<([u32; 3], String)> {
    let r: Release = serde_json::from_slice(raw).map_err(|_| Error::Metadata)?;
    let tag = r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name);
    let version: [u32; 3] = tag
        .split('.')
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| Error::Metadata)?
        .try_into()
        .map_err(|_| Error::Metadata)?;
    if r.prerelease || r.draft || tag != format!("{}.{}.{}", version[0], version[1], version[2]) {
        return Err(Error::Metadata);
    }
    for suffix in ["", ".0"] {
        let file = format!("wsl.{tag}{suffix}.x64.msi");
        let expected = format!(
            "https://github.com/microsoft/WSL/releases/download/{}/{file}",
            r.tag_name
        );
        if r.assets
            .iter()
            .any(|a| a.name == file && a.browser_download_url == expected)
        {
            return Ok((version, expected));
        }
    }
    Err(Error::Metadata)
}

/// Only the WSL release and Git discovery probes read a response body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Probe {
    Head,
    Release,
    GitUploadPack,
}

#[cfg(any(windows, test))]
const GIT_MIME: &str = "application/x-git-upload-pack-advertisement";
#[cfg(any(windows, test))]
const GIT_PREFIX: &[u8] = b"001e# service=git-upload-pack\n0000";

/// Smart HTTP v0 advertises the service in a pkt-line followed by a flush.
/// Read only this prefix, never a repository's ref names or pack contents.
#[cfg(any(windows, test))]
fn git_prefix(content_type: &str, prefix: &[u8]) -> Result<()> {
    if content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case(GIT_MIME)
        && prefix == GIT_PREFIX
    {
        Ok(())
    } else {
        Err(Error::Metadata)
    }
}

#[cfg(any(windows, test))]
fn write_chunk(out: &mut impl Write, received: &mut u64, chunk: &[u8]) -> Result<()> {
    let next = received.saturating_add(chunk.len() as u64);
    if next > 4 << 30 {
        return Err(Transfer::new(Cause::TooLarge).into());
    }
    out.write_all(chunk)
        .map_err(|e| Transfer::local(Cause::TempWrite, &e))?;
    *received = next;
    Ok(())
}
#[cfg(any(windows, test))]
fn nonempty(size: u64) -> Result<()> {
    if size == 0 {
        return Err(Transfer::new(Cause::Empty).into());
    }
    Ok(())
}

#[cfg(any(windows, test))]
async fn interruptible<T>(
    future: impl Future<Output = Result<T>>,
    mut stopped: impl FnMut() -> bool,
) -> Result<T> {
    let mut work = std::pin::pin!(future);
    loop {
        if stopped() {
            return Err(Error::Cancelled);
        }
        if let Ok(result) =
            tokio::time::timeout(std::time::Duration::from_millis(100), work.as_mut()).await
        {
            return result;
        }
    }
}

#[cfg(windows)]
pub mod https {
    use super::transfer::from_network;
    use super::*;
    use std::time::Duration;
    use tempfile::NamedTempFile;
    fn client(seconds: u64, proxy: Option<&str>) -> Result<reqwest::ClientBuilder> {
        let mut builder = reqwest::Client::builder().no_proxy();
        if let Some(url) = proxy {
            builder = builder.proxy(reqwest::Proxy::https(url).map_err(from_network)?);
        }
        Ok(builder
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(seconds))
            .user_agent(concat!("wslctl/", env!("CARGO_PKG_VERSION"))))
    }
    fn run<T>(future: impl Future<Output = Result<T>>, stopped: fn() -> bool) -> Result<T> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Transfer::new(Cause::Unknown))?;
        let result = runtime.block_on(interruptible(future, stopped));
        // A blocking DNS lookup may outlive the dropped request.
        runtime.shutdown_background();
        result
    }
    fn get<T>(
        proxy: Option<&str>,
        url: &str,
        seconds: u64,
        mut report: impl FnMut(u64, Option<Transfer>),
        stopped: fn() -> bool,
        mut consume: impl AsyncFnMut(reqwest::Response) -> Result<T>,
    ) -> Result<T> {
        run(
            async {
                let client = client(seconds, proxy)?.build().map_err(from_network)?;
                for attempt in 1..=MAX_ATTEMPTS {
                    if attempt > 1 {
                        tokio::time::sleep(Duration::from_secs(u64::from(attempt - 1))).await;
                    }
                    report(u64::from(attempt), None);
                    let result = match client.get(url).send().await {
                        Ok(response) if response.status() == reqwest::StatusCode::OK => {
                            consume(response).await
                        }
                        Ok(response) => Err(Transfer::http(response.status().as_u16()).into()),
                        Err(error) => Err(from_network(error)),
                    };
                    match result {
                        Err(Error::Transfer(mut issue)) => {
                            issue.attempt = attempt;
                            report(u64::from(attempt), Some(issue));
                            if !issue.retryable() || attempt == MAX_ATTEMPTS {
                                return Err(issue.into());
                            }
                        }
                        other => return other,
                    }
                }
                unreachable!("there is at least one download attempt")
            },
            stopped,
        )
    }
    async fn body(
        mut r: reqwest::Response,
        progress: fn(u64, Option<u64>),
        stopped: fn() -> bool,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let total = r.content_length().filter(|n| *n > 0);
        let mut last = 0;
        while let Some(chunk) = r.chunk().await.map_err(from_network)? {
            if stopped() {
                return Err(Error::Cancelled);
            }
            if bytes.len() + chunk.len() > 8 << 20 {
                return Err(Transfer::new(Cause::TooLarge).into());
            }
            bytes.extend_from_slice(&chunk);
            let n = bytes.len() as u64;
            if last == 0 || n - last >= 64 << 10 || total == Some(n) {
                progress(n, total);
                last = n;
            }
        }
        nonempty(bytes.len() as u64)?;
        if last != bytes.len() as u64 {
            progress(bytes.len() as u64, total);
        }
        Ok(bytes)
    }
    pub fn metadata(
        proxy: Option<&str>,
        url: &str,
        progress: fn(u64, Option<u64>),
        attempt: impl FnMut(u64, Option<Transfer>),
        stopped: fn() -> bool,
    ) -> Result<Vec<u8>> {
        get(proxy, url, 60, attempt, stopped, async |r| {
            body(r, progress, stopped).await
        })
    }
    async fn git_service(mut response: reqwest::Response) -> Result<Vec<u8>> {
        let mut prefix = Vec::with_capacity(GIT_PREFIX.len());
        while prefix.len() < GIT_PREFIX.len() {
            let Some(chunk) = response.chunk().await.map_err(from_network)? else {
                break;
            };
            let count = chunk.len().min(GIT_PREFIX.len() - prefix.len());
            prefix.extend_from_slice(&chunk[..count]);
        }
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        git_prefix(mime, &prefix)?;
        Ok(Vec::new())
    }

    /// Single read-only request with a total deadline and per-resource bounds.
    pub fn probe(proxy: Option<&str>, url: &str, kind: Probe) -> Result<Vec<u8>> {
        run(
            async {
                let mut builder = client(8, proxy)?.timeout(Duration::from_secs(10));
                if kind == Probe::GitUploadPack {
                    builder = builder.redirect(reqwest::redirect::Policy::none());
                }
                let client = builder.build().map_err(from_network)?;
                let request = match kind {
                    Probe::Release => client.get(url),
                    Probe::GitUploadPack => {
                        client.get(url).header(reqwest::header::ACCEPT, GIT_MIME)
                    }
                    Probe::Head => client.head(url),
                };
                let r = request.send().await.map_err(from_network)?;
                if r.status() != reqwest::StatusCode::OK {
                    return Err(Transfer::http(r.status().as_u16()).into());
                }
                match kind {
                    Probe::Release => body(r, |_, _| {}, || false).await,
                    Probe::GitUploadPack => git_service(r).await,
                    Probe::Head => Ok(vec![]),
                }
            },
            || false,
        )
    }
    /// Bound both time and data even if a server ignores the Range header.
    pub fn sample(proxy: Option<&str>, url: &str, archive: bool) -> Result<Vec<u8>> {
        registry_sample(proxy, url, archive, None)
    }
    /// Anonymous read-only pull token, only for the official pinned repository.
    pub fn registry_sample(
        proxy: Option<&str>,
        url: &str,
        archive: bool,
        token: Option<&str>,
    ) -> Result<Vec<u8>> {
        run(
            async {
                let client = client(6, proxy)?
                    .timeout(Duration::from_secs(10))
                    .build()
                    .map_err(from_network)?;
                let mut get = client.get(url);
                if let Some(bearer) = token {
                    if !url.starts_with("https://registry-1.docker.io/v2/gitea/gitea/") {
                        return Err(Error::Metadata);
                    }
                    get = get.bearer_auth(bearer);
                }
                if url.contains("/v2/gitea/gitea/manifests/") {
                    get=get.header(reqwest::header::ACCEPT,"application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json");
                }
                let limit = 512 * 1024;
                if archive {
                    get = get.header(reqwest::header::RANGE, "bytes=0-524287");
                }
                let mut r = get.send().await.map_err(from_network)?;
                if !(r.status() == reqwest::StatusCode::OK
                    || archive && r.status() == reqwest::StatusCode::PARTIAL_CONTENT)
                {
                    return Err(Transfer::http(r.status().as_u16()).into());
                }
                if !archive {
                    return body(r, |_, _| {}, || false).await;
                }
                let mut data = Vec::new();
                while let Some(chunk) = r.chunk().await.map_err(from_network)? {
                    data.extend_from_slice(&chunk[..chunk.len().min(limit - data.len())]);
                    if data.len() == limit {
                        break;
                    }
                }
                nonempty(data.len() as u64)?;
                Ok(data)
            },
            || false,
        )
    }
    pub fn msi(
        proxy: Option<&str>,
        url: &str,
        progress: impl FnMut(u64, Option<u64>),
        attempt: impl FnMut(u64, Option<Transfer>),
        stopped: fn() -> bool,
    ) -> Result<NamedTempFile> {
        artifact(proxy, url, ".msi", progress, attempt, stopped)
    }
    pub fn distribution(
        proxy: Option<&str>,
        url: &str,
        progress: impl FnMut(u64, Option<u64>),
        attempt: impl FnMut(u64, Option<Transfer>),
        stopped: fn() -> bool,
    ) -> Result<NamedTempFile> {
        artifact(proxy, url, ".wsl", progress, attempt, stopped)
    }
    fn artifact(
        proxy: Option<&str>,
        url: &str,
        suffix: &str,
        mut progress: impl FnMut(u64, Option<u64>),
        attempt: impl FnMut(u64, Option<Transfer>),
        stopped: fn() -> bool,
    ) -> Result<NamedTempFile> {
        get(proxy, url, 90, attempt, stopped, async |mut r| {
            let mut tmp = tempfile::Builder::new()
                .suffix(suffix)
                .tempfile()
                .map_err(|e| Transfer::local(Cause::TempCreate, &e))?;
            let total = r.content_length().filter(|n| *n > 0);
            let mut last = 0;
            let mut tick = std::time::Instant::now();
            let mut received = 0u64;
            while let Some(chunk) = r.chunk().await.map_err(from_network)? {
                if stopped() {
                    return Err(Error::Cancelled);
                }
                write_chunk(&mut tmp, &mut received, &chunk)?;
                if last == 0
                    || tick.elapsed() >= Duration::from_secs(1)
                    || received - last >= 1024 * 1024
                    || total == Some(received)
                {
                    tick = std::time::Instant::now();
                    progress(received, total);
                    last = received;
                }
            }
            nonempty(received)?;
            if received != last {
                progress(received, total);
            }
            tmp.as_file()
                .sync_all()
                .map_err(|e| Transfer::local(Cause::TempSync, &e))?;
            Ok(tmp)
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_msi_requires_official_asset_hash_size_and_architecture() {
        let p = bundled_msi();
        let doc = serde_json::json!({"tag_name":"3.0.5","draft":false,"prerelease":false,"assets":[
            {"name":"wsl.3.0.5.0.x64.msi","browser_download_url":p.url,"size":p.size,"digest":format!("sha256:{}",p.sha256)}
        ]});
        assert_eq!(msi_release(doc.to_string().as_bytes()).unwrap(), p);
        for (field, value) in [
            ("size", serde_json::json!(0)),
            ("digest", serde_json::json!("sha256:a")),
            ("name", serde_json::json!("wsl.3.0.5.0.arm64.msi")),
            (
                "browser_download_url",
                serde_json::json!("https://example.com/wsl.3.0.5.0.x64.msi"),
            ),
        ] {
            let mut invalid = doc.clone();
            invalid["assets"][0][field] = value;
            assert!(msi_release(invalid.to_string().as_bytes()).is_err());
        }
    }
    #[test]
    fn stop_during_silent_response() {
        let mut polls = 0;
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(interruptible::<()>(std::future::pending(), || {
                polls += 1;
                polls > 1
            }));
        assert!(matches!(result, Err(Error::Cancelled)));
    }
    #[test]
    fn reports_only_written_bytes_and_enforces_limits() {
        let mut written = vec![];
        let mut received = (4 << 30) - 3;
        write_chunk(&mut written, &mut received, b"abc").unwrap();
        assert!(matches!(write_chunk(&mut written,&mut received,b"x"),
            Err(Error::Transfer(e)) if e.cause_code == Cause::TooLarge));
        assert_eq!(written, b"abc");
        assert_eq!(received, 4 << 30);
        assert!(matches!(nonempty(0),
            Err(Error::Transfer(e)) if e.cause_code == Cause::Empty));
        assert!(nonempty(received).is_ok());
        received = 0;
        assert!(matches!(write_chunk(&mut &mut [][..],&mut received,b"x"),
            Err(Error::Transfer(e)) if e.cause_code == Cause::TempWrite));
        assert_eq!(received, 0);
    }
    #[test]
    fn only_stable() {
        let raw = r#"{"tag_name":"2.4.5","prerelease":false,"draft":false,"assets":[{"name":"wsl.2.4.5.x64.msi","browser_download_url":"https://github.com/microsoft/WSL/releases/download/2.4.5/wsl.2.4.5.x64.msi"}]}"#;
        assert_eq!(release(raw.as_bytes()).unwrap().0, [2, 4, 5]);
        assert!(release(raw.replace("5.x64", "5.0.x64").as_bytes()).is_ok());
        assert!(release(raw.replace("false", "true").as_bytes()).is_err());
        assert!(release(raw.replace("x64", "arm64").as_bytes()).is_err());
    }
    #[test]
    fn git_requires_a_smart_http_advertisement() {
        assert!(git_prefix(GIT_MIME, GIT_PREFIX).is_ok());
        assert!(git_prefix(&format!("{GIT_MIME}; charset=utf-8"), GIT_PREFIX).is_ok());
        assert!(git_prefix("text/html", GIT_PREFIX).is_err());
        assert!(git_prefix(GIT_MIME, b"<!doctype html>").is_err());
        assert!(git_prefix(GIT_MIME, &GIT_PREFIX[..GIT_PREFIX.len() - 1]).is_err());
        assert!(git_prefix(GIT_MIME, b"001f# service=git-receive-pack\n0000").is_err());
    }
}
