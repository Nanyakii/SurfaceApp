//! Native SurfaceDTX window detector + WPF UIAutomation inner-text reader +
//! Native Win32 process termination for Plano B (ZERO PowerShell / taskkill!).

use crate::from_wide_slice;
use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{CloseHandle, SysFreeString, SysStringLen, BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};

#[derive(Debug, Clone)]
pub struct PopupInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub exe_name: String,
    pub title: String,
    pub class_name: String,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    /// Combined Win32 title + WPF UIAutomation inner control text
    pub full_text: String,
}

/// Finds the first running PID matching `exe_name_lower` (e.g. `"surfacedtx.exe"`).
pub fn find_process_pid(exe_name_lower: &str) -> Option<u32> {
    if exe_name_lower.is_empty() {
        return None;
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return None;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let exe = from_wide_slice(&pe.szExeFile).to_ascii_lowercase();
                if exe == exe_name_lower {
                    found = Some(pe.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

fn process_exe_name_lower(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hp.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(hp);
        if ok == 0 || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        std::path::Path::new(&full)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase())
    }
}

struct EnumCtx {
    target_title: String,
    expected_dtx_pid: Option<u32>,
    found: Option<PopupInfo>,
}

/// Find a visible top-level window matching `target_title` (default: "SurfaceDTX")
/// AND verified to belong to `SurfaceDTX.exe` (prevents spoofing / false-positive GTX disable!).
pub fn find_visible_popup(target_title: &str, read_wpf_controls: bool) -> Option<PopupInfo> {
    let trimmed = target_title.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctx = EnumCtx {
        target_title: trimmed.to_ascii_lowercase(),
        expected_dtx_pid: None,
        found: None,
    };

    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut EnumCtx);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut tbuf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32);
        if tlen <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&tbuf[..tlen as usize]);
        if !title.to_ascii_lowercase().contains(&ctx.target_title) {
            return 1;
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return 1;
        }
        let exe_name = if let Some(name) = process_exe_name_lower(pid) {
            if name != "surfacedtx.exe" {
                return 1;
            }
            name
        } else {
            // Fallback for elevated/protected SurfaceDTX.exe when called non-elevated
            let dtx_pid = *ctx
                .expected_dtx_pid
                .get_or_insert_with(|| find_process_pid("surfacedtx.exe").unwrap_or(0));
            if dtx_pid == 0 || pid != dtx_pid {
                return 1;
            }
            "surfacedtx.exe".to_string()
        };

        let mut cbuf = [0u16; 256];
        let clen = GetClassNameW(hwnd, cbuf.as_mut_ptr(), cbuf.len() as i32);
        let class_name = if clen > 0 {
            String::from_utf16_lossy(&cbuf[..clen as usize])
        } else {
            String::new()
        };

        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetWindowRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        // Ignore invisible 0x0 helper HWNDs
        if w <= 2 || h <= 2 {
            return 1;
        }

        ctx.found = Some(PopupInfo {
            hwnd: hwnd as isize,
            pid,
            exe_name,
            title: title.clone(),
            class_name,
            width: w,
            height: h,
            x: rc.left,
            y: rc.top,
            full_text: title,
        });
        0 // stop enumeration
    }

    unsafe {
        EnumWindows(Some(cb), &mut ctx as *mut EnumCtx as LPARAM);
    }

    if let Some(mut info) = ctx.found {
        if read_wpf_controls {
            let inner = read_wpf_window_text(info.hwnd as HWND);
            if !inner.is_empty() {
                info.full_text = format!("{} | {}", info.title, inner);
            }
        }
        Some(info)
    } else {
        None
    }
}

/// Seconds since last keyboard/mouse input.
pub fn idle_seconds() -> u64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii) != 0 {
            let now = GetTickCount64() as u32;
            let diff_ms = now.wrapping_sub(lii.dwTime);
            (diff_ms / 1000) as u64
        } else {
            0
        }
    }
}

/// Native Win32 process killer for Plano B (ZERO taskkill.exe / PowerShell!).
pub fn kill_processes_by_names(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let targets: Vec<String> = names
        .iter()
        .map(|s| {
            let lower = s.trim().to_ascii_lowercase();
            if lower.ends_with(".exe") {
                lower
            } else {
                format!("{lower}.exe")
            }
        })
        .filter(|s| s.len() > 4)
        .collect();

    let self_pid = unsafe { GetCurrentProcessId() };
    let mut killed = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return killed;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                if pe.th32ProcessID != self_pid {
                    let exe = from_wide_slice(&pe.szExeFile).to_ascii_lowercase();
                    if targets.iter().any(|t| *t == exe) {
                        let hp = OpenProcess(PROCESS_TERMINATE, 0, pe.th32ProcessID);
                        if !hp.is_null() {
                            if TerminateProcess(hp, 1) != 0 {
                                killed.push(format!("{exe} (PID {})", pe.th32ProcessID));
                            }
                            CloseHandle(hp);
                        }
                    }
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    killed
}

// =========================================================================
// Native COM IUIAutomation reader for WPF SurfaceDTX popups!
// Fixes SurfaceApp v0.2.0's bug where GetWindowTextW couldn't read WPF text.
// =========================================================================

// CLSID_CUIAutomation = {ff48dba4-60ef-4201-aa87-54103eef594e}
const CLSID_CUI_AUTOMATION: GUID = GUID {
    data1: 0xff48_dba4,
    data2: 0x60ef,
    data3: 0x4201,
    data4: [0xaa, 0x87, 0x54, 0x10, 0x3e, 0xef, 0x59, 0x4e],
};

// IID_IUIAutomation = {30cbe57d-d9d0-452a-ab13-7ac5ac4825ee}
const IID_IUI_AUTOMATION: GUID = GUID {
    data1: 0x30cb_e57d,
    data2: 0xd9d0,
    data3: 0x452a,
    data4: [0xab, 0x13, 0x7a, 0xc5, 0xac, 0x48, 0x25, 0xee],
};

const TREE_SCOPE_SUBTREE: i32 = 7;

#[inline]
unsafe fn com_vtable_fn(obj: *mut c_void, slot: usize) -> *const c_void {
    let vtbl = *(obj as *const *const *const c_void);
    *vtbl.add(slot)
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(com_vtable_fn(obj, 2));
        f(obj);
    }
}

/// Reads visible text names inside a WPF / Win32 window via native IUIAutomation COM.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn read_wpf_window_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
        let did_init = hr_init == 0 || hr_init == 1; // S_OK or S_FALSE

        let mut uia: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_CUI_AUTOMATION,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IUI_AUTOMATION,
            &mut uia,
        );
        if hr != 0 || uia.is_null() {
            if did_init {
                CoUninitialize();
            }
            return String::new();
        }

        let mut parts: Vec<String> = Vec::new();

        // Slot 6: IUIAutomation::ElementFromHandle(HWND, IUIAutomationElement**)
        let fn_from_hwnd: unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> i32 =
            std::mem::transmute(com_vtable_fn(uia, 6));
        // Slot 21: IUIAutomation::CreateTrueCondition(IUIAutomationCondition**)
        let fn_true_cond: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(com_vtable_fn(uia, 21));

        let mut root: *mut c_void = std::ptr::null_mut();
        let mut cond: *mut c_void = std::ptr::null_mut();

        if fn_from_hwnd(uia, hwnd, &mut root) == 0
            && !root.is_null()
            && fn_true_cond(uia, &mut cond) == 0
            && !cond.is_null()
        {
            // Slot 6 on IUIAutomationElement: FindAll(TreeScope, IUIAutomationCondition*, IUIAutomationElementArray**)
            let fn_find_all: unsafe extern "system" fn(
                *mut c_void,
                i32,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(com_vtable_fn(root, 6));

            let mut arr: *mut c_void = std::ptr::null_mut();
            if fn_find_all(root, TREE_SCOPE_SUBTREE, cond, &mut arr) == 0 && !arr.is_null() {
                // IUIAutomationElementArray: slot 3 = get_Length, slot 4 = GetElement
                let fn_len: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
                    std::mem::transmute(com_vtable_fn(arr, 3));
                let fn_get: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
                    std::mem::transmute(com_vtable_fn(arr, 4));

                let mut count: i32 = 0;
                if fn_len(arr, &mut count) == 0 {
                    let cap = count.clamp(0, 64);
                    for i in 0..cap {
                        let mut el: *mut c_void = std::ptr::null_mut();
                        if fn_get(arr, i, &mut el) == 0 && !el.is_null() {
                            // Slot 23 on IUIAutomationElement: get_CurrentName(BSTR*)
                            let fn_name: unsafe extern "system" fn(
                                *mut c_void,
                                *mut *mut u16,
                            ) -> i32 = std::mem::transmute(com_vtable_fn(el, 23));
                            let mut bstr: *mut u16 = std::ptr::null_mut();
                            if fn_name(el, &mut bstr) == 0 && !bstr.is_null() {
                                let slen = SysStringLen(bstr) as usize;
                                if slen > 0 {
                                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(
                                        bstr, slen,
                                    ));
                                    let trimmed = s.trim();
                                    if !trimmed.is_empty()
                                        && !parts.iter().any(|p| p == trimmed)
                                    {
                                        parts.push(trimmed.to_string());
                                    }
                                }
                                SysFreeString(bstr);
                            }
                            com_release(el);
                        }
                    }
                }
                com_release(arr);
            }
        }

        com_release(cond);
        com_release(root);
        com_release(uia);
        if did_init {
            CoUninitialize();
        }
        parts.join(" | ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_visible_popup_rejects_empty_title() {
        assert!(find_visible_popup("", false).is_none());
        assert!(find_visible_popup("   ", false).is_none());
    }
}
