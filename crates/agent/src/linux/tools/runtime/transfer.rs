//! curl never inherits the user's curlrc or the Agent control pipe. Request
//! headers, responses and signed CDN addresses are not emitted as events.
use super::*;
use std::{
    fs::File,
    io::{Read, Seek},
    os::unix::fs::FileExt,
    process::Child,
    sync::{
        Once,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const STALL: Duration = Duration::from_secs(100);
const HEADER_LIMIT: usize = 128 * 1024;
const METADATA_LIMIT: u64 = 4 << 20;
const ARCHIVE_LIMIT: u64 = 256 << 20;

fn control() -> u8 {
    static INIT: Once = Once::new();
    static ACTION: AtomicU8 = AtomicU8::new(0);
    INIT.call_once(|| {
        thread::spawn(|| {
            let mut command = [0];
            if io::stdin().read_exact(&mut command).is_ok() {
                ACTION.store(command[0], Ordering::Release);
            }
        });
    });
    ACTION.load(Ordering::Acquire)
}

#[derive(Default)]
struct Progress {
    bytes: u64,
    last_growth: Duration,
    last_event: Duration,
}

impl Progress {
    fn sample(&mut self, now: Duration, size: u64) -> bool {
        if size > self.bytes {
            self.bytes = size;
            self.last_growth = now;
        }
        now.saturating_sub(self.last_growth) >= STALL
    }
}

fn interruption(id: &str, command: u8) -> Result<()> {
    match (command, id) {
        (b'B', "fnm") => Err(issue(id, "switch", true)),
        (b'P', _) => Err(issue(id, "paused", false)),
        _ => Ok(()),
    }
}

fn allowed_redirect(url: &str, original: &str) -> bool {
    fn host(url: &str) -> Option<&str> {
        let (name, _) = url.strip_prefix("https://")?.split_once('/')?;
        (!name.is_empty() && !url.bytes().any(|b| b <= b' ' || b == b'\\' || b >= 127))
            .then_some(name)
    }
    matches!(
        (host(original), host(url)),
        (
            Some("github.com"),
            Some(
                "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github.com"
            )
        ) | (
            Some("npmmirror.com" | "registry.npmmirror.com"),
            Some("npmmirror.com" | "registry.npmmirror.com" | "cdn.npmmirror.com")
        ) | (
            Some("mirrors.cloud.tencent.com" | "mirrors.tencent.com"),
            Some("mirrors.cloud.tencent.com" | "mirrors.tencent.com")
        ) | (Some("mirrors.aliyun.com"), Some("mirrors.aliyun.com"))
            | (
                Some("mirrors.tuna.tsinghua.edu.cn"),
                Some("mirrors.tuna.tsinghua.edu.cn")
            )
            | (
                Some("repo.huaweicloud.com" | "mirrors.huaweicloud.com"),
                Some("repo.huaweicloud.com" | "mirrors.huaweicloud.com")
            )
            | (Some("nodejs.org"), Some("nodejs.org"))
            | (Some("registry.npmjs.org"), Some("registry.npmjs.org"))
    )
}

// GitHub's redirects can carry a signed, temporary download token. Keep the
// URL out of argv, restrict curl's input to one quoted URL, and turn globbing
// off so braces and brackets cannot turn one response into multiple requests.
fn curl_input(id: &str, url: &str) -> Result<File> {
    if !url.starts_with("https://")
        || url.len() > 16384
        || url
            .bytes()
            .any(|b| !b.is_ascii_graphic() || matches!(b, b'\\' | b'"'))
    {
        return Err(integrity(id));
    }
    let mut file = tempfile::tempfile()?;
    writeln!(file, "url = \"{url}\"")?;
    file.rewind()?;
    Ok(file)
}

#[derive(Default)]
struct Headers {
    code: u16,
    total: Option<u64>,
    redirect: String,
}
impl Headers {
    // curl -D - can include the proxy's CONNECT reply before the HTTP reply.
    fn parse(raw: &[u8]) -> Self {
        let mut h = Self::default();
        for line in String::from_utf8_lossy(raw).lines() {
            if line.starts_with("HTTP/") {
                h = Headers {
                    code: line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0),
                    ..Self::default()
                };
            } else if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    h.total = value.trim().parse().ok();
                } else if name.eq_ignore_ascii_case("location") {
                    h.redirect = value.trim().to_owned();
                }
            }
        }
        h
    }
    fn read(file: &File, id: &str) -> Result<Self> {
        let size = file.metadata()?.len();
        if size > HEADER_LIMIT as u64 {
            return Err(integrity(id));
        }
        let mut bytes = vec![0; size as usize];
        file.read_exact_at(&mut bytes, 0)?;
        Ok(Self::parse(&bytes))
    }
}

struct Transfer<'a> {
    id: &'a str,
    metadata: bool,
    expected_size: Option<u64>,
    limit: u64,
    started: Instant,
    progress: Progress,
}

impl Transfer<'_> {
    fn network(&self, reason: &str) -> io::Error {
        if self.metadata && self.id != "fnm" {
            issue(self.id, "baseline", true)
        } else {
            issue(self.id, reason, self.id == "fnm")
        }
    }

    fn observe(&mut self, elapsed: Duration, received: u64, action: u8, done: bool) -> Result<()> {
        if received > self.limit {
            return Err(integrity(self.id));
        }
        interruption(self.id, action)?;
        if self.progress.sample(elapsed, received) && !done {
            return Err(self.network("stalled"));
        }
        Ok(())
    }

    fn monitor(&mut self, child: &mut Child, file: &File, headers: &File) -> Result<Headers> {
        loop {
            let status = child.try_wait()?;
            let elapsed = self.started.elapsed();
            let received = file.metadata()?.len();
            self.observe(elapsed, received, control(), status.is_some())?;
            if let Some(exit) = status {
                match exit.code() {
                    Some(0) => (),
                    // curl transport, name lookup, timeout, HTTP and proxy failures.
                    Some(5 | 6 | 7 | 16 | 18 | 22 | 28 | 52 | 55 | 56 | 92 | 97) => {
                        return Err(self.network("network"));
                    }
                    // SSL, oversized responses and invalid sources fail closed.
                    Some(3 | 35 | 47 | 51 | 58 | 59 | 60 | 63 | 77 | 83 | 90 | 91) => {
                        return Err(integrity(self.id));
                    }
                    _ => return Err(io::Error::other("local transfer failure")),
                }
            }
            if status.is_some()
                || (!self.metadata
                    && elapsed.saturating_sub(self.progress.last_event)
                        >= Duration::from_millis(500))
            {
                let h = Headers::read(headers, self.id)?;
                if h.code == 200 {
                    let size = self.expected_size.or(h.total).unwrap_or(0);
                    if size > self.limit || (size > 0 && received > size) {
                        return Err(integrity(self.id));
                    }
                    if !self.metadata {
                        eprintln!("wslctl:download:{received}:{size}");
                        self.progress.last_event = elapsed;
                    }
                }
                if status.is_some() {
                    return Ok(h);
                }
            }
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn fetch(&mut self, req: &Request, url: &str, file: &NamedTempFile) -> Result<()> {
        let proxy = req.proxy.as_deref().unwrap_or("");
        require(proxy.is_empty() || wslctl_engine::valid_proxy(proxy))?;
        let mut address = url.to_owned();
        for _ in 0..=4 {
            let headers = tempfile::tempfile()?;
            let mut child = command(
                "root",
                &[
                    "/usr/bin/curl",
                    "-q",
                    "-fsS",
                    "--globoff",
                    "--no-buffer",
                    "--proto",
                    "=https",
                    "--proxy",
                    proxy,
                    "--noproxy",
                    "",
                    "--connect-timeout",
                    "15",
                    "--max-time",
                    if self.metadata { "30" } else { "0" },
                    "--max-filesize",
                    &self.limit.to_string(),
                    "--dump-header",
                    "-",
                    "--output",
                    file.path().to_str().ok_or_else(|| integrity(self.id))?,
                    "--config",
                    "-",
                ],
            )
            .stdin(curl_input(self.id, &address)?)
            .stdout(headers.try_clone()?)
            .spawn()?;
            let h = match self.monitor(&mut child, file.as_file(), &headers) {
                Ok(h) => h,
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            };
            if h.code == 200 {
                let len = file.as_file().metadata()?.len();
                if len == 0 || h.total.is_some_and(|total| total != len) {
                    return Err(self.network("network"));
                }
                return Ok(());
            }
            if self.metadata
                || !matches!(h.code, 301 | 302 | 303 | 307 | 308)
                || !allowed_redirect(&h.redirect, url)
            {
                return Err(integrity(self.id));
            }
            file.as_file().set_len(0)?;
            self.progress.bytes = 0;
            address = h.redirect;
        }
        Err(integrity(self.id))
    }
}

pub(super) fn metadata(req: &Request, id: &str, url: &str) -> Result<Vec<u8>> {
    let file = NamedTempFile::new()?;
    Transfer {
        id,
        metadata: true,
        expected_size: None,
        limit: METADATA_LIMIT,
        started: Instant::now(),
        progress: Progress::default(),
    }
    .fetch(req, url, &file)?;
    fs::read(file.path())
}

pub(super) fn archive(
    req: &Request,
    id: &str,
    url: &str,
    file: &NamedTempFile,
    size: Option<u64>,
) -> Result<()> {
    let total = size.unwrap_or(0);
    eprintln!("wslctl:download:0:{total}");
    Transfer {
        id,
        metadata: false,
        expected_size: size,
        limit: size.unwrap_or(ARCHIVE_LIMIT),
        started: Instant::now(),
        progress: Progress::default(),
    }
    .fetch(req, url, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopped_transfers_never_publish_partial_files_or_auto_switch() {
        let dir = tempfile::tempdir().unwrap();
        for (action, reason, offer) in [
            (0, "stalled", true),
            (b'P', "paused", false),
            (b'B', "switch", true),
        ] {
            let mut t = Transfer {
                id: "fnm",
                metadata: false,
                expected_size: Some(100),
                limit: 100,
                started: Instant::now(),
                progress: Progress::default(),
            };
            let tmp = NamedTempFile::new_in(dir.path()).unwrap();
            fs::write(tmp.path(), [0; 15]).unwrap();
            t.observe(Duration::from_secs(9), 15, 0, false).unwrap();
            t.observe(Duration::from_secs(108), 15, 0, false).unwrap();
            let err = t
                .observe(Duration::from_secs(109), 15, action, false)
                .unwrap_err();
            let receipt = err
                .get_ref()
                .unwrap()
                .downcast_ref::<ComponentIssue>()
                .unwrap();
            assert_eq!(
                (
                    receipt.id.as_str(),
                    receipt.reason.as_str(),
                    receipt.offline
                ),
                ("fnm", reason, offer)
            );
            drop(tmp);
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }
    #[test]
    fn redirect_input_is_a_single_literal_url() {
        let mut content = String::new();
        curl_input("fnm", "https://github.com/item?a=1&b=2")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "url = \"https://github.com/item?a=1&b=2\"\n");
        for url in [
            "http://github.com/",
            "https://github.com/\"x",
            "https://github.com/a\nurl=x",
            "https://github.com/\\",
        ] {
            assert!(curl_input("fnm", url).is_err());
        }
    }
    #[test]
    fn stall_is_measured_since_last_received_byte() {
        let mut p = Progress::default();
        assert!(!p.sample(Duration::from_secs(99), 0));
        assert!(p.sample(Duration::from_secs(100), 0));
        for n in 1..8 {
            assert!(!p.sample(Duration::from_secs(n * 99), n));
        }
        assert!(!p.sample(Duration::from_secs(792), 7));
        assert!(p.sample(Duration::from_secs(793), 7));
        assert!(interruption("fnm", b'B').is_err());
        assert!(interruption("node", b'B').is_ok());
        assert!(interruption("node", b'P').is_err());
    }
    #[test]
    fn cdn_is_limited_to_the_selected_source() {
        let github = "https://github.com/a";
        assert!(allowed_redirect(
            "https://release-assets.githubusercontent.com/b?p=1",
            github
        ));
        for url in [
            "http://github.com/b",
            "https://github.com@untrusted/a",
            "https://github.com.untrusted/a",
            "https://cdn.npmmirror.com/b",
            "https://github.com/\\n",
        ] {
            assert!(!allowed_redirect(url, github));
        }
        let h = Headers::parse(b"HTTP/1.1 200 Connected\r\nContent-Length: 99\r\n\r\nHTTP/2 200\r\ncontent-length: 251\r\n");
        assert_eq!(h.total, Some(251));
        assert_eq!(h.code, 200);
    }
}
