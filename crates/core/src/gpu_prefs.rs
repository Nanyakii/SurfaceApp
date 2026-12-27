//! Windows Graphics (GPU per app) registry manager:
//! HKCU\Software\Microsoft\DirectX\UserGpuPreferences
//! - Respects the user's GPU preference unconditionally (never fights manual GPU 1 choices).
//! - Provides safe orphaned-entry cleanup (apps that were uninstalled).
//! - "Modo Tudo na GTX (GPU 1)" forces all user apps (including ones previously on GPU 0)
//!   to `GpuPreference=2;`, tracks every entry it adds, and offers a 1-click undo.
//! - Supports 1-click app restart so running apps immediately migrate to GPU 1 (GTX 1660 Ti).

use crate::config::{
    gpu_registered_path, newest_existing_path, save_with_fallback,
    user_fallback_gpu_registered_path, Config,
};
use crate::gaming::parse_gpu_pref_token;
use crate::{from_wide_slice, to_wide};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{
    CloseHandle, BOOL, ERROR_NO_MORE_ITEMS, HWND, LPARAM, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, SW_SHOWNORMAL, WM_CLOSE,
};

const GPU_REG_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

/// Lightweight utilities, background daemons, and shell/terminal helpers that should
/// never be pinned to the discrete GTX (avoids keeping the dGPU awake on battery/idle).
const DEFAULT_GPU_EXCLUSIONS: &[&str] = &[
    "buscarapida.exe",
    "cliprapido.exe",
    "gerenciadordetarefas.exe",
    "surfaceapp-guardian.exe",
    "surfaceapp.exe",
    "msedgewebview2.exe",
    "lightshot.exe",
    "notepad.exe",
    "tabtip.exe",
    "tailscale-ipn.exe",
    "tailscaled.exe",
    "wsl.exe",
    "wslhost.exe",
    "wslrelay.exe",
    "wslservice.exe",
    "msrdc.exe",
    "ituneshelper.exe",
    "openconsole.exe",
    "windowsterminal.exe",
    "crossdeviceservice.exe",
    "crossdeviceresume.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "wallpaperservice32.exe",
    "wallpaperservice64.exe",
    "textinputhost.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "widgets.exe",
    "widgetservice.exe",
    "phoneexperiencehost.exe",
    "onedrive.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "conhost.exe",
    "explorer.exe",
];

pub fn is_default_excluded(fname_lower: &str) -> bool {
    DEFAULT_GPU_EXCLUSIONS.contains(&fname_lower)
}

#[derive(Debug, Clone, Default)]
pub struct GpuPrefsSummary {
    pub total_windows_entries: usize,
    pub orphaned_entries: usize,
    pub registered_by_app: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub added_high_perf: usize,
    pub removed_orphans: usize,
}

/// Retained for API compatibility as a strict no-op: SurfaceApp NEVER overrides or forces
/// `surfaceapp.exe` back to Intel GPU 0 behind the user's back.
pub fn pin_self_to_igpu() {}

fn merge_gpu_pref_value(existing_val: &str, gpu_pref_num: u8) -> String {
    let mut parts: Vec<String> = existing_val
        .split(';')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && !p.starts_with("GpuPreference="))
        .collect();
    parts.push(format!("GpuPreference={gpu_pref_num}"));
    format!("{};", parts.join(";"))
}

/// Unconditionally set an executable (or UWP AUMID) to GPU 1 (GTX 1660 Ti = `GpuPreference=2;`),
/// overriding any previous `GpuPreference=1;` while preserving unrelated DirectX flags.
/// Returns `Ok(true)` if updated, `Ok(false)` if already on GPU 1.
pub fn force_exe_to_gpu1_preserving_flags(exe_path: &str) -> Result<bool, u32> {
    let existing = read_all_entries();
    let cur_val = existing
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(exe_path))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    if parse_gpu_pref_token(cur_val) == Some(2) {
        return Ok(false);
    }
    let new_val = merge_gpu_pref_value(cur_val, 2);
    set_reg_gpu_pref(exe_path, &new_val)?;
    Ok(true)
}

fn remove_gpu_pref_preserving_flags(exe_path: &str, existing_val: &str) -> Result<(), u32> {
    let parts: Vec<String> = existing_val
        .split(';')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && !p.starts_with("GpuPreference="))
        .collect();
    if parts.is_empty() {
        delete_reg_gpu_pref(exe_path)
    } else {
        let joined = format!("{};", parts.join(";"));
        set_reg_gpu_pref(exe_path, &joined)
    }
}

pub fn summarize() -> GpuPrefsSummary {
    let entries = read_all_entries();
    let total_windows_entries = entries
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("DirectXUserGlobalSettings"))
        .count();
    let orphaned_entries = entries
        .iter()
        .filter(|(k, _)| {
            !k.eq_ignore_ascii_case("DirectXUserGlobalSettings")
                && k.contains('\\')
                && !Path::new(k).exists()
        })
        .count();
    let registered_by_app = load_registered().len();

    GpuPrefsSummary {
        total_windows_entries,
        orphaned_entries,
        registered_by_app,
    }
}

/// Remove only entries pointing to executables that no longer exist on disk.
pub fn clean_orphans_only() -> usize {
    let entries = read_all_entries();
    let mut reg_set = load_registered();
    let mut removed = 0usize;
    let mut dirty = false;

    for (path, _) in entries {
        if path.eq_ignore_ascii_case("DirectXUserGlobalSettings") || !path.contains('\\') {
            continue;
        }
        if !Path::new(&path).exists() {
            if delete_reg_gpu_pref(&path).is_ok() {
                removed += 1;
                if reg_set.remove(&path.to_ascii_lowercase()) {
                    dirty = true;
                }
                crate::log::append("GPU", &format!("Entrada de app removido limpa: {path}"));
            }
        }
    }
    if dirty {
        save_registered(&reg_set);
    }
    removed
}

/// Run scan: always cleans orphaned entries; only registers apps on GTX if `cfg.gpu_modo_tudo == true`.
pub fn scan_and_apply(cfg: &Config) -> ScanReport {
    let mut report = ScanReport::default();
    report.removed_orphans = clean_orphans_only();

    if !cfg.gpu_modo_tudo {
        return report;
    }

    let existing = read_all_entries();
    let mut reg_set = load_registered();
    let windir = std::env::var("windir")
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .to_ascii_lowercase();

    // Case-insensitive deduplicated map: lowercase key -> original case path or UWP AUMID
    let mut candidates: BTreeMap<String, String> = BTreeMap::new();
    let mut insert_cand = |s: String| {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            candidates
                .entry(trimmed.to_ascii_lowercase())
                .or_insert_with(|| trimmed.to_string());
        }
    };

    let mut running_raw = BTreeSet::new();
    collect_running_user_exes(&mut running_raw);
    for p in running_raw {
        insert_cand(p);
    }

    let mut lnk_raw = BTreeSet::new();
    collect_start_menu_exes(&mut lnk_raw);
    for p in lnk_raw {
        insert_cand(p);
    }

    // Include ALL installed games (Steam libraries, C:\JogosAll, Riot, Minecraft, Roblox)
    for (_, path) in crate::gaming::discover_installed_game_exes() {
        insert_cand(path.to_string_lossy().to_string());
    }

    // Include any game with a saved per-game resolution rule
    for rule in cfg.game_resolutions.values() {
        insert_cand(rule.exe_path.clone());
    }

    // Include every existing registered user app AND UWP/Store AUMID (even ones stuck on GPU 0 = 1!)
    for (k, _) in &existing {
        if !k.eq_ignore_ascii_case("DirectXUserGlobalSettings")
            && (k.contains('\\') || k.contains('!'))
        {
            insert_cand(k.clone());
        }
    }

    let mut reg_dirty = false;
    for (lower, entry_key) in candidates {
        let is_uwp = !entry_key.contains('\\') && entry_key.contains('!');
        if !is_uwp {
            if !lower.ends_with(".exe") || !Path::new(&entry_key).exists() {
                continue;
            }
            if lower.starts_with(&windir) {
                continue;
            }
            let fname = Path::new(&entry_key)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if fname.contains("unins")
                || fname.contains("desinstal")
                || fname.contains("setup")
                || is_default_excluded(&fname)
            {
                continue;
            }
        }
        if cfg
            .gpu_excecoes
            .iter()
            .any(|ex| !ex.trim().is_empty() && lower.contains(&ex.trim().to_ascii_lowercase()))
        {
            continue;
        }
        let cur_val = existing
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&entry_key))
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        // Only skip if ALREADY set to GPU 1 (GTX 1660 Ti = GpuPreference=2).
        // Unconditionally override GpuPreference=1 (GPU 0 Intel) -> GpuPreference=2 (GPU 1 GTX)!
        if parse_gpu_pref_token(cur_val) == Some(2) {
            continue;
        }
        let new_val = merge_gpu_pref_value(cur_val, 2);
        if set_reg_gpu_pref(&entry_key, &new_val).is_ok() {
            if reg_set.insert(lower) {
                reg_dirty = true;
            }
            report.added_high_perf += 1;
        }
    }

    if reg_dirty {
        save_registered(&reg_set);
    }
    if report.added_high_perf > 0 || report.removed_orphans > 0 {
        crate::log::append(
            "GPU",
            &format!(
                "Varredura: {} em alto desempenho (GPU 1 GTX), {} entrada(s) de apps removidos limpas.",
                report.added_high_perf, report.removed_orphans
            ),
        );
    }
    report
}

/// Undo ALL entries added by SurfaceApp and disable "Modo Tudo na GTX" cleanly.
pub fn undo_all_and_disable(cfg: &mut Config) -> usize {
    let reg_set = load_registered();
    let existing = read_all_entries();
    let mut removed = 0usize;

    for (path, val) in existing {
        if reg_set.contains(&path.to_ascii_lowercase()) {
            if remove_gpu_pref_preserving_flags(&path, &val).is_ok() {
                removed += 1;
            }
        }
    }
    save_registered(&BTreeSet::new());
    cfg.gpu_modo_tudo = false;
    let _ = cfg.save();
    crate::log::append(
        "GPU",
        &format!("Modo tudo na GTX desativado: {removed} programa(s) voltaram ao padrão do Windows."),
    );
    removed
}

fn read_all_entries() -> Vec<(String, String)> {
    let sub = to_wide(GPU_REG_SUBKEY);
    let mut out = Vec::new();
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) != 0 {
            return out;
        }
        let mut idx: u32 = 0;
        let mut name_buf = vec![0u16; 1024];
        let mut data_buf = vec![0u8; 2048];
        loop {
            let mut nlen = name_buf.len() as u32;
            let mut dlen = data_buf.len() as u32;
            let mut ty: u32 = 0;
            let rc = RegEnumValueW(
                h,
                idx,
                name_buf.as_mut_ptr(),
                &mut nlen,
                std::ptr::null_mut(),
                &mut ty,
                data_buf.as_mut_ptr(),
                &mut dlen,
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == 0 {
                let name = String::from_utf16_lossy(&name_buf[..nlen as usize]);
                let val = if ty == REG_SZ && dlen >= 2 {
                    let u16s = std::slice::from_raw_parts(
                        data_buf.as_ptr() as *const u16,
                        (dlen as usize) / 2,
                    );
                    from_wide_slice(u16s)
                } else {
                    String::new()
                };
                out.push((name, val));
            }
            idx += 1;
        }
        RegCloseKey(h);
    }
    out
}

fn set_reg_gpu_pref(exe_path: &str, value: &str) -> Result<(), u32> {
    let sub = to_wide(GPU_REG_SUBKEY);
    let name = to_wide(exe_path);
    let val = to_wide(value);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        let mut disp: u32 = 0;
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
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
            name.as_ptr(),
            0,
            REG_SZ,
            val.as_ptr() as *const u8,
            (val.len() * 2) as u32,
        );
        RegCloseKey(h);
        if rc2 == 0 { Ok(()) } else { Err(rc2) }
    }
}

fn delete_reg_gpu_pref(exe_path: &str) -> Result<(), u32> {
    let sub = to_wide(GPU_REG_SUBKEY);
    let name = to_wide(exe_path);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut h);
        if rc != 0 {
            return Err(rc);
        }
        let rc2 = RegDeleteValueW(h, name.as_ptr());
        RegCloseKey(h);
        if rc2 == 0 { Ok(()) } else { Err(rc2) }
    }
}

fn load_registered() -> BTreeSet<String> {
    let chosen = newest_existing_path(gpu_registered_path(), user_fallback_gpu_registered_path());
    fs::read_to_string(&chosen)
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_ascii_lowercase())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn save_registered(set: &BTreeSet<String>) {
    let content: String = set.iter().map(|s| format!("{s}\n")).collect();
    let _ = save_with_fallback(
        &gpu_registered_path(),
        user_fallback_gpu_registered_path(),
        &content,
    );
}

/// Snapshot of running processes keyed by lowercase full path (and separately lowercase exe filename
/// for processes whose path could not be queried due to anti-cheat / elevation).
#[derive(Debug, Clone, Default)]
pub struct RunningAppsSnapshot {
    /// full_path_lower -> (original_full_path, pids)
    pub by_path: BTreeMap<String, (String, Vec<u32>)>,
    /// exe_filename_lower -> pids (all processes with this filename)
    pub by_name: BTreeMap<String, Vec<u32>>,
    /// exe_filename_lower -> pids whose full image path could NOT be read (anti-cheat / elevated)
    pub by_name_unreadable: BTreeMap<String, Vec<u32>>,
}

impl RunningAppsSnapshot {
    pub fn is_exe_running(&self, exe_path: &str) -> bool {
        let low = exe_path.trim().to_ascii_lowercase();
        if self.by_path.contains_key(&low) {
            return true;
        }
        let name = Path::new(exe_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.is_empty() {
            return false;
        }
        if low.contains('\\') {
            // Only fall back to filename when OpenProcess could not read the running process's path
            // (anti-cheat / elevated), preventing false matches between different folders with same .exe name.
            self.by_name_unreadable.contains_key(&name)
        } else {
            self.by_name.contains_key(&name)
        }
    }
}

pub fn snapshot_running_apps() -> RunningAppsSnapshot {
    let mut out = RunningAppsSnapshot::default();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return out;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut path_buf = vec![0u16; 1024];
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let pid = pe.th32ProcessID;
                let fname = from_wide_slice(&pe.szExeFile).to_ascii_lowercase();
                if !fname.is_empty() {
                    out.by_name.entry(fname.clone()).or_default().push(pid);
                }
                let mut got_path = false;
                let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !hp.is_null() {
                    let mut len = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(hp, 0, path_buf.as_mut_ptr(), &mut len) != 0
                        && len > 0
                    {
                        let p = String::from_utf16_lossy(&path_buf[..len as usize]);
                        let low = p.to_ascii_lowercase();
                        out.by_path
                            .entry(low)
                            .or_insert_with(|| (p, Vec::new()))
                            .1
                            .push(pid);
                        got_path = true;
                    }
                    CloseHandle(hp);
                }
                if !got_path && !fname.is_empty() {
                    out.by_name_unreadable.entry(fname).or_default().push(pid);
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

struct ClosePidCtx {
    pids: Vec<u32>,
}

unsafe extern "system" fn enum_close_pid_windows(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &*(lparam as *const ClosePidCtx);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if ctx.pids.contains(&pid) {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    1
}

/// Restart a running app executable so Windows DirectX/DXGI immediately applies its updated
/// GPU preference (e.g., migrating an app from GPU 0 Intel to GPU 1 GTX 1660 Ti!).
pub fn restart_app_exe(exe_path: &str) -> Result<String, String> {
    let clean = exe_path.trim().trim_matches('"');
    let path = Path::new(clean);
    if !path.exists() {
        return Err("Arquivo executável não encontrado no disco.".to_string());
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        fname.as_str(),
        "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "lsass.exe"
            | "services.exe"
            | "smss.exe"
            | "dwm.exe"
            | "explorer.exe"
            | "system"
    ) {
        return Err("Processo crítico do Windows não pode ser reiniciado por aqui.".to_string());
    }

    let self_pid = unsafe { GetCurrentProcessId() };
    let self_exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_self = clean.to_ascii_lowercase() == self_exe;

    if is_self {
        let dir = path
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default();
        let verb = to_wide("open");
        let file = to_wide(clean);
        let work = to_wide(&dir);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                work.as_ptr(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if rc > 32 {
            crate::log::append("GPU", "Nova instância do SurfaceApp aberta para aplicar GPU.");
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(250));
                std::process::exit(0);
            });
            return Ok("Reiniciando SurfaceApp na GPU escolhida...".to_string());
        }
        return Err("Não foi possível reabrir o SurfaceApp.".to_string());
    }

    let snap = snapshot_running_apps();
    let mut pids: Vec<u32> = snap
        .by_path
        .get(&clean.to_ascii_lowercase())
        .map(|(_, v)| v.clone())
        .or_else(|| snap.by_name_unreadable.get(&fname).cloned())
        .unwrap_or_default();
    pids.retain(|&p| p != self_pid);

    let was_running = !pids.is_empty();
    if was_running {
        // 1. Ask top-level windows to close gracefully first
        let ctx = ClosePidCtx { pids: pids.clone() };
        unsafe {
            EnumWindows(Some(enum_close_pid_windows), &ctx as *const _ as LPARAM);
        }

        // Wait up to 650ms for graceful exit, then force-close remaining
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(650);
        let mut access_denied = 0usize;
        for &pid in &pids {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            let hp = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
            if !hp.is_null() {
                let wr = unsafe { WaitForSingleObject(hp, rem.as_millis() as u32) };
                if wr != WAIT_OBJECT_0 {
                    unsafe {
                        TerminateProcess(hp, 0);
                        WaitForSingleObject(hp, 350);
                    }
                }
                unsafe { CloseHandle(hp) };
            } else {
                access_denied += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(220));

        // Verify that the old PIDs actually exited so we NEVER lie or spawn a useless duplicate
        let after = snapshot_running_apps();
        let still_alive = pids.iter().any(|pid| {
            after
                .by_name
                .get(&fname)
                .map(|v| v.contains(pid))
                .unwrap_or(false)
        });
        if still_alive {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname);
            return Err(if access_denied > 0 {
                format!(
                    "Não foi possível fechar '{stem}' (rodando como Administrador ou protegido por anti-cheat). Feche o app manualmente (ou ative o Modo Administrador) e abra novamente."
                )
            } else {
                format!(
                    "'{stem}' ainda está aberto e recusou fechar. Feche-o manualmente e abra novamente para migrar de GPU."
                )
            });
        }
    }

    let dir = path
        .parent()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();
    let verb = to_wide("open");
    let file = to_wide(clean);
    let work = to_wide(&dir);
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            work.as_ptr(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if rc > 32 {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("App");
        crate::log::append("GPU", &format!("App reiniciado para aplicar GPU: {clean}"));
        if was_running {
            Ok(format!("{stem} reiniciado para rodar na GPU selecionada!"))
        } else {
            Ok(format!("{stem} aberto na GPU selecionada!"))
        }
    } else {
        Err(format!("Não foi possível reabrir '{fname}' (código {rc})."))
    }
}

fn collect_running_user_exes(out: &mut BTreeSet<String>) {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut path_buf = vec![0u16; 1024];
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pe.th32ProcessID);
                if !hp.is_null() {
                    let mut len = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(hp, 0, path_buf.as_mut_ptr(), &mut len) != 0
                        && len > 0
                    {
                        let p = String::from_utf16_lossy(&path_buf[..len as usize]);
                        out.insert(p);
                    }
                    CloseHandle(hp);
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
}

fn collect_start_menu_exes(out: &mut BTreeSet<String>) {
    let mut roots = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    for root in roots {
        walk_lnk_targets(&root, out, 0);
    }
}

fn walk_lnk_targets(dir: &Path, out: &mut BTreeSet<String>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_lnk_targets(&p, out, depth + 1);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            if let Some(target) = parse_lnk_exe_fast(&p) {
                out.insert(target);
            }
        }
    }
}

/// Lightweight zero-COM extraction of embedded `.exe` path inside `.lnk` files
/// (supports both ASCII and UTF-16LE paths across any Windows drive letter `A:\`..`Z:\`).
fn parse_lnk_exe_fast(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 76 || &bytes[0..4] != b"\x4C\x00\x00\x00" {
        return None;
    }

    // 1. Scan ASCII strings for `<Drive>:\...\.exe`
    if let Some(found) = extract_exe_from_text(&String::from_utf8_lossy(&bytes)) {
        return Some(found);
    }

    // 2. Scan UTF-16LE strings (both even and odd byte alignments) for `<Drive>:\...\.exe`
    for offset in [0usize, 1usize] {
        if bytes.len() > offset + 8 {
            let u16s: Vec<u16> = bytes[offset..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let text = String::from_utf16_lossy(&u16s);
            if let Some(found) = extract_exe_from_text(&text) {
                return Some(found);
            }
        }
    }
    None
}

fn extract_exe_from_text(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i + 6 < bytes.len() {
        if bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':' && bytes[i + 2] == b'\\' {
            if text.is_char_boundary(i) {
                let slice = &text[i..];
                let end = slice
                    .find(|c: char| c == '\0' || c == '\r' || c == '\n' || c == '"')
                    .unwrap_or(slice.len())
                    .min(260);
                let cand = &slice[..end];
                if let Some(exe_pos) = cand.to_ascii_lowercase().find(".exe") {
                    let full = &cand[..exe_pos + 4];
                    if Path::new(full).exists() {
                        return Some(full.to_string());
                    }
                }
            }
        }
        i += 1;
    }
    None
}
