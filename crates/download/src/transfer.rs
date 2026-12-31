//! A deliberately small, URL-free transport error. Never forward a reqwest
//! error, response body, Location or proxy credential to a log or caller.
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    Dns,
    Connect,
    ConnectTimeout,
    ReadTimeout,
    Reset,
    Proxy,
    Tls,
    Http,
    Empty,
    TooLarge,
    TempCreate,
    TempRead,
    TempWrite,
    TempSync,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Transfer {
    pub cause_code: Cause,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_code: Option<i32>,
    pub attempt: u8,
}

impl Transfer {
    pub fn new(cause_code: Cause) -> Self {
        Self {
            cause_code,
            http_status: None,
            os_code: None,
            attempt: 0,
        }
    }
    pub fn http(status: u16) -> Self {
        Self {
            http_status: Some(status),
            ..Self::new(if status == 407 {
                Cause::Proxy
            } else {
                Cause::Http
            })
        }
    }
    pub fn local(cause: Cause, e: &io::Error) -> Self {
        Self {
            os_code: e.raw_os_error(),
            ..Self::new(cause)
        }
    }
    pub fn retryable(self) -> bool {
        use Cause::*;
        matches!(
            self.cause_code,
            Dns | Connect | ConnectTimeout | ReadTimeout | Reset | Empty
        ) || (self.cause_code == Http && matches!(self.http_status, Some(408 | 429 | 500..=599)))
    }
    pub fn message(self) -> &'static str {
        use Cause::*;
        match self.cause_code {
            Dns => "域名解析失败，请检查 Windows DNS 和代理连接。",
            Connect => "无法建立连接，请核实下载域名与 HTTPS 出站访问。",
            ConnectTimeout => "连接超时，请检查 Windows 网络和代理后重试。",
            ReadTimeout => "读取响应超时，请检查网络稳定性后重试。",
            Reset => "连接中断或被重置，请检查代理和网络后重试。",
            Proxy => "代理连接或认证失败，请核对当前账号的代理设置。",
            Tls => "TLS 连接或证书校验失败，请核对系统时间和信任链，勿跳过校验。",
            Http => match self.http_status {
                Some(403) => "HTTP 403，访问被拒绝，请检查访问策略及上游 API 配额。",
                Some(404) => "HTTP 404，资源不存在，请核对官方发布版本和文件名。",
                Some(429) => "HTTP 429，请求过于频繁，请稍后重试。",
                Some(500..=599) => "上游服务或网关错误（HTTP 5xx），请稍后重试。",
                _ => "服务返回非预期的 HTTP 状态，请检查网络访问策略和来源。",
            },
            Empty => "服务返回空内容，请核对来源和代理后重试。",
            TooLarge => "下载内容超过安全上限，已停止，请核对发布源。",
            TempCreate | TempRead | TempWrite | TempSync
                if matches!(self.os_code, Some(39 | 112)) =>
            {
                "临时目录所在磁盘空间不足，请释放该磁盘空间后继续。"
            }
            TempCreate => "无法创建下载临时文件，请检查临时目录权限与空间。",
            TempRead => "无法读取下载临时文件，请核对文件占用和读取权限。",
            TempWrite => "无法写入下载临时文件，请核对临时目录权限与空间。",
            TempSync => "无法将下载临时文件同步到磁盘，请核对临时目录磁盘状态。",
            Unknown => "传输失败，原因尚未确认。请导出报告并运行网络源检测。",
        }
    }
}

// Use typed error predicates and OS codes first. A transport may wrap the
// cause in an opaque error. Only inspect fixed signatures, never retain text.
#[cfg(any(windows, test))]
fn classify_source(e: &(dyn std::error::Error + 'static)) -> Option<Transfer> {
    use Cause::*;
    if let Some(io) = e.downcast_ref::<io::Error>() {
        let kind = match io.raw_os_error() {
            Some(11001..=11004) => Some(Dns),
            Some(10054 | 10053) => Some(Reset),
            _ if matches!(
                io.kind(),
                io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
            ) =>
            {
                Some(Reset)
            }
            _ => None,
        };
        if let Some(cause) = kind {
            return Some(Transfer::local(cause, io));
        }
    }
    let message = e.to_string().to_ascii_lowercase();
    let cause = if message.contains("dns error") || message.contains("failed to lookup address") {
        Dns
    } else if message.contains("proxy authentication")
        || message.contains("tunnel unsuccessful")
        || message.contains("failed to establish tunnel")
    {
        Proxy
    } else if message.contains("certificate")
        || message.contains("tls handshake")
        || message.contains("tls alert")
        || message.contains("peer sent")
    {
        Tls
    } else {
        return None;
    };
    Some(Transfer::new(cause))
}

#[cfg(any(windows, test))]
pub(super) fn from_network(error: reqwest::Error) -> super::Error {
    use Cause::*;
    use std::error::Error as _;
    let error = error.without_url();
    let connect = error.is_connect();
    if error.is_timeout() {
        return Transfer::new(if connect { ConnectTimeout } else { ReadTimeout }).into();
    }
    let mut source = error.source();
    let mut os_code = None;
    while let Some(e) = source {
        if let Some(issue) = classify_source(e) {
            return issue.into();
        }
        if let Some(inner) = e.downcast_ref::<io::Error>() {
            os_code = inner.raw_os_error().or(os_code);
        }
        source = e.source();
    }
    Transfer {
        os_code,
        ..Transfer::new(if connect { Connect } else { Unknown })
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permanent_and_transient_errors_are_distinguished() {
        for status in [403, 404, 407, 416] {
            assert!(!Transfer::http(status).retryable());
        }
        for status in [408, 429, 503] {
            assert!(Transfer::http(status).retryable());
        }
        assert_ne!(Transfer::http(403).message(), Transfer::http(429).message());
        assert_ne!(Transfer::http(404).message(), Transfer::http(500).message());
        assert!(!Transfer::new(Cause::Tls).retryable());
        let disk = Transfer::local(Cause::TempWrite, &io::Error::from_raw_os_error(112));
        assert!(disk.message().contains("空间不足") && !disk.retryable());
    }
    #[test]
    fn never_copy_transport_text() {
        let err = io::Error::other("invalid peer certificate private-user@host.invalid?secret");
        let issue = classify_source(&err).unwrap();
        assert_eq!(issue.cause_code, Cause::Tls);
        assert!(!serde_json::to_string(&issue).unwrap().contains("private"));
        assert_eq!(
            classify_source(&io::Error::from_raw_os_error(11001))
                .unwrap()
                .cause_code,
            Cause::Dns
        );
        assert_eq!(
            classify_source(&io::Error::from_raw_os_error(10054))
                .unwrap()
                .cause_code,
            Cause::Reset
        );
        assert_eq!(classify_source(&io::Error::other("unknown")), None);
    }
}
