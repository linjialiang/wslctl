//! Win32 boundary. Caller supplies validated paths and a fixed command vocabulary.
#![allow(unsafe_code)]
use super::{Failure, Result};
use std::{
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::ConvertSidToStringSidW, Cryptography::*, WinTrust::*, *},
    Storage::FileSystem::*,
    System::{Com::CoTaskMemFree, SystemInformation::*, Threading::*},
    UI::Shell::*,
};

fn err() -> Failure {
    Failure::new("host", "windows.api", "无法核实 Windows 系统信息或权限")
}
fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
unsafe fn read_wide(p: *const u16) -> String {
    // SAFETY: caller holds a Windows-allocated NUL terminated string until return.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}
fn local_app_data() -> Result<PathBuf> {
    // SAFETY: known-folder API allocates a string, released with the matching allocator.
    unsafe {
        let mut p = null_mut();
        if SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut p) != 0 || p.is_null() {
            return Err(err());
        }
        let dir = PathBuf::from(read_wide(p));
        CoTaskMemFree(p.cast());
        Ok(dir)
    }
}
pub fn local() -> Result<PathBuf> {
    Ok(local_app_data()?.join("wslctl"))
}
/// Read-only lookup of existing in-place disk reservations. Never open this
/// directory as a task store or create it on a new installation.
pub(crate) fn legacy_state() -> Result<PathBuf> {
    Ok(local_app_data()?.join("wsl-devkit").join("state-v3"))
}
pub fn wsl_package() -> Result<bool> {
    use windows_sys::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let mut count = 0;
    let mut size = 0;
    // SAFETY: sizing query for a fixed package family in the current account;
    // both outputs are writable, both zero-sized buffers are null.
    let status = unsafe {
        GetPackagesByPackageFamily(
            windows_sys::core::w!("MicrosoftCorporationII.WindowsSubsystemForLinux_8wekyb3d8bbwe"),
            &mut count,
            null_mut(),
            &mut size,
            null_mut(),
        )
    };
    match status {
        ERROR_INSUFFICIENT_BUFFER if count > 0 => Ok(true),
        ERROR_SUCCESS => Ok(count > 0),
        _ => Err(crate::runtime::UNKNOWN),
    }
}

pub fn system() -> Result<PathBuf> {
    let mut buf = [0; 512];
    // SAFETY: length matches writable buffer.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(err());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}
pub fn sid() -> Result<String> {
    // SAFETY: aligned storage exceeds TOKEN_USER + SECURITY_MAX_SID_SIZE. SID is
    // borrowed only until conversion and both resources are released locally.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(err());
        }
        let mut data = [0usize; 64];
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of::<[usize; 64]>() as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(err());
        }
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        let mut p = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut p) == 0 {
            return Err(err());
        }
        let result = read_wide(p);
        LocalFree(p.cast());
        Ok(result)
    }
}
pub fn admin() -> bool {
    // SAFETY: reads current effective token without pointer arguments.
    unsafe { IsUserAnAdmin() != 0 }
}
pub fn platform() -> (bool, bool) {
    // SAFETY: output buffer is initialized by GetNativeSystemInfo. CPUID leaf 1
    // exists on x64 and reports the hypervisor bit on virtualized hosts.
    unsafe {
        let mut s = SYSTEM_INFO::default();
        GetNativeSystemInfo(&mut s);
        (
            s.Anonymous.Anonymous.wProcessorArchitecture == PROCESSOR_ARCHITECTURE_AMD64,
            IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) != 0
                || std::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0,
        )
    }
}
pub fn boot() -> u64 {
    // SAFETY: returns elapsed milliseconds with no external buffer.
    let up = unsafe { GetTickCount64() } / 1000;
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(up)
}
pub fn free(root: &str) -> Result<u64> {
    let drive = wide(root.as_ref());
    let mut bytes = 0;
    // SAFETY: NUL terminated root and one valid optional result pointer.
    unsafe {
        if GetDriveTypeW(drive.as_ptr()) != 3
            || GetDiskFreeSpaceExW(drive.as_ptr(), &mut bytes, null_mut(), null_mut()) == 0
        {
            return Err(Failure::new(
                "host",
                "windows.disk",
                "目标必须位于可读取的本地固定磁盘",
            ));
        }
    }
    Ok(bytes)
}

pub(crate) fn disk_id(file: &std::fs::File) -> Result<(u32, u32, u32)> {
    use std::os::windows::io::AsRawHandle;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the file owns the open handle for the call and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(err());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}
pub fn attach_parent() {
    // SAFETY: legacy GUI-exe CLI calls may reuse the caller's console. Never
    // allocate one, attach on UAC handoff, or replace redirected handles.
    use windows_sys::Win32::System::Console::*;
    unsafe {
        if [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .iter()
            .all(|&id| GetStdHandle(id).is_null())
        {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Run only a confirmed WSL update in its own console. Some inbox builds
/// require real console handles during bootstrap, even for an explicit update.
pub(super) fn update_console(
    command: crate::runtime::UpdateCommand,
    mut waiting: impl FnMut(),
) -> Result<u32> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null;

    const LAUNCH: Failure = Failure::new(
        "runtime",
        "windows.wsl-update",
        "无法启动 WSL 更新窗口。请检查系统目录中的 wsl.exe 和管理员权限，再重试。",
    );
    // Do not offer another installer while completion of this one is unknown.
    const WAIT: Failure = Failure::new(
        "runtime",
        "windows.command",
        "未能确认 WSL 更新进程的退出状态。请等待更新结束，检查平台状态后再继续。",
    );
    fn record_error(failure: Failure) -> Failure {
        // SAFETY: thread-local error is read immediately after a failed Win32 call.
        let code = unsafe { GetLastError() };
        crate::diagnostics::mark("os.error", Some(code.into()));
        failure
    }

    let directory = system().map_err(|_| LAUNCH)?;
    let exe = wide(directory.join("wsl.exe").as_os_str());
    let dir = wide(directory.as_os_str());
    let mut args = wide(command.command_line().as_ref());
    // Leave STARTF_USESTDHANDLES unset and disable handle inheritance so
    // Windows provides CONIN$ and CONOUT$ even when wslctl has redirected I/O.
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    checkpoint()?;
    // SAFETY: application and directory are absolute, NUL-terminated system
    // paths. The writable, fixed command line and structures live through the
    // call. Success transfers ownership of two distinct handles to this scope.
    let process = unsafe {
        if CreateProcessW(
            exe.as_ptr(),
            args.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NEW_CONSOLE,
            null(),
            dir.as_ptr(),
            &startup,
            &mut info,
        ) == 0
        {
            return Err(record_error(LAUNCH));
        }
        CloseHandle(info.hThread);
        OwnedHandle::from_raw_handle(info.hProcess)
    };

    // A pause in wslctl must not terminate an active system installer. Report
    // progress until the process signals, then preserve the full DWORD result.
    loop {
        // SAFETY: process is owned until after the wait and result query.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 30_000) } {
            WAIT_TIMEOUT => waiting(),
            WAIT_OBJECT_0 => break,
            _ => return Err(record_error(WAIT)),
        }
    }
    let mut code = 0;
    // SAFETY: the handle is live and the result pointer is writable.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
        return Err(record_error(WAIT));
    }
    Ok(code)
}

pub fn elevate(parameters: &str, noninteractive: bool) -> Result<u8> {
    launch(parameters, true, noninteractive)
}
pub fn launch_wizard(parameters: &str) -> Result<u8> {
    launch(parameters, false, false)
}
fn launch(parameters: &str, wait: bool, hidden: bool) -> Result<u8> {
    let exe = wide(std::env::current_exe().map_err(|_| err())?.as_os_str());
    let params = wide(parameters.as_ref());
    // SAFETY: strings outlive ShellExecuteExW. Only the current executable is
    // launched. The returned process handle remains live until its exit code is read.
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: windows_sys::core::w!("runas"),
            lpFile: exe.as_ptr(),
            lpParameters: params.as_ptr(),
            // The elevated CLI is a worker for a JSON request. Only the
            // invoking process owns the caller's output stream.
            nShow: if hidden { 0 } else { 1 },
            ..Default::default()
        };
        if ShellExecuteExW(&mut info) == 0 {
            let code = GetLastError();
            crate::diagnostics::mark("os.error", Some(code.into()));
            if code == ERROR_CANCELLED {
                return Ok(130);
            }
            return Err(err());
        }
        if info.hProcess.is_null() {
            return Err(err());
        }
        if !wait {
            CloseHandle(info.hProcess);
            return Ok(0);
        }
        let mut code = 1;
        let ok = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        if !ok {
            return Err(err());
        }
        Ok(u8::try_from(code).unwrap_or(1))
    }
}

pub fn microsoft(path: &Path) -> bool {
    let name = wide(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: file and name stay live through CLOSE. The verified provider owns all
    // signer pointers. No certificate data is accessed after closing the trust state.
    unsafe {
        let valid = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) == 0;
        let publisher = (|| {
            if !valid || data.hWVTStateData.is_null() {
                return false;
            }
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            if provider.is_null() {
                return false;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
            if signer.is_null() {
                return false;
            }
            let cert = WTHelperGetProvCertFromChain(signer, 0);
            if cert.is_null() || (*cert).pCert.is_null() {
                return false;
            }
            let mut buf = [0; 256];
            let n = CertGetNameStringW(
                (*cert).pCert,
                CERT_NAME_ATTR_TYPE,
                0,
                szOID_ORGANIZATION_NAME.cast(),
                buf.as_mut_ptr(),
                buf.len() as u32,
            ) as usize;
            n > 1
                && n <= buf.len()
                && String::from_utf16_lossy(&buf[..n - 1]) == "Microsoft Corporation"
        })();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        publisher
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
static STOP: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn on_control(event: u32) -> i32 {
    if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        STOP.store(true, Ordering::Relaxed);
        1
    } else {
        0
    }
}
pub struct InterruptGuard;
impl InterruptGuard {
    pub fn install() -> Result<Self> {
        STOP.store(false, Ordering::Relaxed);
        // SAFETY: static callback touches only an atomic flag and has the Win32 ABI.
        if unsafe { SetConsoleCtrlHandler(Some(on_control), 1) } == 0 {
            return Err(err());
        }
        Ok(Self)
    }
}
impl Drop for InterruptGuard {
    fn drop(&mut self) {
        // SAFETY: unregister the same static callback after the deployment terminates.
        unsafe {
            SetConsoleCtrlHandler(Some(on_control), 0);
        }
    }
}
pub fn set_stop(stop: bool) {
    STOP.store(stop, Ordering::Relaxed);
}
pub fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}
pub fn checkpoint() -> Result<()> {
    if stopped() {
        return Err(Failure {
            code: 130,
            stage: "windows",
            reason: "windows.cancelled",
            message: "已在步骤边界停止，请先检查任务与实例状态",
        });
    }
    Ok(())
}

pub fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() > 4096 {
        return Err(err());
    }
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads the bounded input synchronously, allocating output with LocalAlloc.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &data,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            crate::diagnostics::mark("os.error", Some(GetLastError().into()));
            return Err(err());
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = bytes.to_vec();
        bytes.fill(0);
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
pub fn taskbar_identity() {
    // SAFETY: fixed NUL-terminated application ID, set before the first GUI window.
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(windows_sys::core::w!("wslctl.Windows.Wizard"));
    }
}
pub fn window_icons(handle: isize) -> bool {
    use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};
    let window = handle as HWND;
    // SAFETY: only message the current process's Slint window on its UI thread.
    // Resource 1 is the EXE icon group. Shared handles live until process exit.
    unsafe {
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(window, &mut pid);
        if pid != GetCurrentProcessId() || tid != GetCurrentThreadId() {
            return false;
        }
        let module = GetModuleHandleW(null_mut());
        if module.is_null() {
            return false;
        }
        for (kind, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let side = GetSystemMetrics(size);
            let icon = LoadImageW(
                module,
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                side,
                side,
                LR_SHARED,
            );
            if icon.is_null() {
                return false;
            }
            SendMessageW(window, WM_SETICON, kind as usize, icon as isize);
            if SendMessageW(window, WM_GETICON, kind as usize, 0) != icon as isize {
                return false;
            }
        }
        true
    }
}
pub fn select_directory(owner: isize) -> Result<Option<String>> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    let mut path = vec![0u16; 32768];
    let mut display = [0u16; 260];
    // SAFETY: modal call on the GUI thread. The buffers remain live until
    // return, the PIDL is shell allocated and COM calls are balanced.
    unsafe {
        let sta = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let info = BROWSEINFOW {
            hwndOwner: owner as HWND,
            pszDisplayName: display.as_mut_ptr(),
            lpszTitle: windows_sys::core::w!("请选择本地磁盘上的空目录"),
            ulFlags: BIF_RETURNONLYFSDIRS
                | BIF_NONEWFOLDERBUTTON
                | if sta { BIF_NEWDIALOGSTYLE } else { 0 },
            ..Default::default()
        };
        let pidl = SHBrowseForFolderW(&info);
        let result = if pidl.is_null() {
            Ok(None)
        } else {
            let ok =
                SHGetPathFromIDListEx(pidl, path.as_mut_ptr(), path.len() as u32, GPFIDL_DEFAULT);
            CoTaskMemFree(pidl.cast());
            if ok == 0 {
                Err(err())
            } else {
                path.iter()
                    .position(|ch| *ch == 0)
                    .and_then(|i| String::from_utf16(&path[..i]).ok())
                    .map(Some)
                    .ok_or_else(err)
            }
        };
        if sta {
            CoUninitialize();
        }
        result
    }
}
pub fn select_msi(owner: isize) -> Result<Option<String>> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as HWND,
        lpstrFilter: windows_sys::core::w!("WSL x64 MSI\0*.msi\0"),
        lpstrTitle: windows_sys::core::w!("选择 Microsoft WSL x64 安装包"),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    // SAFETY: synchronous call on the owning GUI thread. The writable buffer
    // and double-NUL-terminated filter outlive the native file dialog.
    unsafe {
        if GetOpenFileNameW(&mut dialog) == 0 {
            return if CommDlgExtendedError() == 0 {
                Ok(None)
            } else {
                Err(err())
            };
        }
    }
    let len = buffer.iter().position(|n| *n == 0).ok_or_else(err)?;
    String::from_utf16(&buffer[..len])
        .map(Some)
        .map_err(|_| err())
}
pub fn open_folder(dir: &Path) -> Result<()> {
    let path = wide(dir.as_os_str());
    // SAFETY: validated local report directory, no command interpreter or extra arguments.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::core::w!("open"),
            path.as_ptr(),
            null_mut(),
            null_mut(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        return Err(err());
    }
    Ok(())
}

/// Use the profile of the Windows token, never an inherited USERPROFILE value.
pub(super) fn profile() -> Result<PathBuf> {
    // SAFETY: the shell returns a CoTaskMem-allocated wide string for this token.
    unsafe {
        let mut out = null_mut();
        if SHGetKnownFolderPath(&FOLDERID_Profile, 0, null_mut(), &mut out) != 0 || out.is_null() {
            return Err(err());
        }
        let path = PathBuf::from(read_wide(out));
        CoTaskMemFree(out.cast());
        Ok(path)
    }
}

/// Set a protected, inheritable DACL at creation, before any private bytes exist.
pub(super) fn private_directory(path: &Path, owner: &str) -> Result<()> {
    use windows_sys::Win32::Security::Authorization::*;
    if owner != sid()? {
        return Err(err());
    }
    let spec = wide(format!("O:{owner}D:P(A;OICI;FA;;;{owner})").as_ref());
    let path = wide(path.as_os_str());
    // SAFETY: the descriptor remains live throughout CreateDirectoryW and is freed once.
    unsafe {
        let mut sd = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            spec.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return Err(err());
        }
        let attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let ok = CreateDirectoryW(path.as_ptr(), &attrs);
        LocalFree(sd);
        if ok == 0 {
            return Err(err());
        }
    }
    Ok(())
}

/// Reject inherited access for other principals, hard links and reparse points.
/// The file handle stays open from this check through the read or write.
pub(super) fn private_handle(file: &std::fs::File, account: &str, directory: bool) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::*;
    let h = file.as_raw_handle();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: GetSecurityInfo returns the DACL and owner inside a single allocated
    // security descriptor. Query them only while the descriptor is alive.
    unsafe {
        if GetFileInformationByHandle(h, &mut info) == 0
            || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
            || (!directory && info.nNumberOfLinks != 1)
        {
            return false;
        }
        let mut sd = null_mut();
        let mut acl = null_mut();
        let mut owner = null_mut();
        if GetSecurityInfo(
            h,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let is_user = |p: PSID| {
            let mut s = null_mut();
            if p.is_null() || ConvertSidToStringSidW(p, &mut s) == 0 {
                return false;
            }
            let ok = read_wide(s) == account;
            LocalFree(s.cast());
            ok
        };
        let mut ace = null_mut();
        let valid = !owner.is_null()
            && (is_user(owner) || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0)
            && !acl.is_null()
            && IsValidAcl(acl) != 0
            && (*acl).AceCount == 1
            && GetAce(acl, 0, &mut ace) != 0
            && !ace.is_null()
            && {
                let a = ace.cast::<ACCESS_ALLOWED_ACE>();
                // ACCESS_ALLOWED_ACE_TYPE is 0. The SID begins at SidStart.
                (*a).Header.AceType == 0
                    && (*a).Header.AceSize >= 16
                    && (*a).Header.AceFlags & (INHERIT_ONLY_ACE | NO_PROPAGATE_INHERIT_ACE) as u8
                        == 0
                    && (*a).Mask & FILE_ALL_ACCESS == FILE_ALL_ACCESS
                    && (!directory || (*a).Header.AceFlags & 3 == 3)
                    && is_user(std::ptr::addr_of_mut!((*a).SidStart).cast())
            };
        LocalFree(sd);
        valid
    }
}
