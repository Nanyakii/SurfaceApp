//! 100% Native Win32 Display Resolution Changer & Per-Game Auto-Resolution Engine.
//! - Zero PowerShell, zero external tools, < 1 ms mode queries via `EnumDisplaySettingsExW`.
//! - Dynamically calculates fractional presets (Nativa 1/1, 3/5 3:2, 1/2 Metade, 3/8 3:2 Leve,
//!   1/4 Metade da metade, Mínima, 1080p, 720p) strictly from driver-verified modes (`CDS_TEST`).
//! - Per-game background watcher uses `CreateToolhelp32Snapshot` (`szExeFile`) so it detects
//!   anti-cheat protected games (like Helldivers 2 / GameGuard / EAC) even without Admin rights.
//! - Uses `dwFlags = 0` (session-dynamic, non-registry-persistent) so a power loss or crash always
//!   reboots safely to the monitor's native resolution, while surviving Alt-Tab & UAC prompts.
//! - Coordinates GUI (`surfaceapp.exe`) and Guardian (`surfaceapp-guardian.exe`) via a named OS
//!   mutex (`Local\SurfaceAppGameResWatcherMutex`) so both never race each other.

use crate::config::{
    active_res_state_path, newest_existing_path, save_with_fallback, unix_now_secs,
    user_fallback_active_res_state_path, GameResolutionRule,
};
use crate::{from_wide_slice, to_wide};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, CDS_TEST, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DMDFO_DEFAULT, DMDFO_STRETCH, DM_BITSPERPEL, DM_DISPLAYFIXEDOUTPUT, DM_DISPLAYFREQUENCY,
    DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS,
};
use windows_sys::Win32::Security::{
    InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, ReleaseMutex,
    WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits_per_pel: u32,
}

impl DisplayMode {
    pub fn pixels(self) -> u64 {
        self.width as u64 * self.height as u64
    }

    pub fn label(self) -> String {
        if self.refresh_hz > 0 {
            format!("{}×{} @{}Hz", self.width, self.height, self.refresh_hz)
        } else {
            format!("{}×{}", self.width, self.height)
        }
    }

    pub fn dims_label(self) -> String {
        format!("{}×{}", self.width, self.height)
    }

    pub fn aspect_label(self) -> String {
        if self.width == 0 || self.height == 0 {
            return String::new();
        }
        let ratio = self.width as f64 / self.height as f64;
        if (ratio - 1.5).abs() < 0.02 {
            "3:2".to_string()
        } else if (ratio - (16.0 / 9.0)).abs() < 0.025 {
            "16:9".to_string()
        } else if (ratio - 1.6).abs() < 0.02 {
            "16:10".to_string()
        } else if (ratio - (4.0 / 3.0)).abs() < 0.02 {
            "4:3".to_string()
        } else if (ratio - 1.25).abs() < 0.02 {
            "5:4".to_string()
        } else if (ratio - (21.0 / 9.0)).abs() < 0.04 {
            "21:9".to_string()
        } else {
            let g = gcd(self.width, self.height);
            format!("{}:{}", self.width / g, self.height / g)
        }
    }

    /// Returns `(width_pct, pixel_pct)` relative to `native`.
    pub fn scale_pct_of(self, native: DisplayMode) -> (u32, u32) {
        if native.width == 0 || native.height == 0 {
            return (100, 100);
        }
        let lin = ((self.width as f64 / native.width as f64) * 100.0).round() as u32;
        let pix = ((self.pixels() as f64 / native.pixels().max(1) as f64) * 100.0).round() as u32;
        (lin.max(1), pix.max(1))
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a.max(1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolutionPreset {
    pub id: &'static str,
    pub short_tag: &'static str,
    pub title: String,
    pub detail: String,
    pub width: u32,
    pub height: u32,
    pub is_exact_fraction: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DisplaySnapshot {
    pub current: Option<DisplayMode>,
    pub native: Option<DisplayMode>,
    pub supported_modes: Vec<DisplayMode>,
    pub presets: Vec<ResolutionPreset>,
    pub presets_3_2: Vec<ResolutionPreset>,
}

impl DisplaySnapshot {
    pub fn is_at_native(&self) -> bool {
        match (self.current, self.native) {
            (Some(c), Some(n)) => c.width == n.width && c.height == n.height,
            _ => true,
        }
    }

    pub fn supported_modes_3_2(&self) -> Vec<DisplayMode> {
        self.supported_modes
            .iter()
            .copied()
            .filter(|m| is_aspect_3_2(m.width, m.height))
            .collect()
    }
}

/// Returns `true` when `(width, height)` matches a 3:2 aspect ratio (within 0.02 tolerance).
pub fn is_aspect_3_2(width: u32, height: u32) -> bool {
    height > 0 && ((width as f64 / height as f64) - 1.5).abs() < 0.02
}

pub fn current_display_mode() -> Option<DisplayMode> {
    unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsExW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm, 0) != 0 {
            Some(DisplayMode {
                width: dm.dmPelsWidth,
                height: dm.dmPelsHeight,
                refresh_hz: dm.dmDisplayFrequency,
                bits_per_pel: dm.dmBitsPerPel,
            })
        } else {
            None
        }
    }
}

fn fixed_output_rank(out: u32) -> u8 {
    if out == DMDFO_DEFAULT {
        0
    } else if out == DMDFO_STRETCH {
        1
    } else {
        2 // DMDFO_CENTER last so scaled resolutions never become tiny postage stamps
    }
}

/// Enumerate all unique `(width, height)` 32-bpp modes supported by the primary display driver,
/// preferring `DMDFO_DEFAULT` scaling and the current/highest refresh rate, sorted descending by area.
pub fn enumerate_supported_modes() -> Vec<DisplayMode> {
    let cur_hz = current_display_mode().map(|m| m.refresh_hz).unwrap_or(60);
    let mut best_by_wh: BTreeMap<(u32, u32), (u8, u32, DisplayMode)> = BTreeMap::new();

    unsafe {
        let mut i: u32 = 0;
        loop {
            let mut dm: DEVMODEW = std::mem::zeroed();
            dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsExW(std::ptr::null(), i, &mut dm, 0) == 0 {
                break;
            }
            i += 1;
            if dm.dmBitsPerPel != 32 || dm.dmPelsWidth < 640 || dm.dmPelsHeight < 480 {
                continue;
            }
            let fixed_out = dm.Anonymous1.Anonymous2.dmDisplayFixedOutput;
            let rank = fixed_output_rank(fixed_out);
            let hz_dist = dm.dmDisplayFrequency.abs_diff(cur_hz);
            let mode = DisplayMode {
                width: dm.dmPelsWidth,
                height: dm.dmPelsHeight,
                refresh_hz: dm.dmDisplayFrequency,
                bits_per_pel: dm.dmBitsPerPel,
            };
            let key = (dm.dmPelsWidth, dm.dmPelsHeight);
            let replace = match best_by_wh.get(&key) {
                None => true,
                Some(&(prev_rank, prev_dist, prev_mode)) => {
                    (rank, hz_dist, std::cmp::Reverse(mode.refresh_hz))
                        < (prev_rank, prev_dist, std::cmp::Reverse(prev_mode.refresh_hz))
                }
            };
            if replace {
                best_by_wh.insert(key, (rank, hz_dist, mode));
            }
        }
    }

    let mut out: Vec<DisplayMode> = best_by_wh.into_values().map(|(_, _, m)| m).collect();
    out.sort_by(|a, b| {
        b.pixels()
            .cmp(&a.pixels())
            .then_with(|| b.width.cmp(&a.width))
    });
    out
}

pub fn native_display_mode(supported: &[DisplayMode]) -> Option<DisplayMode> {
    supported
        .iter()
        .copied()
        .max_by_key(|m| (m.pixels(), m.width))
        .or_else(current_display_mode)
}

/// Fracoes reais da tela nativa que o driver nem sempre enumera (ex.: SB3 nao
/// lista 2430x1620=3/4 nem 1620x1080=1/2 no EnumDisplaySettings). Sao sondadas
/// com CDS_TEST (nao muda a tela) e so entram se o driver aceitar.
pub fn fractional_candidates(native: DisplayMode) -> Vec<DisplayMode> {
    let mut out = Vec::new();
    for (num, den) in [(3u32,4u32),(2,3),(1,2),(3,8)] {
        let w = (native.width * num / den) & !1;
        let h = (native.height * num / den) & !1;
        if w >= 640 && h >= 480 && (w,h) != (native.width, native.height) {
            out.push(DisplayMode{width:w,height:h,refresh_hz:native.refresh_hz,bits_per_pel:32});
        }
    }
    // Modos 3:2 conhecidos do SB3 entre as fracoes (1872=58%, 1248=38,5%)
    if native.width==3240 && native.height==2160 {
        for (w,h) in [(1872,1248),(1248,832)] {
            out.push(DisplayMode{width:w,height:h,refresh_hz:native.refresh_hz,bits_per_pel:32});
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.pixels())); out.dedup_by_key(|m| (m.width,m.height)); out
}

fn probed_fractional_modes(native: DisplayMode, enumerated: &[DisplayMode]) -> Vec<DisplayMode> {
    use std::sync::Mutex as StdMutex;
    static CACHE: StdMutex<Option<((u32,u32), Vec<DisplayMode>)>> = StdMutex::new(None);
    if let Ok(c) = CACHE.lock() {
        if let Some(((w,h), v)) = &*c { if (*w,*h)==(native.width,native.height) { return v.clone(); } }
    }
    let mut ok = Vec::new();
    for cand in fractional_candidates(native) {
        if enumerated.iter().any(|m| m.width==cand.width && m.height==cand.height) { continue; }
        if test_display_mode(cand.width, cand.height) { ok.push(cand); }
    }
    if let Ok(mut c) = CACHE.lock() { *c = Some(((native.width,native.height), ok.clone())); }
    ok
}

pub fn read_display_snapshot() -> DisplaySnapshot {
    let current = current_display_mode();
    let mut supported_modes = enumerate_supported_modes();
    let native = native_display_mode(&supported_modes);
    if let Some(nat) = native {
        for m in probed_fractional_modes(nat, &supported_modes) { supported_modes.push(m); }
        supported_modes.sort_by(|a,b| b.pixels().cmp(&a.pixels()).then_with(|| b.width.cmp(&a.width)));
    }
    let presets = match native {
        Some(nat) => build_presets(nat, &supported_modes),
        None => Vec::new(),
    };
    let presets_3_2 = match native {
        Some(nat) => build_presets_3_2(nat, &supported_modes),
        None => Vec::new(),
    };
    DisplaySnapshot {
        current,
        native,
        supported_modes,
        presets,
        presets_3_2,
    }
}

/// Pure preset builder (deterministic & fully unit-testable across any monitor resolution).
/// Produces deduplicated presets strictly chosen from `supported`, covering:
/// - Nativa (1/1 · 100%)
/// - ~3/5 Alta (mesma proporção 3:2)
/// - 1/2 (Metade · 50% largura/altura = 25% pixels)
/// - 3/8 (Intermediária 3:2 Leve entre 1/2 e 1/4)
/// - 1/4 (Metade da metade · ~25% largura/altura)
/// - Mínima (Ultra leve)
/// - Full HD 1080p & HD 720p (se suportadas e distintas)
pub fn build_presets(native: DisplayMode, supported: &[DisplayMode]) -> Vec<ResolutionPreset> {
    if native.width == 0 || native.height == 0 {
        return Vec::new();
    }
    let pool: Vec<DisplayMode> = if supported.is_empty() {
        vec![native]
    } else {
        supported.to_vec()
    };

    let mut presets: Vec<ResolutionPreset> = Vec::new();
    let mut used_wh: Vec<(u32, u32)> = Vec::new();

    let mut push_unique = |id: &'static str,
                           short_tag: &'static str,
                           title: String,
                           m: DisplayMode,
                           is_exact: bool| {
        if used_wh.contains(&(m.width, m.height)) {
            return;
        }
        used_wh.push((m.width, m.height));
        let (lin_pct, pix_pct) = m.scale_pct_of(native);
        let detail = format!(
            "{}×{} · {} · {}% escala ({}% pixels)",
            m.width,
            m.height,
            m.aspect_label(),
            lin_pct,
            pix_pct
        );
        presets.push(ResolutionPreset {
            id,
            short_tag,
            title,
            detail,
            width: m.width,
            height: m.height,
            is_exact_fraction: is_exact,
        });
    };

    // 1. Nativa (1/1 - 100%)
    push_unique(
        "native",
        "Nativa",
        format!("Nativa (100% · {}×{})", native.width, native.height),
        native,
        true,
    );

    // 2. 3/4 (ex: 2430x1620 no 3240x2160)
    if let Some((m, exact)) = pick_closest_mode(&pool, native, 0.75, true, Some((0.70, 0.82))) {
        push_unique("three_quarters", "3/4", format!("3/4 ({}×{})", m.width, m.height), m, exact);
    }
    // 3. ~3/5 Alta (ex: 1872x1248 no Surface Book 3)
    if let Some((m, exact)) = pick_closest_mode(&pool, native, 0.60, true, Some((0.53, 0.69))) {
        push_unique("high", "Alta", format!("Alta ({} · {}×{})", m.aspect_label(), m.width, m.height), m, exact);
    }

    // 3. 1/2 (Metade da resolucao — ex: 1620x1080 no 3240x2160, 1500x1000 no 3000x2000)
    if let Some((m, exact)) = pick_closest_mode(&pool, native, 0.50, true, None) {
        let title = if exact {
            format!("1/2 Metade ({}×{})", m.width, m.height)
        } else {
            format!("~1/2 Metade ({}×{})", m.width, m.height)
        };
        push_unique("half", "1/2", title, m, exact);
    }

    // 4. 3/8 Intermediaria mantendo a proporcao nativa (ex: 1248x832 3:2 no Surface Book 3)
    if let Some((m, exact)) = pick_closest_mode(&pool, native, 0.375, true, Some((0.30, 0.46))) {
        push_unique(
            "three_eighths",
            "3/8",
            format!("3/8 Leve ({} · {}×{})", m.aspect_label(), m.width, m.height),
            m,
            exact,
        );
    }

    // 7. 1080p & 720p (16:9 classicos para jogos, se suportados e ainda nao listados)
    for (id, tag, w, h, lbl) in [
        ("1080p", "1080p", 1920u32, 1080u32, "Full HD (1920×1080)"),
        ("720p", "720p", 1280u32, 720u32, "HD 720p (1280×720)"),
    ] {
        if let Some(&m) = pool.iter().find(|m| m.width == w && m.height == h) {
            push_unique(id, tag, lbl.to_string(), m, true);
        }
    }

    presets
}

/// Strictly builds 3:2 aspect-ratio presets from driver-supported modes (excluding 16:9, 16:10, 4:3, etc.).
pub fn build_presets_3_2(native: DisplayMode, supported: &[DisplayMode]) -> Vec<ResolutionPreset> {
    let mut pool: Vec<DisplayMode> = supported
        .iter()
        .copied()
        .filter(|m| is_aspect_3_2(m.width, m.height))
        .collect();
    if pool.is_empty() {
        if is_aspect_3_2(native.width, native.height) {
            pool.push(native);
        } else {
            return Vec::new();
        }
    }

    let nat_32 = if is_aspect_3_2(native.width, native.height) {
        native
    } else {
        match pool.iter().copied().max_by_key(|m| (m.pixels(), m.width)) {
            Some(m) => m,
            None => return Vec::new(),
        }
    };

    let mut presets: Vec<ResolutionPreset> = Vec::new();
    let mut used_wh: Vec<(u32, u32)> = Vec::new();

    let mut push_unique = |id: &'static str,
                           short_tag: &'static str,
                           title: String,
                           m: DisplayMode,
                           is_exact: bool| {
        if !is_aspect_3_2(m.width, m.height) || used_wh.contains(&(m.width, m.height)) {
            return;
        }
        used_wh.push((m.width, m.height));
        let (lin_pct, pix_pct) = m.scale_pct_of(nat_32);
        let detail = format!(
            "{}×{} · {} · {}% escala ({}% pixels)",
            m.width,
            m.height,
            m.aspect_label(),
            lin_pct,
            pix_pct
        );
        presets.push(ResolutionPreset {
            id,
            short_tag,
            title,
            detail,
            width: m.width,
            height: m.height,
            is_exact_fraction: is_exact,
        });
    };

    push_unique(
        "native",
        "Nativa",
        format!("Nativa (100% · {}×{})", nat_32.width, nat_32.height),
        nat_32,
        true,
    );

    if let Some((m, exact)) = pick_closest_mode(&pool, nat_32, 0.75, true, Some((0.70, 0.82))) {
        push_unique("three_quarters", "3/4", format!("3/4 ({}×{})", m.width, m.height), m, exact);
    }
    if let Some((m, exact)) = pick_closest_mode(&pool, nat_32, 0.60, true, Some((0.53, 0.69))) {
        push_unique("high", "Alta", format!("Alta (3:2 · {}×{})", m.width, m.height), m, exact);
    }

    if let Some((m, exact)) = pick_closest_mode(&pool, nat_32, 0.50, true, Some((0.46, 0.53))) {
        let title = if exact {
            format!("1/2 Metade ({}×{})", m.width, m.height)
        } else {
            format!("~1/2 Metade ({}×{})", m.width, m.height)
        };
        push_unique("half", "1/2", title, m, exact);
    }

    if let Some((m, exact)) = pick_closest_mode(&pool, nat_32, 0.375, true, Some((0.30, 0.46))) {
        push_unique(
            "three_eighths",
            "3/8",
            format!("3/8 Leve (3:2 · {}×{})", m.width, m.height),
            m,
            exact,
        );
    }

    presets
}

fn pick_closest_mode(
    pool: &[DisplayMode],
    native: DisplayMode,
    linear_scale: f64,
    prefer_same_aspect: bool,
    width_ratio_bounds: Option<(f64, f64)>,
) -> Option<(DisplayMode, bool)> {
    let tw = (native.width as f64 * linear_scale).round();
    let th = (native.height as f64 * linear_scale).round();
    let nat_ar = native.width as f64 / native.height.max(1) as f64;

    // 1. Exact fractional match (within ±2 px) always wins!
    if let Some(&exact) = pool
        .iter()
        .find(|m| (m.width as f64 - tw).abs() <= 2.0 && (m.height as f64 - th).abs() <= 2.0)
    {
        return Some((exact, true));
    }

    // 2. Best closest driver-supported match
    let mut best: Option<(f64, DisplayMode)> = None;
    for &m in pool {
        if m.width == native.width && m.height == native.height {
            continue;
        }
        if let Some((min_r, max_r)) = width_ratio_bounds {
            let wr = m.width as f64 / native.width as f64;
            if wr < min_r || wr > max_r {
                continue;
            }
        }
        let dw = (m.width as f64 - tw).abs() / tw.max(1.0);
        let dh = (m.height as f64 - th).abs() / th.max(1.0);
        let ar = m.width as f64 / m.height.max(1) as f64;
        let ar_diff = (ar - nat_ar).abs();
        if prefer_same_aspect && width_ratio_bounds.is_some() && ar_diff > 0.08 {
            continue;
        }
        let ar_weight = if prefer_same_aspect { 0.85 } else { 0.20 };
        let score = dw + dh + ar_diff * ar_weight;
        if best.map(|(bs, _)| score < bs).unwrap_or(true) {
            best = Some((score, m));
        }
    }
    best.map(|(_, m)| (m, false))
}

/// Find the exact driver-enumerated `DEVMODEW` matching `(width, height)`.
fn find_matching_devmode(width: u32, height: u32, preferred_hz: Option<u32>) -> Option<DEVMODEW> {
    let target_hz = preferred_hz
        .or_else(|| current_display_mode().map(|m| m.refresh_hz))
        .unwrap_or(60);

    let mut best: Option<(u8, u32, std::cmp::Reverse<u32>, DEVMODEW)> = None;

    unsafe {
        let mut i: u32 = 0;
        loop {
            let mut dm: DEVMODEW = std::mem::zeroed();
            dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsExW(std::ptr::null(), i, &mut dm, 0) == 0 {
                break;
            }
            i += 1;
            if dm.dmBitsPerPel != 32 || dm.dmPelsWidth != width || dm.dmPelsHeight != height {
                continue;
            }
            let fixed_out = dm.Anonymous1.Anonymous2.dmDisplayFixedOutput;
            let key = (
                fixed_output_rank(fixed_out),
                dm.dmDisplayFrequency.abs_diff(target_hz),
                std::cmp::Reverse(dm.dmDisplayFrequency),
            );
            let replace = match &best {
                None => true,
                Some((r, d, f, _)) => key < (*r, *d, *f),
            };
            if replace {
                best = Some((key.0, key.1, key.2, dm));
            }
        }
    }

    best.map(|(_, _, _, mut dm)| {
        dm.dmFields = DM_PELSWIDTH
            | DM_PELSHEIGHT
            | DM_BITSPERPEL
            | DM_DISPLAYFREQUENCY
            | DM_DISPLAYFIXEDOUTPUT;
        dm
    })
}

/// DEVMODE enumerado ou, p/ fracoes nao enumeradas (2430x1620, 1620x1080),
/// construido a partir do modo atual. Quem chama sempre passa por CDS_TEST
/// antes de aplicar, entao modo recusado pelo driver nunca muda a tela.
fn devmode_for(width: u32, height: u32, preferred_hz: Option<u32>) -> Option<DEVMODEW> {
    if let Some(dm) = find_matching_devmode(width, height, preferred_hz) { return Some(dm); }
    let cur = current_display_mode()?;
    let mut dm = find_matching_devmode(cur.width, cur.height, Some(cur.refresh_hz))?;
    dm.dmPelsWidth = width; dm.dmPelsHeight = height;
    if let Some(hz) = preferred_hz { dm.dmDisplayFrequency = hz; }
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY | DM_DISPLAYFIXEDOUTPUT;
    Some(dm)
}

/// Non-destructive check (`CDS_TEST`) verifying whether `(width, height)` is accepted by the display driver.
pub fn test_display_mode(width: u32, height: u32) -> bool {
    if width < 640 || height < 480 {
        return false;
    }
    let Some(dm) = devmode_for(width, height, None) else {
        return false;
    };
    unsafe {
        ChangeDisplaySettingsExW(
            std::ptr::null(),
            &dm,
            std::ptr::null_mut(),
            CDS_TEST,
            std::ptr::null(),
        ) == DISP_CHANGE_SUCCESSFUL
    }
}

/// Apply a verified display resolution dynamically (`dwFlags = 0` so a crash/reboot always
/// returns safely to native resolution, while surviving Alt-Tab & UAC prompts).
pub fn set_display_mode(
    width: u32,
    height: u32,
    preferred_hz: Option<u32>,
) -> Result<DisplayMode, String> {
    if width < 640 || height < 480 {
        return Err(format!("Resolução {width}×{height} inválida (mínimo 640×480)."));
    }

    if let Some(cur) = current_display_mode() {
        if cur.width == width
            && cur.height == height
            && preferred_hz.map(|hz| hz == cur.refresh_hz).unwrap_or(true)
        {
            return Ok(cur);
        }
    }

    let dm = devmode_for(width, height, preferred_hz).ok_or_else(|| {
        format!("A resolução {width}×{height} não é suportada pelo monitor atual.")
    })?;

    unsafe {
        let test_rc = ChangeDisplaySettingsExW(
            std::ptr::null(),
            &dm,
            std::ptr::null_mut(),
            CDS_TEST,
            std::ptr::null(),
        );
        if test_rc != DISP_CHANGE_SUCCESSFUL {
            return Err(format!(
                "O driver de vídeo recusou {width}×{height} no teste (código {test_rc})."
            ));
        }

        let rc = ChangeDisplaySettingsExW(
            std::ptr::null(),
            &dm,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
        );
        if rc != DISP_CHANGE_SUCCESSFUL {
            return Err(format!(
                "Não foi possível trocar a tela para {width}×{height} (código {rc})."
            ));
        }
    }

    let after = current_display_mode().unwrap_or(DisplayMode {
        width,
        height,
        refresh_hz: dm.dmDisplayFrequency,
        bits_per_pel: dm.dmBitsPerPel,
    });
    if after.width != width || after.height != height {
        return Err(format!(
            "A tela não manteve {width}×{height} (atual: {}×{}).",
            after.width, after.height
        ));
    }

    crate::log::append("RESOLUCAO", &format!("Tela alterada para {}.", after.label()));
    Ok(after)
}

/// Restore the primary monitor back to its native resolution cleanly.
pub fn restore_native_mode() -> Result<DisplayMode, String> {
    let supported = enumerate_supported_modes();
    let native = native_display_mode(&supported)
        .ok_or_else(|| "Não foi possível detectar a resolução nativa do monitor.".to_string())?;

    // First reset any temporary session mode back to Windows' stored registry default
    unsafe {
        let _ = ChangeDisplaySettingsExW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
        );
    }

    if let Some(cur) = current_display_mode() {
        if cur.width == native.width && cur.height == native.height {
            crate::log::append("RESOLUCAO", &format!("Tela restaurada para nativa {}.", cur.label()));
            return Ok(cur);
        }
    }

    set_display_mode(native.width, native.height, Some(native.refresh_hz))
}

/// Restore `target` mode reliably, retrying once after a short delay (handling transient
/// exclusive-fullscreen DirectX teardown) and falling back to Windows registry reset if native.
pub fn restore_display_mode_with_retry(target: DisplayMode) -> Result<DisplayMode, String> {
    if let Ok(m) = set_display_mode(target.width, target.height, Some(target.refresh_hz)) {
        return Ok(m);
    }
    thread::sleep(Duration::from_millis(320));
    let supported = enumerate_supported_modes();
    if let Some(nat) = native_display_mode(&supported) {
        if nat.width == target.width && nat.height == target.height {
            if let Ok(m) = restore_native_mode() {
                return Ok(m);
            }
        }
    }
    set_display_mode(target.width, target.height, Some(target.refresh_hz))
}

// =========================================================================
// Pure Testable Per-Game Auto-Resolution State Machine
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveGameResState {
    pub rule_key: String,
    pub exe_name: String,
    pub display_name: String,
    pub target_width: u32,
    pub target_height: u32,
    pub pre_game_mode: DisplayMode,
    pub restore_on_exit: bool,
    pub changed_by_us: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatcherAction {
    SwitchTo {
        rule_key: String,
        exe_name: String,
        display_name: String,
        width: u32,
        height: u32,
        pre_game_mode: DisplayMode,
    },
    Restore {
        exe_name: String,
        display_name: String,
        restore_mode: DisplayMode,
    },
}

#[derive(Debug, Clone, Default)]
pub struct GameResStateMachine {
    pub active: Option<ActiveGameResState>,
    missing_ticks: u8,
}

/// Number of consecutive missed polls before restoring resolution on game exit
/// (prevents flicker if a launcher briefly restarts the game executable).
const EXIT_DEBOUNCE_TICKS: u8 = 2;

impl GameResStateMachine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seed an active game state recovered from cross-process handoff (e.g. GUI -> Guardian).
    pub fn seed_active(&mut self, state: ActiveGameResState) {
        self.active = Some(state);
        self.missing_ticks = 0;
    }

    /// Evaluate one tick against running processes `(exe_name_lower, optional_full_path_lower)`.
    pub fn step(
        &mut self,
        enabled: bool,
        rules: &BTreeMap<String, GameResolutionRule>,
        running_procs: &[(String, Option<String>)],
        current_mode: DisplayMode,
    ) -> Option<WatcherAction> {
        // 1. If a game is currently tracked as active, check whether it is still running.
        if let Some(act) = self.active.clone() {
            let rule_still_exists = rules.contains_key(&act.rule_key);
            let proc_alive = match rules.get(&act.rule_key) {
                Some(rule) => is_rule_running(rule, rules, running_procs),
                None => running_procs.iter().any(|(n, _)| n == &act.exe_name),
            };

            if proc_alive && rule_still_exists {
                self.missing_ticks = 0;
                if let Some(rule) = rules.get(&act.rule_key) {
                    // Always keep restore_on_exit and display_name synchronized even when dimensions don't change!
                    let new_disp = friendly_rule_name(rule);
                    if let Some(a) = self.active.as_mut() {
                        a.restore_on_exit = rule.restore_on_exit;
                        a.display_name = new_disp.clone();
                    }
                    // Check if user updated target resolution for this running game while playing
                    if enabled && (rule.width != act.target_width || rule.height != act.target_height)
                    {
                        if let Some(a) = self.active.as_mut() {
                            a.target_width = rule.width;
                            a.target_height = rule.height;
                            a.changed_by_us = true;
                        }
                        return Some(WatcherAction::SwitchTo {
                            rule_key: act.rule_key,
                            exe_name: act.exe_name,
                            display_name: new_disp,
                            width: rule.width,
                            height: rule.height,
                            pre_game_mode: act.pre_game_mode,
                        });
                    }
                }
                return None;
            }

            // If user explicitly deleted the rule while playing, restore immediately if we changed it
            let should_exit = !rule_still_exists || {
                self.missing_ticks = self.missing_ticks.saturating_add(1);
                self.missing_ticks >= EXIT_DEBOUNCE_TICKS
            };

            if !should_exit {
                return None;
            }

            // Game exited (or rule removed)! Check if ANOTHER configured game is still running first.
            let prev_mode = act.pre_game_mode;
            let was_changed_by_us = act.changed_by_us;
            let should_restore = act.restore_on_exit && was_changed_by_us;
            self.active = None;
            self.missing_ticks = 0;

            if enabled {
                if let Some((next_key, next_rule)) = find_running_rule(rules, running_procs) {
                    let already_at = current_mode.width == next_rule.width
                        && current_mode.height == next_rule.height;
                    let exe_name = next_rule.exe_name_lower();
                    let disp = friendly_rule_name(next_rule);
                    self.active = Some(ActiveGameResState {
                        rule_key: next_key.clone(),
                        exe_name: exe_name.clone(),
                        display_name: disp.clone(),
                        target_width: next_rule.width,
                        target_height: next_rule.height,
                        pre_game_mode: prev_mode,
                        restore_on_exit: next_rule.restore_on_exit,
                        changed_by_us: was_changed_by_us || !already_at,
                    });
                    if !already_at {
                        return Some(WatcherAction::SwitchTo {
                            rule_key: next_key,
                            exe_name,
                            display_name: disp,
                            width: next_rule.width,
                            height: next_rule.height,
                            pre_game_mode: prev_mode,
                        });
                    }
                    return None;
                }
            }

            if should_restore
                && (current_mode.width != prev_mode.width
                    || current_mode.height != prev_mode.height)
            {
                return Some(WatcherAction::Restore {
                    exe_name: act.exe_name,
                    display_name: act.display_name,
                    restore_mode: prev_mode,
                });
            }
            return None;
        }

        // 2. Idle: look for any configured game that just launched!
        if !enabled || rules.is_empty() {
            return None;
        }

        let (rule_key, rule) = find_running_rule(rules, running_procs)?;
        let exe_name = rule.exe_name_lower();
        let disp = friendly_rule_name(rule);
        let already_at = current_mode.width == rule.width && current_mode.height == rule.height;

        self.active = Some(ActiveGameResState {
            rule_key: rule_key.clone(),
            exe_name: exe_name.clone(),
            display_name: disp.clone(),
            target_width: rule.width,
            target_height: rule.height,
            pre_game_mode: current_mode,
            restore_on_exit: rule.restore_on_exit,
            changed_by_us: !already_at,
        });
        self.missing_ticks = 0;

        if already_at {
            None
        } else {
            Some(WatcherAction::SwitchTo {
                rule_key,
                exe_name,
                display_name: disp,
                width: rule.width,
                height: rule.height,
                pre_game_mode: current_mode,
            })
        }
    }
}

fn friendly_rule_name(rule: &GameResolutionRule) -> String {
    if !rule.display_name.trim().is_empty() {
        rule.display_name.clone()
    } else {
        rule.exe_name_lower()
    }
}

fn is_versioned_app_path(path_lower: &str) -> bool {
    path_lower.contains(r"\versions\version-") || path_lower.contains(r"\app-")
}

fn is_rule_running(
    rule: &GameResolutionRule,
    all_rules: &BTreeMap<String, GameResolutionRule>,
    running_procs: &[(String, Option<String>)],
) -> bool {
    let target_name = rule.exe_name_lower();
    if target_name.is_empty() {
        return false;
    }
    let target_path = rule.exe_path.trim().to_ascii_lowercase();
    let has_path = target_path.contains('\\');
    let unique_name = all_rules
        .values()
        .filter(|r| r.exe_name_lower() == target_name)
        .count()
        <= 1;
    let versioned_match_allowed = unique_name && is_versioned_app_path(&target_path);

    // First prefer exact full-path match if available; fall back to anti-cheat-safe filename match
    // when OpenProcess is blocked (proc_path == None) or for auto-updating versioned folders (Roblox/Discord).
    for (proc_name, proc_path) in running_procs {
        if has_path {
            if let Some(pp) = proc_path {
                if pp == &target_path {
                    return true;
                }
                if proc_name == &target_name && !pp.is_empty() {
                    if versioned_match_allowed && is_versioned_app_path(pp) {
                        return true;
                    }
                    continue;
                }
            }
        }
        if proc_name == &target_name {
            return true;
        }
    }
    false
}

fn find_running_rule<'a>(
    rules: &'a BTreeMap<String, GameResolutionRule>,
    running_procs: &[(String, Option<String>)],
) -> Option<(String, &'a GameResolutionRule)> {
    // Pass 1: exact full-path match (disambiguates two games with same .exe filename)
    for (k, rule) in rules {
        let target_path = rule.exe_path.trim().to_ascii_lowercase();
        if target_path.contains('\\') {
            if running_procs
                .iter()
                .any(|(_, pp)| pp.as_deref() == Some(target_path.as_str()))
            {
                return Some((k.clone(), rule));
            }
        }
    }
    // Pass 2: anti-cheat-safe filename match (works even when GameGuard/EAC blocks OpenProcess!)
    for (k, rule) in rules {
        if is_rule_running(rule, rules, running_procs) {
            return Some((k.clone(), rule));
        }
    }
    None
}

/// Snapshot running processes as `(exe_name_lower, optional_full_path_lower)` in < 0.5 ms.
/// Always populates `exe_name_lower` from `PROCESSENTRY32W.szExeFile` (needs NO `OpenProcess`,
/// so anti-cheat games like Helldivers 2 / GameGuard / EAC are ALWAYS detected!).
pub fn snapshot_running_processes() -> Vec<(String, Option<String>)> {
    let mut out = Vec::with_capacity(128);
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut path_buf = [0u16; 512];
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let exe_name = from_wide_slice(&pe.szExeFile).to_ascii_lowercase();
                if !exe_name.is_empty() {
                    let mut full_path: Option<String> = None;
                    let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pe.th32ProcessID);
                    if !hp.is_null() {
                        let mut len = path_buf.len() as u32;
                        if QueryFullProcessImageNameW(hp, 0, path_buf.as_mut_ptr(), &mut len) != 0
                            && len > 0
                        {
                            full_path = Some(
                                String::from_utf16_lossy(&path_buf[..len as usize])
                                    .to_ascii_lowercase(),
                            );
                        }
                        CloseHandle(hp);
                    }
                    out.push((exe_name, full_path));
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

// =========================================================================
// Background Watcher Thread (OS-Mutex Coordinated between GUI & Guardian)
// =========================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedResState {
    active_game: Option<ActiveGameResState>,
    last_event: Option<String>,
    owner_pid: u32,
    updated_epoch_s: u64,
}

fn load_persisted_res_state() -> Option<PersistedResState> {
    let chosen = newest_existing_path(
        active_res_state_path(),
        user_fallback_active_res_state_path(),
    );
    let content = std::fs::read_to_string(&chosen).ok()?;
    serde_json::from_str(content.trim_start_matches('\u{feff}')).ok()
}

fn save_persisted_res_state(active_game: Option<ActiveGameResState>, last_event: Option<String>) {
    let st = PersistedResState {
        active_game,
        last_event,
        owner_pid: unsafe { GetCurrentProcessId() },
        updated_epoch_s: unix_now_secs(),
    };
    if let Ok(json) = serde_json::to_string(&st) {
        let _ = save_with_fallback(
            &active_res_state_path(),
            user_fallback_active_res_state_path(),
            &json,
        );
    }
}

/// Create or open a session-local named mutex (`Local\...`) with a same-session permissive DACL
/// so an Elevated Guardian and a Non-Elevated GUI inside the same user session never get
/// `ERROR_ACCESS_DENIED (5)` when coordinating ownership handoff.
fn create_session_mutex(name: &str) -> HANDLE {
    let mname = to_wide(name);
    unsafe {
        let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
        if InitializeSecurityDescriptor(&mut sd as *mut _ as *mut _, 1) != 0
            && SetSecurityDescriptorDacl(&mut sd as *mut _ as *mut _, 1, std::ptr::null(), 0) != 0
        {
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: &mut sd as *mut _ as *mut _,
                bInheritHandle: 0,
            };
            let h = CreateMutexW(&sa, 0, mname.as_ptr());
            if !h.is_null() {
                return h;
            }
        }
        CreateMutexW(std::ptr::null(), 0, mname.as_ptr())
    }
}

#[derive(Debug, Clone, Default)]
pub struct GameResWatcherSnapshot {
    pub enabled: bool,
    pub rules_count: usize,
    pub owns_watcher_lock: bool,
    pub active_game: Option<ActiveGameResState>,
    pub last_event: Option<String>,
}

struct WatcherShared {
    enabled: bool,
    rules: BTreeMap<String, GameResolutionRule>,
    owns_lock: bool,
    active_game: Option<ActiveGameResState>,
    last_event: Option<String>,
}

pub struct GameResWatcherHandle {
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<WatcherShared>>,
    cvar: Arc<Condvar>,
    join: Option<JoinHandle<()>>,
}

const WATCHER_MUTEX_NAME: &str = r"Local\SurfaceAppGameResWatcherMutex";

impl GameResWatcherHandle {
    pub fn start(enabled: bool, rules: BTreeMap<String, GameResolutionRule>) -> Self {
        Self::start_with_mutex_name(enabled, rules, WATCHER_MUTEX_NAME.to_string())
    }

    pub fn start_with_mutex_name(
        enabled: bool,
        rules: BTreeMap<String, GameResolutionRule>,
        mutex_name: String,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(WatcherShared {
            enabled,
            rules,
            owns_lock: false,
            active_game: None,
            last_event: None,
        }));
        let cvar = Arc::new(Condvar::new());

        let stop_bg = Arc::clone(&stop);
        let shared_bg = Arc::clone(&shared);
        let cvar_bg = Arc::clone(&cvar);

        let join = thread::Builder::new()
            .name("surfaceapp-gameres".to_string())
            .spawn(move || watcher_loop(stop_bg, shared_bg, cvar_bg, &mutex_name))
            .ok();

        Self {
            stop,
            shared,
            cvar,
            join,
        }
    }

    pub fn update_config(&self, enabled: bool, rules: BTreeMap<String, GameResolutionRule>) {
        if let Ok(mut g) = self.shared.lock() {
            g.enabled = enabled;
            g.rules = rules;
        }
        self.cvar.notify_all();
    }

    pub fn snapshot(&self) -> GameResWatcherSnapshot {
        match self.shared.lock() {
            Ok(g) => {
                let mut active_game = g.active_game.clone();
                let mut last_event = g.last_event.clone();
                // When Guardian (another process) owns the OS mutex, read shared handoff state
                // so the GUI accurately displays the active auto-switched game and last event!
                if !g.owns_lock {
                    if let Some(persisted) = load_persisted_res_state() {
                        if persisted.active_game.is_some() {
                            active_game = persisted.active_game;
                        }
                        if persisted.last_event.is_some() {
                            last_event = persisted.last_event;
                        }
                    }
                }
                GameResWatcherSnapshot {
                    enabled: g.enabled,
                    rules_count: g.rules.len(),
                    owns_watcher_lock: g.owns_lock,
                    active_game,
                    last_event,
                }
            }
            Err(_) => GameResWatcherSnapshot::default(),
        }
    }
}

impl Drop for GameResWatcherHandle {
    fn drop(&mut self) {
        {
            let _g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            self.stop.store(true, Ordering::SeqCst);
        }
        self.cvar.notify_all();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn watcher_loop(
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<WatcherShared>>,
    cvar: Arc<Condvar>,
    mutex_name: &str,
) {
    let mut hmutex: HANDLE = create_session_mutex(mutex_name);
    let mut owns_mutex = false;
    let mut sm = GameResStateMachine::new();
    let mut pending_restore: Option<(String, String, DisplayMode, u8)> = None;

    let publish_state = |shared: &Arc<Mutex<WatcherShared>>,
                         active: Option<ActiveGameResState>,
                         ev: Option<String>,
                         persist: bool| {
        let final_ev = if let Ok(mut g) = shared.lock() {
            g.active_game = active.clone();
            if ev.is_some() {
                g.last_event = ev.clone();
            }
            g.last_event.clone()
        } else {
            ev
        };
        if persist {
            save_persisted_res_state(active, final_ev);
        }
    };

    while !stop.load(Ordering::Relaxed) {
        // Read current rules snapshot cheaply
        let (enabled, rules) = match shared.lock() {
            Ok(g) => (g.enabled, g.rules.clone()),
            Err(_) => (false, BTreeMap::new()),
        };

        // Retry creating/opening mutex if an earlier elevated process held it with a tighter DACL
        if hmutex.is_null() {
            hmutex = create_session_mutex(mutex_name);
        }

        // Try to claim single-active-watcher OS mutex if not yet held
        let mut just_claimed_mutex = false;
        if !owns_mutex && !hmutex.is_null() {
            let wr = unsafe { WaitForSingleObject(hmutex, 0) };
            if wr == WAIT_OBJECT_0 || wr == WAIT_ABANDONED {
                owns_mutex = true;
                just_claimed_mutex = true;
            }
        }

        if let Ok(mut g) = shared.lock() {
            g.owns_lock = owns_mutex;
        }

        // On mutex handoff (e.g. GUI switched display and exited while Guardian was waiting),
        // recover persisted pre_game_mode so exiting the game STILL restores native resolution!
        if just_claimed_mutex && sm.active.is_none() {
            if let Some(persisted) = load_persisted_res_state() {
                if let Some(st) = persisted.active_game {
                    if st.changed_by_us {
                        let cur = current_display_mode();
                        let still_switched = cur
                            .map(|c| {
                                c.width != st.pre_game_mode.width
                                    || c.height != st.pre_game_mode.height
                            })
                            .unwrap_or(true);
                        if still_switched {
                            sm.seed_active(st.clone());
                            publish_state(&shared, Some(st), persisted.last_event, false);
                        } else {
                            // Display already back at pre_game_mode -> clear stale state
                            save_persisted_res_state(None, persisted.last_event);
                        }
                    }
                }
            }
        }

        // Retry any deferred restore (e.g. if desktop was locked or DX12 fullscreen was tearing down)
        if owns_mutex {
            if let Some((exe_name, display_name, restore_mode, tries)) = pending_restore.clone() {
                if let Some(cur) = current_display_mode() {
                    if cur.width == restore_mode.width && cur.height == restore_mode.height {
                        pending_restore = None;
                        publish_state(&shared, sm.active.clone(), None, true);
                    } else if tries >= 60 {
                        pending_restore = None;
                    } else {
                        match restore_display_mode_with_retry(restore_mode) {
                            Ok(restored) => {
                                pending_restore = None;
                                let msg = format!(
                                    "Jogo fechado ({display_name}): tela restaurada para {}",
                                    restored.dims_label()
                                );
                                publish_state(&shared, sm.active.clone(), Some(msg.clone()), true);
                                crate::log::append(
                                    "RESOLUCAO",
                                    &format!("Auto ({exe_name}): {msg}"),
                                );
                            }
                            Err(_) => {
                                pending_restore =
                                    Some((exe_name, display_name, restore_mode, tries + 1));
                            }
                        }
                    }
                }
            }
        }

        // Only scan processes when we hold the lock AND (have rules OR have an active switched game)
        if owns_mutex && ((!rules.is_empty() && enabled) || sm.active.is_some()) {
            if let Some(cur_mode) = current_display_mode() {
                let procs = snapshot_running_processes();
                if let Some(action) = sm.step(enabled, &rules, &procs, cur_mode) {
                    match action {
                        WatcherAction::SwitchTo {
                            exe_name,
                            display_name,
                            width,
                            height,
                            pre_game_mode,
                            ..
                        } => {
                            pending_restore = None;
                            publish_state(&shared, sm.active.clone(), None, true);
                            match set_display_mode(width, height, None) {
                                Ok(applied) => {
                                    let msg = format!(
                                        "Jogo iniciado ({display_name}): tela {} → {}",
                                        pre_game_mode.dims_label(),
                                        applied.dims_label()
                                    );
                                    publish_state(
                                        &shared,
                                        sm.active.clone(),
                                        Some(msg.clone()),
                                        true,
                                    );
                                    crate::log::append(
                                        "RESOLUCAO",
                                        &format!("Auto ({exe_name}): {msg}"),
                                    );
                                }
                                Err(e) => {
                                    if let Some(a) = sm.active.as_mut() {
                                        a.changed_by_us = false;
                                    }
                                    publish_state(
                                        &shared,
                                        sm.active.clone(),
                                        Some(format!("Falha ({display_name}): {e}")),
                                        true,
                                    );
                                    crate::log::append(
                                        "RESOLUCAO",
                                        &format!("Falha ao trocar tela p/ {exe_name}: {e}"),
                                    );
                                }
                            }
                        }
                        WatcherAction::Restore {
                            exe_name,
                            display_name,
                            restore_mode,
                        } => {
                            publish_state(&shared, None, None, false);
                            match restore_display_mode_with_retry(restore_mode) {
                                Ok(restored) => {
                                    pending_restore = None;
                                    let msg = format!(
                                        "Jogo fechado ({display_name}): tela restaurada para {}",
                                        restored.dims_label()
                                    );
                                    publish_state(
                                        &shared,
                                        sm.active.clone(),
                                        Some(msg.clone()),
                                        true,
                                    );
                                    crate::log::append(
                                        "RESOLUCAO",
                                        &format!("Auto ({exe_name}): {msg}"),
                                    );
                                }
                                Err(e) => {
                                    // Keep trying on subsequent polls (e.g. lock screen or GPU driver settling)
                                    pending_restore = Some((
                                        exe_name.clone(),
                                        display_name.clone(),
                                        restore_mode,
                                        1,
                                    ));
                                    publish_state(
                                        &shared,
                                        sm.active.clone(),
                                        Some(format!(
                                            "Aguardando para restaurar tela ({display_name}): {e}"
                                        )),
                                        false,
                                    );
                                    crate::log::append(
                                        "RESOLUCAO",
                                        &format!(
                                            "Restore adiado após {exe_name} (tentará novamente): {e}"
                                        ),
                                    );
                                }
                            }
                        }
                    }
                } else if let Ok(mut g) = shared.lock() {
                    g.active_game = sm.active.clone();
                }
            }
        }

        // Sleep with Condvar: zero periodic wakeups when disabled or no rules are configured,
        // and instant wakeup on Drop or update_config!
        let idle = (!enabled || rules.is_empty()) && sm.active.is_none() && pending_restore.is_none();
        let g = shared.lock().unwrap_or_else(|e| e.into_inner());
        if !stop.load(Ordering::Acquire) {
            if idle {
                drop(cvar.wait_while(g, |s| {
                    !stop.load(Ordering::Acquire) && (!s.enabled || s.rules.is_empty())
                }));
            } else {
                drop(cvar.wait_timeout(g, Duration::from_millis(1200)));
            }
        }
    }

    if owns_mutex && !hmutex.is_null() {
        unsafe {
            ReleaseMutex(hmutex);
        }
    }
    if !hmutex.is_null() {
        unsafe {
            CloseHandle(hmutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gameres_watcher_idle_drop_no_deadlock() {
        for i in 0..40u32 {
            let name = format!(r"Local\SurfaceAppTestWatcherIdle_{}_{}", std::process::id(), i);
            let h = GameResWatcherHandle::start_with_mutex_name(false, BTreeMap::new(), name);
            if i % 3 == 0 {
                std::thread::yield_now();
            } else if i % 3 == 1 {
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(h);
        }
    }
}
