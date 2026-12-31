//! Own WinHTTP's three independent, GlobalAlloc-allocated output strings.
use crate::Result;
use crate::preferences::{INVALID, Routing, bypasses, static_proxy};
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree},
    Networking::WinHttp::*,
};

struct WinString(*mut u16);
impl Drop for WinString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: only created for WinHTTP output strings and never cloned.
            unsafe {
                GlobalFree(self.0.cast());
            }
        }
    }
}

pub(crate) fn route(url: Option<&str>) -> Result<Option<Routing>> {
    // SAFETY: each API receives valid output storage, input strings are
    // nul-terminated and owned until WinHttpGetProxyForUrl returns.
    unsafe {
        let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
            // No connection settings in a fresh Windows profile.
            return if GetLastError() == 2 {
                Ok(None)
            } else {
                Err(INVALID)
            };
        }
        let pac = WinString(config.lpszAutoConfigUrl);
        let proxy = WinString(config.lpszProxy);
        let bypass = WinString(config.lpszProxyBypass);
        if !pac.0.is_null() || config.fAutoDetect != 0 && proxy.0.is_null() {
            let Some(url) = url else {
                return Ok(Some(Routing::Dynamic));
            };
            let auto = pac.0.is_null();
            let mut options = WINHTTP_AUTOPROXY_OPTIONS {
                dwFlags: if auto {
                    WINHTTP_AUTOPROXY_AUTO_DETECT
                } else {
                    WINHTTP_AUTOPROXY_CONFIG_URL
                },
                dwAutoDetectFlags: if auto {
                    WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A
                } else {
                    0
                },
                lpszAutoConfigUrl: pac.0,
                // Never supply the Windows user's credentials to a PAC server.
                ..Default::default()
            };
            let h = WinHttpOpen(null(), WINHTTP_ACCESS_TYPE_NO_PROXY, null(), null(), 0);
            if h.is_null() {
                return Err(INVALID);
            }
            WinHttpSetTimeouts(h, 5000, 5000, 5000, 5000);
            let mut info = WINHTTP_PROXY_INFO::default();
            let target = super::wide(url.as_ref());
            let ok = WinHttpGetProxyForUrl(h, target.as_ptr(), &mut options, &mut info);
            let err = GetLastError();
            WinHttpCloseHandle(h);
            if ok == 0 {
                return if auto && err == ERROR_WINHTTP_AUTODETECTION_FAILED {
                    Ok(None)
                } else {
                    Err(INVALID)
                };
            }
            let value = WinString(info.lpszProxy);
            let script_bypass = WinString(info.lpszProxyBypass);
            if !script_bypass.0.is_null()
                && bypasses(url, &super::read_wide(script_bypass.0), false)
            {
                return Ok(Some(Routing::Script(None)));
            }
            return match info.dwAccessType {
                WINHTTP_ACCESS_TYPE_NO_PROXY => Ok(Some(Routing::Script(None))),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY if !value.0.is_null() => {
                    let raw = super::read_wide(value.0);
                    let first = raw.split([';', ' ']).next().ok_or(INVALID)?;
                    Ok(Some(Routing::Script(static_proxy(first)?)))
                }
                _ => Err(INVALID),
            };
        }
        if !proxy.0.is_null() {
            if let Some(url) = url
                && !bypass.0.is_null()
                && bypasses(url, &super::read_wide(bypass.0), false)
            {
                return Ok(Some(Routing::Script(None)));
            }
            let raw = super::read_wide(proxy.0);
            return Ok(static_proxy(&raw)?.map(Routing::Static));
        }
        Ok(None)
    }
}
