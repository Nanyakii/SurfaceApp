//! Live Desktop Capture (including Steam Wallpaper Engine / WorkerW) without self-recursion.
//! - Calls `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` on SurfaceApp's main HWND
//!   so DWM + `GetDC(NULL)` excludes SurfaceApp itself and captures the underlying desktop +
//!   animated Wallpaper Engine (`wallpaper64.exe`).
//! - Falls back to `WorkerW` / `Progman` `PrintWindow(PW_RENDERFULLCONTENT)` if self-exclusion
//!   is unavailable.
//! - Downscales via `SetStretchBltMode(HALFTONE)` + `StretchBlt` into a 3:2 RGBA8888 buffer.

use crate::to_wide;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
    ReleaseDC, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetSystemMetrics, GetWindowRect,
    IsWindowVisible, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

const WDA_NONE: u32 = 0x0000_0000;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;
#[allow(dead_code)]
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

#[link(name = "user32")]
extern "system" {
    fn SetWindowDisplayAffinity(hwnd: HWND, dwAffinity: u32) -> BOOL;
    fn PrintWindow(hwnd: HWND, hdcBlt: HDC, nFlags: u32) -> BOOL;
}

static SELF_EXCLUDE_ATTEMPTED: AtomicBool = AtomicBool::new(false);
static SELF_EXCLUDED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone)]
pub struct DesktopFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Excludes or includes `hwnd` (SurfaceApp's own window) from desktop capture.
/// When excluded, projecting the desktop onto the 3D screen avoids infinite self-recursion;
/// when disabled (`exclude = false`), tools like Lightshot can screenshot SurfaceApp again.
pub fn set_window_exclude_from_capture(hwnd: isize, exclude: bool) -> bool {
    if hwnd == 0 {
        return false;
    }
    SELF_EXCLUDE_ATTEMPTED.store(true, Ordering::Release);
    let affinity = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let ok = unsafe { SetWindowDisplayAffinity(hwnd as HWND, affinity) != 0 };
    SELF_EXCLUDED.store(exclude && ok, Ordering::Release);
    ok
}

pub fn exclude_window_from_capture(hwnd: isize) -> bool {
    set_window_exclude_from_capture(hwnd, true)
}

pub fn is_self_exclude_attempted() -> bool {
    SELF_EXCLUDE_ATTEMPTED.load(Ordering::Acquire)
}

pub fn is_self_excluded_from_capture() -> bool {
    SELF_EXCLUDED.load(Ordering::Acquire)
}

/// Captures the live desktop (primary 3:2 display bounds, DPI-aware physical pixels) and
/// downscales it with `HALFTONE` into an RGBA8888 `DesktopFrame` of `(target_w, target_h)`.
/// Reuses thread-local GDI scratch DIBs to avoid per-frame allocations.
pub fn capture_desktop_rgba_3_2(target_w: u32, target_h: u32) -> Option<DesktopFrame> {
    if !SELF_EXCLUDE_ATTEMPTED.load(Ordering::Acquire) {
        return None;
    }
    let tw = target_w.clamp(32, 1024);
    let th = target_h.clamp(24, 1024);

    if !SELF_EXCLUDED.load(Ordering::Acquire) {
        return None;
    }

    capture_primary_screen_dc(tw, th)
}

struct ReusableDib {
    mem_dc: HDC,
    hbm: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    w: u32,
    h: u32,
}

impl ReusableDib {
    fn new() -> Self {
        Self {
            mem_dc: std::ptr::null_mut(),
            hbm: std::ptr::null_mut(),
            old_obj: std::ptr::null_mut(),
            bits: std::ptr::null_mut(),
            w: 0,
            h: 0,
        }
    }

    unsafe fn ensure(&mut self, screen_dc: HDC, w: u32, h: u32) -> bool {
        if !self.mem_dc.is_null() && !self.hbm.is_null() && self.w == w && self.h == h {
            return true;
        }
        self.clear();
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            return false;
        }
        let Some((hbm, bits)) = create_topdown_dib(screen_dc, w, h) else {
            DeleteDC(mem_dc);
            return false;
        };
        let old_obj = SelectObject(mem_dc, hbm as HGDIOBJ);
        let _ = SetStretchBltMode(mem_dc, HALFTONE as i32);
        let mut pt = POINT { x: 0, y: 0 };
        let _ = SetBrushOrgEx(mem_dc, 0, 0, &mut pt);
        self.mem_dc = mem_dc;
        self.hbm = hbm;
        self.old_obj = old_obj;
        self.bits = bits;
        self.w = w;
        self.h = h;
        true
    }

    unsafe fn clear(&mut self) {
        if !self.mem_dc.is_null() {
            if !self.old_obj.is_null() {
                SelectObject(self.mem_dc, self.old_obj);
                self.old_obj = std::ptr::null_mut();
            }
            if !self.hbm.is_null() {
                DeleteObject(self.hbm as HGDIOBJ);
                self.hbm = std::ptr::null_mut();
            }
            DeleteDC(self.mem_dc);
            self.mem_dc = std::ptr::null_mut();
        }
        self.bits = std::ptr::null_mut();
        self.w = 0;
        self.h = 0;
    }
}

impl Drop for ReusableDib {
    fn drop(&mut self) {
        unsafe { self.clear() };
    }
}

std::thread_local! {
    static SCRATCH_DIB: std::cell::RefCell<ReusableDib> = std::cell::RefCell::new(ReusableDib::new());
}

fn physical_capture_rect(target_w: u32, target_h: u32) -> (i32, i32, i32, i32) {
    unsafe {
        let mut sx = 0i32;
        let mut sy = 0i32;
        let mut sw = GetSystemMetrics(SM_CXSCREEN);
        let mut sh = GetSystemMetrics(SM_CYSCREEN);

        if sw <= 0 || sh <= 0 {
            sx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            sy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            sw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            sh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        }

        if sw <= 0 || sh <= 0 {
            return (0, 0, 1920, 1280);
        }

        // Preserve 3:2 aspect if the active monitor is wider/taller (center-crop)
        let target_ar = target_w as f64 / target_h.max(1) as f64;
        let src_ar = sw as f64 / sh as f64;
        if (src_ar - target_ar).abs() > 0.05 {
            if src_ar > target_ar {
                let crop_w = ((sh as f64 * target_ar).round() as i32).clamp(1, sw);
                sx += (sw - crop_w) / 2;
                sw = crop_w;
            } else {
                let crop_h = ((sw as f64 / target_ar).round() as i32).clamp(1, sh);
                sy += (sh - crop_h) / 2;
                sh = crop_h;
            }
        }

        (sx, sy, sw, sh)
    }
}

unsafe fn create_topdown_dib(hdc: HDC, w: u32, h: u32) -> Option<(HBITMAP, *mut u8)> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [std::mem::zeroed()],
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbm = CreateDIBSection(
        hdc,
        &bmi,
        DIB_RGB_COLORS as u32,
        &mut bits,
        std::ptr::null_mut(),
        0,
    );
    if hbm.is_null() || bits.is_null() {
        if !hbm.is_null() {
            DeleteObject(hbm as HGDIOBJ);
        }
        return None;
    }
    Some((hbm, bits as *mut u8))
}

fn bgra_to_rgba(bgra: &[u8], w: u32, h: u32) -> DesktopFrame {
    let pixel_count = (w as usize) * (h as usize);
    let mut rgba = vec![0u8; pixel_count * 4];
    for i in 0..pixel_count {
        let idx = i * 4;
        rgba[idx] = bgra[idx + 2]; // R
        rgba[idx + 1] = bgra[idx + 1]; // G
        rgba[idx + 2] = bgra[idx]; // B
        rgba[idx + 3] = 255; // Opaque A
    }
    DesktopFrame {
        width: w,
        height: h,
        rgba,
    }
}

fn capture_primary_screen_dc(tw: u32, th: u32) -> Option<DesktopFrame> {
    let (sx, sy, sw, sh) = physical_capture_rect(tw, th);
    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let frame = SCRATCH_DIB.with(|cell| {
            let mut dib = cell.borrow_mut();
            if !dib.ensure(screen_dc, tw, th) {
                return None;
            }
            let ok = StretchBlt(
                dib.mem_dc,
                0,
                0,
                tw as i32,
                th as i32,
                screen_dc,
                sx,
                sy,
                sw,
                sh,
                SRCCOPY as u32,
            ) != 0;
            if ok {
                let _ = windows_sys::Win32::Graphics::Gdi::GdiFlush();
                let slice = std::slice::from_raw_parts(dib.bits, (tw as usize) * (th as usize) * 4);
                Some(bgra_to_rgba(slice, tw, th))
            } else {
                None
            }
        });
        ReleaseDC(std::ptr::null_mut(), screen_dc);
        frame
    }
}

/// Releases the thread-local scratch DIB when live capture is toggled off or parked.
pub fn release_capture_scratch() {
    SCRATCH_DIB.with(|cell| unsafe { cell.borrow_mut().clear() });
}

#[allow(dead_code)]
struct WorkerSearchCtx {
    worker_w: HWND,
    shelldll_class: Vec<u16>,
    worker_class: Vec<u16>,
}

#[allow(dead_code)]
unsafe extern "system" fn enum_worker_w_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let ctx = &mut *(lparam as *mut WorkerSearchCtx);
    let mut cls = [0u16; 64];
    let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if len <= 0 {
        return 1;
    }
    let name = String::from_utf16_lossy(&cls[..len as usize]);
    if name == "WorkerW" {
        let has_defview = !FindWindowExW(
            hwnd,
            std::ptr::null_mut(),
            ctx.shelldll_class.as_ptr(),
            std::ptr::null(),
        )
        .is_null();
        if !has_defview {
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rc) != 0
                && (rc.right - rc.left) >= 320
                && (rc.bottom - rc.top) >= 240
            {
                ctx.worker_w = hwnd;
                return 0;
            }
        }
    }
    let _ = &ctx.worker_class;
    1
}

#[allow(dead_code)]
fn find_desktop_wallpaper_hwnds() -> Vec<HWND> {
    let mut out = Vec::with_capacity(2);
    unsafe {
        let mut ctx = WorkerSearchCtx {
            worker_w: std::ptr::null_mut(),
            shelldll_class: to_wide("SHELLDLL_DefView"),
            worker_class: to_wide("WorkerW"),
        };
        EnumWindows(Some(enum_worker_w_cb), &mut ctx as *mut _ as LPARAM);
        if !ctx.worker_w.is_null() {
            out.push(ctx.worker_w);
        }

        let progman_cls = to_wide("Progman");
        let progman = FindWindowW(progman_cls.as_ptr(), std::ptr::null());
        if !progman.is_null() {
            out.push(progman);
        }
    }
    out
}

#[allow(dead_code)]
fn capture_progman_workerw(tw: u32, th: u32) -> Option<DesktopFrame> {
    let candidates = find_desktop_wallpaper_hwnds();
    if candidates.is_empty() {
        return None;
    }

    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }

        for hwnd in candidates {
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rc) == 0 {
                continue;
            }
            let w = (rc.right - rc.left).clamp(1, 8192);
            let h = (rc.bottom - rc.top).clamp(1, 8192);
            if w < 64 || h < 64 {
                continue;
            }

            let full_dc = CreateCompatibleDC(screen_dc);
            if full_dc.is_null() {
                continue;
            }
            let full_bmp = CreateCompatibleBitmap(screen_dc, w, h);
            if full_bmp.is_null() {
                DeleteDC(full_dc);
                continue;
            }
            let old_full = SelectObject(full_dc, full_bmp as HGDIOBJ);
            let printed = PrintWindow(hwnd, full_dc, PW_RENDERFULLCONTENT) != 0;

            let mut frame: Option<DesktopFrame> = None;
            if printed {
                let mem_dc = CreateCompatibleDC(screen_dc);
                if !mem_dc.is_null() {
                    if let Some((dib_bmp, bits_ptr)) = create_topdown_dib(screen_dc, tw, th) {
                        let old_dib = SelectObject(mem_dc, dib_bmp as HGDIOBJ);
                        let _ = SetStretchBltMode(mem_dc, HALFTONE as i32);
                        let mut pt = POINT { x: 0, y: 0 };
                        let _ = SetBrushOrgEx(mem_dc, 0, 0, &mut pt);

                        let ok = StretchBlt(
                            mem_dc,
                            0,
                            0,
                            tw as i32,
                            th as i32,
                            full_dc,
                            0,
                            0,
                            w,
                            h,
                            SRCCOPY as u32,
                        ) != 0;

                        SelectObject(mem_dc, old_dib);
                        DeleteDC(mem_dc);

                        if ok {
                            let slice = std::slice::from_raw_parts(
                                bits_ptr,
                                (tw as usize) * (th as usize) * 4,
                            );
                            let candidate = bgra_to_rgba(slice, tw, th);
                            // Ensure the window actually rendered non-empty content
                            if candidate.rgba.chunks_exact(4).any(|px| px[0] > 2 || px[1] > 2 || px[2] > 2) {
                                frame = Some(candidate);
                            }
                        }
                        DeleteObject(dib_bmp as HGDIOBJ);
                    } else {
                        DeleteDC(mem_dc);
                    }
                }
            }

            SelectObject(full_dc, old_full);
            DeleteObject(full_bmp as HGDIOBJ);
            DeleteDC(full_dc);

            if frame.is_some() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return frame;
            }
        }

        ReleaseDC(std::ptr::null_mut(), screen_dc);
        None
    }
}
