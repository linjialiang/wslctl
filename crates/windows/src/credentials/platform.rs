//! Short-lived account setup, current-user protected export and clipboard.
#![allow(unsafe_code)]
use super::*;
use crate::{Failure, Result, native};
use std::{fs::File, io::Write, os::windows::io::FromRawHandle, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, SECURITY_ATTRIBUTES},
    Storage::FileSystem::*,
    System::{DataExchange::*, Memory::*},
    UI::Controls::Dialogs::*,
};
use winreg::{
    RegKey, RegValue,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY},
};

const KEY: &str = r"Software\wslctl";
const SLOT: &str = "PendingAccountsV1";
const STORAGE: Failure = Failure::new(
    "accounts",
    "accounts.pending",
    "账号设置记录不可用或已有待确认凭据，请检查账号和实例。",
);
const EXPORT: Failure = Failure::new(
    "accounts",
    "accounts.export",
    "请选择本地未占用的 CSV 文件，检查路径和用户权限。",
);
const CLIP: Failure = Failure::new(
    "accounts",
    "accounts.clipboard",
    "无法安全写入剪贴板，请重试。",
);

pub fn load() -> Result<Option<Setup>> {
    let value = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(KEY)
        .and_then(|k| k.get_raw_value(SLOT));
    let blob = match value {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(v) if v.vtype == REG_BINARY => v.bytes,
        _ => return Err(STORAGE),
    };
    let plain = Zeroizing::new(native::dpapi_bounded(&blob, false, 1024 * 1024)?);
    let (tag, sid, item): (String, String, Setup) =
        serde_json::from_slice(&plain).map_err(|_| STORAGE)?;
    if tag != SLOT || sid != native::sid()? {
        return Err(STORAGE);
    }
    Ok(Some(item))
}

pub fn save(item: &Setup) -> Result<()> {
    if let Some(old) = load()?
        && !old.registration.is_empty()
        && (item.registration != old.registration
            || old.instance != item.instance
            || old.location != item.location)
    {
        return Err(STORAGE);
    }
    let plain =
        Zeroizing::new(serde_json::to_vec(&(SLOT, native::sid()?, item)).map_err(|_| STORAGE)?);
    let blob = native::dpapi_bounded(&plain, true, 1024 * 1024 - 4096)?;
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(KEY)
        .and_then(|(k, _)| {
            k.set_raw_value(
                SLOT,
                &RegValue {
                    vtype: REG_BINARY,
                    bytes: blob,
                },
            )
        })
        .map_err(|_| STORAGE)
}

pub fn acknowledge(instance: &str, id: &str) -> Result<()> {
    if id.is_empty() || !load()?.is_some_and(|v| v.registration == id && v.instance == instance) {
        return Err(STORAGE);
    }
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(KEY, KEY_SET_VALUE)
        .and_then(|k| k.delete_value(SLOT))
        .map_err(|_| STORAGE)
}

fn choose(hwnd: isize, base: Option<&str>) -> Result<Option<String>> {
    let mut path = vec![0u16; 32768];
    if let Some(name) = base {
        for (slot, c) in path
            .iter_mut()
            .take(256)
            .zip(format!("wslctl-{name}.csv").encode_utf16())
        {
            *slot = c;
        }
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd as HWND,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: if base.is_some() {
            windows_sys::core::w!("CSV\0*.csv\0")
        } else {
            windows_sys::core::w!("OpenSSH public key\0*.pub\0")
        },
        lpstrDefExt: if base.is_some() {
            windows_sys::core::w!("csv")
        } else {
            windows_sys::core::w!("pub")
        },
        Flags: OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_FORCESHOWHIDDEN
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | if base.is_none() { OFN_FILEMUSTEXIST } else { 0 },
        ..Default::default()
    };
    // SAFETY: HWND belongs to the caller's window. Path storage and filters remain live until the synchronous dialog closes.
    let ok = unsafe {
        if base.is_some() {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if ok == 0 {
        return Ok(None);
    }
    let end = path.iter().position(|x| *x == 0).ok_or(EXPORT)?;
    let path = String::from_utf16(&path[..end]).map_err(|_| EXPORT)?;
    if !path
        .to_ascii_lowercase()
        .ends_with(if base.is_some() { ".csv" } else { ".pub" })
    {
        return Err(EXPORT);
    }
    Ok(Some(path))
}

pub fn public_file(hwnd: isize) -> Result<Option<String>> {
    choose(hwnd, None)
}

pub fn export(hwnd: isize, setup: &Setup) -> Result<bool> {
    let Some(path) = choose(hwnd, Some(&setup.instance))? else {
        return Ok(false);
    };
    if !crate::validate_location(&path) {
        return Err(EXPORT);
    }
    crate::host::path_check(Path::new(&path))?;
    let owner = native::sid()?;
    let spec = format!("O:{owner}D:P(A;;FA;;;{owner})\0")
        .encode_utf16()
        .collect::<Vec<_>>();
    let wide = path.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: create the file exclusively with its final protected DACL, never overwrite. Free the descriptor after CreateFileW.
    let mut file = unsafe {
        let mut sd = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            spec.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return Err(EXPORT);
        }
        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let h = CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE | GENERIC_READ,
            0,
            &attrs,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        );
        LocalFree(sd);
        if h == INVALID_HANDLE_VALUE {
            return Err(EXPORT);
        }
        File::from_raw_handle(h)
    };
    if !native::private_handle(&file, &owner, false) {
        return Err(EXPORT);
    }
    if file
        .write_all(setup.csv().as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        let _ = file.set_len(0);
        return Err(EXPORT);
    }
    Ok(true)
}

fn put(format: u32, data: &[u16]) -> Result<()> {
    if format == 0 {
        return Err(CLIP);
    }
    // SAFETY: allocation fits the UTF-16 payload, and ownership transfers to Windows only on success.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(data));
        if h.is_null() {
            return Err(CLIP);
        }
        let p = GlobalLock(h).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            GlobalUnlock(h);
            if !SetClipboardData(format, h).is_null() {
                return Ok(());
            }
        }
        GlobalFree(h);
        Err(CLIP)
    }
}
pub fn copy(hwnd: isize, value: &str) -> Result<()> {
    let wide = Zeroizing::new(value.encode_utf16().chain([0]).collect::<Vec<_>>());
    // SAFETY: open and close on this thread. Set both exclusion flags before publishing Unicode text.
    let sequence = unsafe {
        if OpenClipboard(hwnd as HWND) == 0 {
            return Err(CLIP);
        }
        let result = (|| {
            if EmptyClipboard() == 0 {
                return Err(CLIP);
            }
            for name in [
                windows_sys::core::w!("CanIncludeInClipboardHistory"),
                windows_sys::core::w!("CanUploadToCloudClipboard"),
            ] {
                put(RegisterClipboardFormatW(name), &[0, 0])?;
            }
            put(13, &wide)
        })();
        let n = GetClipboardSequenceNumber();
        CloseClipboard();
        result?;
        n
    };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        // SAFETY: do not clear newer data from the user or another process.
        unsafe {
            if sequence != 0 && OpenClipboard(null_mut()) != 0 {
                if GetClipboardSequenceNumber() == sequence {
                    EmptyClipboard();
                }
                CloseClipboard();
            }
        }
    });
    Ok(())
}
