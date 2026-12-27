#![windows_subsystem = "windows"]

mod app;
mod model3d;
mod theme;

use eframe::egui;
use surfaceapp_core::{desktop_cap, install, log, to_wide, APP_VERSION};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HWND,
};
use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowLongPtrW, MessageBoxW, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    SW_RESTORE, WS_EX_LAYERED,
};

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
const DWMWCP_ROUND: i32 = 2;
const DWMSBT_NONE: i32 = 1;
const DWMSBT_MAINWINDOW: i32 = 2;
const DWMSBT_TABBEDWINDOW: i32 = 4;

static LAST_TRANSPARENCY_ON: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn refresh_windows_transparency() -> bool {
    let val = unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let value = to_wide("EnableTransparency");
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            false
        } else {
            let mut data: u32 = 0;
            let mut data_len = std::mem::size_of::<u32>() as u32;
            let mut reg_type: u32 = 0;
            let ok = RegQueryValueExW(
                hkey,
                value.as_ptr(),
                std::ptr::null(),
                &mut reg_type,
                &mut data as *mut u32 as *mut u8,
                &mut data_len,
            ) == 0;
            RegCloseKey(hkey);
            ok && reg_type == REG_DWORD && data != 0
        }
    };
    LAST_TRANSPARENCY_ON.store(val, std::sync::atomic::Ordering::Relaxed);
    val
}

pub fn windows_transparency_enabled() -> bool {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        refresh_windows_transparency();
    });
    LAST_TRANSPARENCY_ON.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn main_window_title() -> String {
    format!("SurfaceApp v{APP_VERSION} — Surface Book 3")
}

pub fn find_main_hwnd() -> HWND {
    let title = to_wide(&main_window_title());
    unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) }
}

fn show_msg(title: &str, body: &str, error: bool) {
    let t = to_wide(title);
    let b = to_wide(body);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            b.as_ptr(),
            t.as_ptr(),
            MB_OK | if error { MB_ICONERROR } else { MB_ICONINFORMATION },
        );
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn apply_win11_backdrop_to_hwnd(hwnd: HWND, dark: bool) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &val as *const _ as *const _,
            4,
        );
        let corner: i32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            4,
        );
        // Unified Fluent 2 dark/light titlebar & crisp border matching suite
        let caption_color: u32 = if dark {
            0x001C_1C1C // COLORREF 0x00BBGGRR (#1C1C1C)
        } else {
            0x00F5_EFEC // rgb(236, 239, 245)
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &caption_color as *const _ as *const _,
            4,
        );
        let border_color: u32 = if dark {
            0x0038_3838 // #383838
        } else {
            0x00D6_D0CE
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_color as *const _ as *const _,
            4,
        );

        let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if (cur_ex & (WS_EX_LAYERED as isize)) != 0 {
            let _ = SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, cur_ex & !(WS_EX_LAYERED as isize));
        }
        if refresh_windows_transparency() {
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let sb: i32 = DWMSBT_TABBEDWINDOW;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &sb as *const _ as *const _,
                4,
            );
        } else {
            // EnableTransparency=0 -> 100% solid opaque Fluent 2 surface (no WS_EX_LAYERED alpha).
            let margins = MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 1,
                cyBottomHeight: 0,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let sb: i32 = DWMSBT_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &sb as *const _ as *const _,
                4,
            );
        }
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn set_win11_backdrop_suspended(hwnd: HWND, dark: bool, suspended: bool) {
    if hwnd.is_null() {
        return;
    }
    if suspended || !refresh_windows_transparency() {
        unsafe {
            let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (cur_ex & (WS_EX_LAYERED as isize)) != 0 {
                let _ = SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, cur_ex & !(WS_EX_LAYERED as isize));
            }
            let margins = MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 1,
                cyBottomHeight: 0,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let sb: i32 = DWMSBT_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &sb as *const _ as *const _,
                4,
            );
        }
        let _ = dark;
    } else {
        apply_win11_backdrop_to_hwnd(hwnd, dark);
    }
}

#[allow(dead_code)]
fn _keep_dwm_const_used() -> i32 {
    DWMSBT_MAINWINDOW
}

pub fn is_session_zero() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn ProcessIdToSessionId(dw_process_id: u32, p_session_id: *mut u32) -> i32;
    }
    unsafe {
        let mut sid: u32 = 0;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) != 0 && sid == 0
    }
}

pub fn init_main_window_effects(dark: bool, live_capture: bool, allow_capture: bool) -> bool {
    let hwnd = find_main_hwnd();
    if hwnd.is_null() {
        return false;
    }
    if allow_capture {
        apply_win11_backdrop_to_hwnd(hwnd, dark);
    } else {
        // Start solid first; Wintoys-style lazy backdrop applies 110ms after initial paint.
        apply_win11_backdrop_to_hwnd(hwnd, dark);
        set_win11_backdrop_suspended(hwnd, dark, true);
    }
    if !allow_capture {
        let _ = desktop_cap::set_window_exclude_from_capture(hwnd as isize, live_capture);
    }
    true
}

pub fn set_live_capture_affinity(enable: bool, allow_capture: bool) {
    if allow_capture {
        return;
    }
    let hwnd = find_main_hwnd();
    if !hwnd.is_null() {
        let _ = desktop_cap::set_window_exclude_from_capture(hwnd as isize, enable);
    }
}

#[allow(dead_code)]
pub fn enable_win11_dark_frame(dark: bool) {
    let hwnd = find_main_hwnd();
    if !hwnd.is_null() {
        apply_win11_backdrop_to_hwnd(hwnd, dark);
    }
}

/// Generate a crisp 64x64 RGBA macOS-style rounded tile icon with the Windows 11 4-pane logo!
fn generate_window_icon() -> egui::IconData {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded square SDF (radius 14)
            let half = 30.0_f32;
            let r = 13.0_f32;
            let dx = (fx - 32.0).abs() - (half - r);
            let dy = (fy - 32.0).abs() - (half - r);
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            if dist > 0.8 {
                continue;
            }
            let alpha = ((0.8 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            // Deep macOS slate gradient tile background
            let t = y as f32 / 64.0;
            let mut cr = (24.0 + (1.0 - t) * 14.0) as u8;
            let mut cg = (30.0 + (1.0 - t) * 18.0) as u8;
            let mut cb = (44.0 + (1.0 - t) * 26.0) as u8;

            // Subtle 1px top highlight border
            if dist > -1.4 {
                cr = cr.saturating_add(36);
                cg = cg.saturating_add(40);
                cb = cb.saturating_add(48);
            }

            // Crisp 4-pane Windows 11 logo centered inside (x,y in 16..48, gap 30..34)
            if (16..48).contains(&x) && (16..48).contains(&y) && !(30..34).contains(&x) && !(30..34).contains(&y) {
                let left = x < 30;
                let top = y < 30;
                let (wr, wg, wb) = match (left, top) {
                    (true, true) => (82, 198, 255),
                    (false, true) => (52, 170, 255),
                    (true, false) => (36, 148, 245),
                    (false, false) => (18, 120, 224),
                };
                cr = wr;
                cg = wg;
                cb = wb;
            }

            rgba[idx] = cr;
            rgba[idx + 1] = cg;
            rgba[idx + 2] = cb;
            rgba[idx + 3] = alpha;
        }
    }
    egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let silent = args.iter().any(|a| a == "--silent" || a == "--quiet") || is_session_zero();
    let mut cmd_install = false;
    let mut cmd_uninstall = false;
    let mut target_user: Option<String> = None;
    let mut allow_capture = false;
    let mut quit_after_ms: Option<u64> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--install" => cmd_install = true,
            "--uninstall" => cmd_uninstall = true,
            "--allow-capture" => allow_capture = true,
            "--user" => {
                if i + 1 < args.len() {
                    target_user = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--quit-after-ms" => {
                if i + 1 < args.len() {
                    quit_after_ms = args[i + 1].parse::<u64>().ok();
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    if cmd_install {
        if !surfaceapp_core::is_elevated() {
            if silent {
                let msg = "Permissão de administrador necessária para instalar.";
                log::append("INSTALADOR", msg);
                eprintln!("{msg}");
                std::process::exit(5);
            }
            if surfaceapp_core::relaunch_as_admin(Some("--install")).is_err() {
                show_msg("SurfaceApp", "Permissão de administrador necessária para instalar.", true);
            }
            return;
        }
        match install::install_all_for_user(target_user.as_deref(), |_| {}) {
            Ok(msg) => {
                if silent {
                    println!("{msg}");
                } else {
                    show_msg(&format!("SurfaceApp v{APP_VERSION} — Instalado"), &msg, false);
                }
                std::process::exit(0);
            }
            Err(e) => {
                log::append("INSTALADOR", &format!("Falha na instalação: {e}"));
                if silent {
                    eprintln!("Falha na instalação: {e}");
                } else {
                    show_msg("SurfaceApp — Erro na instalação", &e, true);
                }
                std::process::exit(1);
            }
        }
    }

    if cmd_uninstall {
        if !surfaceapp_core::is_elevated() {
            if silent {
                let msg = "Permissão de administrador necessária para desinstalar.";
                log::append("INSTALADOR", msg);
                eprintln!("{msg}");
                std::process::exit(5);
            }
            if surfaceapp_core::relaunch_as_admin(Some("--uninstall")).is_err() {
                show_msg("SurfaceApp", "Permissão de administrador necessária para desinstalar.", true);
            }
            return;
        }
        match install::uninstall_all(|_| {}) {
            Ok(msg) => {
                if silent {
                    println!("{msg}");
                } else {
                    show_msg("SurfaceApp — Desinstalado", &msg, false);
                }
                std::process::exit(0);
            }
            Err(e) => {
                log::append("INSTALADOR", &format!("Falha na desinstalação: {e}"));
                if silent {
                    eprintln!("Falha na desinstalação: {e}");
                } else {
                    show_msg("SurfaceApp — Erro ao desinstalar", &e, true);
                }
                std::process::exit(1);
            }
        }
    }

    // Single-instance named mutex for the GUI (also handle ERROR_ACCESS_DENIED when an elevated instance owns it)
    let title = main_window_title();
    let mname = to_wide(r"Local\SurfaceAppGui-SingleInstance-Mutex");
    let hmutex = unsafe { CreateMutexW(std::ptr::null(), 0, mname.as_ptr()) };
    let last_err = unsafe { GetLastError() };
    if (hmutex.is_null() && last_err == ERROR_ACCESS_DENIED)
        || (!hmutex.is_null() && last_err == ERROR_ALREADY_EXISTS)
    {
        let existing = find_main_hwnd();
        if !existing.is_null() {
            unsafe {
                let _ = ShowWindow(existing, SW_RESTORE);
                let _ = SetForegroundWindow(existing);
            }
        }
        if !hmutex.is_null() {
            unsafe { CloseHandle(hmutex) };
        }
        return;
    }

    // Load Config once and pass directly into SurfaceGuiApp (window effects are applied on frame 1)
    let cfg = surfaceapp_core::config::Config::load();
    let transparency_on = windows_transparency_enabled();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(&title)
        .with_icon(std::sync::Arc::new(generate_window_icon()))
        .with_inner_size([1120.0, 740.0])
        .with_min_inner_size([880.0, 600.0]);
    if transparency_on {
        viewport = viewport.with_transparent(true);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    if let Err(e) = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| Ok(Box::new(app::SurfaceGuiApp::new(cc, cfg, allow_capture, quit_after_ms)))),
    ) {
        log::append("GUI", &format!("Falha ao abrir interface: {e}"));
        if silent {
            eprintln!("Falha ao abrir interface: {e}");
            if !hmutex.is_null() {
                unsafe { CloseHandle(hmutex) };
            }
            std::process::exit(1);
        }
        show_msg("SurfaceApp — Erro gráfico", &format!("Não foi possível abrir a interface:\n{e}"), true);
    }
    if !hmutex.is_null() {
        unsafe { CloseHandle(hmutex) };
    }
}
