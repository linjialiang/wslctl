//! Resolve each URL separately: an OS proxy script or an exception may select
//! different routes for a release asset and its redirect to the download CDN.
use super::*;
use reqwest::{Client, Response, Url, header};
use std::time::Instant;

pub trait Route {
    /// None is a deliberate direct connection. An unresolved route must fail.
    fn proxy(&self, url: &str) -> std::result::Result<Option<String>, Transfer>;
}

#[derive(Clone, Copy)]
pub(super) enum Request<'a> {
    Download(u64),
    Probe(Probe),
    Sample {
        archive: bool,
        token: Option<&'a str>,
    },
}

fn client(route: &impl Route, url: &Url, seconds: u64) -> Result<Client> {
    let mut builder = Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(if seconds <= 8 { 5 } else { 15 }))
        .read_timeout(Duration::from_secs(seconds))
        .user_agent(concat!("wslctl/", env!("CARGO_PKG_VERSION")));
    if let Some(endpoint) = route.proxy(url.as_str())? {
        // Do not let the HTTP client interpret an unknown protocol as HTTP.
        if !matches!(
            endpoint.split_once("://"),
            Some(("http" | "https" | "socks4" | "socks5", _))
        ) {
            return Err(Transfer::new(Cause::Proxy).into());
        }
        builder = builder
            .proxy(reqwest::Proxy::https(&endpoint).map_err(|_| Transfer::new(Cause::Proxy))?);
    }
    builder.build().map_err(from_network)
}

fn checked(url: Url) -> Result<Url> {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Metadata);
    }
    Ok(url)
}

// Docker Hub can redirect a blob request to a signed CDN URL. Only its
// original registry request may carry the anonymous pull token.
fn sample_token<'a>(target: &Url, hop: usize, token: Option<&'a str>) -> Result<Option<&'a str>> {
    if hop != 0 {
        return Ok(None);
    }
    if token.is_some()
        && !(matches!(
            target.host_str(),
            Some("registry-1.docker.io" | "docker.m.daocloud.io" | "docker.1ms.run")
        ) && target.port().is_none()
            && target.path().starts_with("/v2/gitea/gitea/"))
    {
        return Err(Error::Metadata);
    }
    Ok(token)
}

pub(super) async fn send(route: &impl Route, url: &str, kind: Request<'_>) -> Result<Response> {
    let mut target = checked(Url::parse(url).map_err(|_| Error::Metadata)?)?;
    let (seconds, deadline) = match kind {
        Request::Download(seconds) => (seconds, None),
        Request::Probe(_) | Request::Sample { .. } => (
            if matches!(kind, Request::Probe(_)) {
                8
            } else {
                6
            },
            Some(Instant::now() + Duration::from_secs(10)),
        ),
    };
    for hop in 0..=6 {
        let client = client(route, &target, seconds)?;
        let mut request = match kind {
            Request::Probe(Probe::Head) => client.head(target.clone()),
            Request::Probe(Probe::GitUploadPack) => {
                client.get(target.clone()).header(header::ACCEPT, GIT_MIME)
            }
            Request::Sample { archive, token } => {
                let mut get = client.get(target.clone());
                if let Some(bearer) = sample_token(&target, hop, token)? {
                    get = get.bearer_auth(bearer);
                }
                if target.path().contains("/v2/gitea/gitea/manifests/") {
                    get = get.header(header::ACCEPT, "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json");
                }
                if archive {
                    get = get.header(
                        header::RANGE,
                        format!("bytes=0-{}", super::sample_limit(url) - 1),
                    );
                }
                get
            }
            _ => client.get(target.clone()),
        };
        if let Some(deadline) = deadline {
            request = request.timeout(
                deadline
                    .checked_duration_since(Instant::now())
                    .ok_or_else(|| Transfer::new(Cause::ReadTimeout))?,
            );
        }
        let response = request.send().await.map_err(from_network)?;
        if hop == 6
            || matches!(kind, Request::Probe(Probe::GitUploadPack))
            || !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308)
        {
            return Ok(response);
        }
        let next = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|path| target.join(path).ok())
            .ok_or(Error::Metadata)?;
        target = checked(next)?;
    }
    unreachable!("redirect count is bounded")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;

    struct Fixed(Option<String>);
    impl Route for Fixed {
        fn proxy(&self, _: &str) -> std::result::Result<Option<String>, Transfer> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn only_first_registry_request_carries_authentication() {
        let registry =
            Url::parse("https://registry-1.docker.io/v2/gitea/gitea/blobs/sha256:abc").unwrap();
        let cdn = Url::parse("https://cdn.example.org/blob").unwrap();
        let token = Some("fixture");
        assert_eq!(sample_token(&registry, 0, token).unwrap(), token);
        assert!(sample_token(&cdn, 0, token).is_err());
        for target in [&registry, &cdn] {
            assert_eq!(sample_token(target, 1, token).unwrap(), None);
        }
    }

    // Capture just the first frame and close the connection. No outside
    // traffic, certificates, user proxy settings or test DNS server needed.
    #[test]
    fn actual_first_hop_matches_each_selected_protocol_and_never_falls_back() {
        for (scheme, prefix) in [
            ("http", b"CONNECT ".as_slice()),
            ("https", &[22, 3]),
            ("socks4", &[4, 1]),
            ("socks5", &[5, 1]),
            ("direct", &[22, 3]),
        ] {
            let target = TcpListener::bind("127.0.0.1:0").unwrap();
            target.set_nonblocking(true).unwrap();
            let url = format!("https://{}/", target.local_addr().unwrap());
            let first = if scheme == "direct" {
                target.try_clone().unwrap()
            } else {
                TcpListener::bind("127.0.0.1:0").unwrap()
            };
            first.set_nonblocking(true).unwrap();
            let addr = first.local_addr().unwrap();
            let route = Fixed((scheme != "direct").then(|| format!("{scheme}://{addr}")));
            let capture = thread::spawn(move || {
                let start = Instant::now();
                loop {
                    if let Ok((mut stream, _)) = first.accept() {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        let mut bytes = vec![0; prefix.len()];
                        stream.read_exact(&mut bytes).unwrap();
                        return bytes;
                    }
                    assert!(
                        start.elapsed() < Duration::from_secs(3),
                        "no {scheme} handshake"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
            });
            assert!(sample(&route, &url, false).is_err());
            assert_eq!(capture.join().unwrap(), prefix, "{scheme}");
            assert!(
                target.accept().is_err(),
                "unexpected direct retry for {scheme}"
            );
        }
    }

    #[test]
    fn invalid_routes_and_redirects_are_refused_before_connect() {
        for address in ["http://example.org", "https://user@example.org/"] {
            assert!(checked(Url::parse(address).unwrap()).is_err());
        }
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let url = format!("https://{}/", target.local_addr().unwrap());
        let err = sample(&Fixed(Some("bogus://host:80".into())), &url, false).unwrap_err();
        assert!(matches!(err, Error::Transfer(t) if t.cause_code == Cause::Proxy));
        assert!(target.accept().is_err());
    }
}
