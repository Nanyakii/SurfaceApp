pub mod api;
pub mod battery;
pub mod compat;
pub mod config;
pub mod desktop_cap;
pub mod display;
pub mod dtx;
pub mod gaming;
pub mod god;
pub mod gpu_prefs;
pub mod gtx;
pub mod install;
pub mod kbd_led;
pub mod log;
pub mod power;
pub mod proc_mem;
pub mod screen_off;
pub mod vdisplay;
pub mod vive;

pub const APP_VERSION: &str = "0.6.5";

/// Approximate Unix epoch seconds of the most recent system boot (`now - GetTickCount64()`).
pub fn current_boot_epoch_secs() -> u64 {
    let now = config::unix_now_secs();
    let uptime_s = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    now.saturating_sub(uptime_s)
}

/// Convert a Rust &str to a null-terminated UTF-16 Vec<u16>.
pub fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

/// Convert a null-terminated UTF-16 slice to a Rust String.
pub fn from_wide_slice(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Check if the current process is running with Administrator privileges.
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elev as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

/// Copy a UTF-8 string to the Windows clipboard via pure Win32 API (no extra crate).
pub fn copy_to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    let wide = to_wide(text);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        let ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
        if !ok {
            GlobalFree(hmem);
        }
        CloseClipboard();
        ok
    }
}

/// Launch a file, URL, or Windows ms-settings URI via ShellExecuteW (no cmd.exe flash).
pub fn shell_open(target: &str, args: Option<&str>, run_as_admin: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = to_wide(if run_as_admin { "runas" } else { "open" });
    let file = to_wide(target);
    let params = args.map(to_wide);
    let params_ptr = params
        .as_ref()
        .map(|v| v.as_ptr())
        .unwrap_or(std::ptr::null());

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params_ptr,
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;

    if res > 32 {
        Ok(())
    } else {
        Err(format!("Não foi possível abrir '{target}' (código {res})"))
    }
}

/// Relaunch the current executable with UAC elevation ("runas").
pub fn relaunch_as_admin(extra_args: Option<&str>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy();
    shell_open(&exe_str, extra_args, true)
}

// =========================================================================
// Shared Native Win32 Registry Helpers (zero overhead, clean error handling)
// =========================================================================

pub mod reg {
    use crate::{from_wide_slice, to_wide};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Root {
        Hkcu,
        Hklm,
    }

    impl Root {
        fn raw(self) -> HKEY {
            match self {
                Root::Hkcu => HKEY_CURRENT_USER,
                Root::Hklm => HKEY_LOCAL_MACHINE,
            }
        }
    }

    pub fn key_exists(root: Root, subkey: &str) -> bool {
        let k = to_wide(subkey);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root.raw(), k.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) == 0 {
                RegCloseKey(h);
                true
            } else {
                false
            }
        }
    }

    pub fn read_dword(root: Root, subkey: &str, name: &str) -> Option<u32> {
        let k = to_wide(subkey);
        let n = to_wide(name);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root.raw(), k.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) != 0 {
                return None;
            }
            let mut val: u32 = 0;
            let mut sz: u32 = 4;
            let mut ty: u32 = 0;
            let rc = RegQueryValueExW(
                h,
                n.as_ptr(),
                std::ptr::null(),
                &mut ty,
                &mut val as *mut u32 as *mut u8,
                &mut sz,
            );
            RegCloseKey(h);
            if rc == 0 && ty == REG_DWORD {
                Some(val)
            } else {
                None
            }
        }
    }

    pub fn write_dword(root: Root, subkey: &str, name: &str, val: u32) -> Result<(), u32> {
        let k = to_wide(subkey);
        let n = to_wide(name);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            let mut disp: u32 = 0;
            let rc = RegCreateKeyExW(
                root.raw(),
                k.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                &mut disp,
            );
            if rc != 0 {
                return Err(rc);
            }
            let rc2 = RegSetValueExW(
                h,
                n.as_ptr(),
                0,
                REG_DWORD,
                &val as *const u32 as *const u8,
                4,
            );
            RegCloseKey(h);
            if rc2 == 0 { Ok(()) } else { Err(rc2) }
        }
    }

    pub fn read_sz(root: Root, subkey: &str, name: &str) -> Option<String> {
        let k = to_wide(subkey);
        let n = to_wide(name);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root.raw(), k.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) != 0 {
                return None;
            }
            let mut sz: u32 = 0;
            let mut ty: u32 = 0;
            let rc0 = RegQueryValueExW(
                h,
                n.as_ptr(),
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut sz,
            );
            if rc0 != 0 || sz < 2 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
                RegCloseKey(h);
                return None;
            }
            let mut buf = vec![0u8; sz as usize];
            let rc = RegQueryValueExW(
                h,
                n.as_ptr(),
                std::ptr::null(),
                &mut ty,
                buf.as_mut_ptr(),
                &mut sz,
            );
            RegCloseKey(h);
            if rc == 0 && sz >= 2 && (ty == REG_SZ || ty == REG_EXPAND_SZ) {
                let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (sz as usize) / 2);
                Some(from_wide_slice(u16s))
            } else {
                None
            }
        }
    }

    pub fn write_sz(root: Root, subkey: &str, name: &str, val: &str) -> Result<(), u32> {
        let k = to_wide(subkey);
        let n = to_wide(name);
        let v = to_wide(val);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            let mut disp: u32 = 0;
            let rc = RegCreateKeyExW(
                root.raw(),
                k.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut h,
                &mut disp,
            );
            if rc != 0 {
                return Err(rc);
            }
            let rc2 = RegSetValueExW(
                h,
                n.as_ptr(),
                0,
                REG_SZ,
                v.as_ptr() as *const u8,
                (v.len() * 2) as u32,
            );
            RegCloseKey(h);
            if rc2 == 0 { Ok(()) } else { Err(rc2) }
        }
    }

    pub fn delete_value(root: Root, subkey: &str, name: &str) -> Result<(), u32> {
        let k = to_wide(subkey);
        let n = to_wide(name);
        unsafe {
            let mut h: HKEY = std::ptr::null_mut();
            let rc = RegOpenKeyExW(root.raw(), k.as_ptr(), 0, KEY_SET_VALUE, &mut h);
            if rc != 0 {
                return Err(rc);
            }
            let rc2 = RegDeleteValueW(h, n.as_ptr());
            RegCloseKey(h);
            if rc2 == 0 { Ok(()) } else { Err(rc2) }
        }
    }

    pub fn delete_tree(root: Root, subkey: &str) -> Result<(), u32> {
        let k = to_wide(subkey);
        unsafe {
            let rc = RegDeleteTreeW(root.raw(), k.as_ptr());
            if rc == 0 { Ok(()) } else { Err(rc) }
        }
    }
}
