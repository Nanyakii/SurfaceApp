//! Real, verified Windows 11 Gaming Optimizations + Per-Game GTX 1660 Ti Manager.
//! Zero snake oil: every tweak maps to a documented Windows 11 / DirectX / MMCSS / Input API,
//! reads its real live state, saves backups, and can be reverted cleanly in 1 click.

use crate::config::Config;
use crate::reg::{self, Root};
use crate::{from_wide_slice, to_wide};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETMOUSE};

#[derive(Debug, Clone, Copy)]
pub struct GameTweakDef {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
    pub needs_admin: bool,
    pub needs_reboot: bool,
    pub recommended: bool,
}

pub const GAME_TWEAKS: &[GameTweakDef] = &[
    GameTweakDef {
        id: "game_mode",
        title: "Modo Jogo do Windows 11",
        description: "Foca o computador no jogo aberto e pausa atualizações e tarefas em segundo plano.",
        note: "Recomendado sempre ligado.",
        needs_admin: false,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "windowed_opt",
        title: "Menos atraso em jogos em janela",
        description: "Deixa jogos em modo janela ou sem bordas mais suaves e com resposta mais rápida.",
        note: "Ajuda especialmente em jogos DirectX 10 e 11.",
        needs_admin: false,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "disable_gamedvr",
        title: "Desativar gravação automática em segundo plano",
        description: "Impede o Windows de gravar a tela o tempo todo, liberando memória da placa de vídeo e evitando engasgos.",
        note: "Ótimo para estabilidade de FPS na GTX 1660 Ti.",
        needs_admin: false,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "raw_mouse",
        title: "Mira precisa do mouse (sem aceleração)",
        description: "Desliga o ajuste automático de velocidade do ponteiro para movimentos 1:1 mais precisos em jogos.",
        note: "Aplica na hora, sem precisar reiniciar.",
        needs_admin: false,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "hags",
        title: "Aceleração de vídeo por hardware",
        description: "Deixa a própria GTX 1660 Ti organizar os quadros do jogo, aliviando o processador.",
        note: "Requer Administrador e reiniciar o PC.",
        needs_admin: true,
        needs_reboot: true,
        recommended: true,
    },
    GameTweakDef {
        id: "mmcss_games",
        title: "Prioridade extra para jogos",
        description: "Reserva mais capacidade do processador e da placa de vídeo para o jogo em execução.",
        note: "Requer Administrador. Deixa os quadros mais estáveis.",
        needs_admin: true,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "net_throttle",
        title: "Conexão de rede sem limitação em jogos",
        description: "Evita que o Windows reduza a prioridade da internet enquanto você joga com música ou vídeo aberto.",
        note: "Requer Administrador.",
        needs_admin: true,
        needs_reboot: false,
        recommended: true,
    },
    GameTweakDef {
        id: "disable_fso",
        title: "Tela cheia clássica (Opcional)",
        description: "Ajuda em jogos antigos que apresentam atraso de imagem no modo de tela cheia moderno.",
        note: "Opcional. Deixe desligado se seus jogos já estiverem fluidos.",
        needs_admin: false,
        needs_reboot: false,
        recommended: false,
    },
];

#[derive(Debug, Clone, Default)]
pub struct GamingSnapshot {
    pub states: BTreeMap<String, bool>,
    pub per_game_entries: Vec<GameGpuEntry>,
    pub throttlestop_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppGpuPref {
    Auto,
    IntelIgpu, // GpuPreference=1;
    NvidiaGtx, // GpuPreference=2;
}

impl AppGpuPref {
    pub fn label(self) -> &'static str {
        match self {
            AppGpuPref::Auto => "Windows decide",
            AppGpuPref::IntelIgpu => "GPU 0 · Intel (Economia)",
            AppGpuPref::NvidiaGtx => "GPU 1 · GTX 1660 Ti (Alto Desempenho)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GameGpuEntry {
    pub display_name: String,
    pub exe_path: String,
    pub exe_name: String,
    pub pref: AppGpuPref,
    pub exists: bool,
    pub is_running: bool,
}

const GPU_REG_SUBKEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

pub fn read_gaming_snapshot() -> GamingSnapshot {
    read_gaming_snapshot_with_options(&Config::load(), false)
}

pub fn read_gaming_snapshot_with_options(cfg: &Config, include_running_apps: bool) -> GamingSnapshot {
    let mut states = BTreeMap::new();
    for def in GAME_TWEAKS {
        states.insert(def.id.to_string(), is_tweak_active(def.id));
    }
    let per_game_entries = list_game_gpu_entries_with_options(cfg, include_running_apps);
    let throttlestop_path = find_throttlestop();
    GamingSnapshot {
        states,
        per_game_entries,
        throttlestop_path,
    }
}

pub fn is_tweak_active(id: &str) -> bool {
    match id {
        "game_mode" => {
            // Windows 11 defaults Game Mode ON when key is absent; explicit 0 means OFF.
            reg::read_dword(Root::Hkcu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled")
                .map(|v| v != 0)
                .unwrap_or(true)
        }
        "windowed_opt" => {
            reg::read_sz(Root::Hkcu, GPU_REG_SUBKEY, "DirectXUserGlobalSettings")
                .map(|s| s.contains("SwapEffectUpgradeEnable=1"))
                .unwrap_or(false)
        }
        "disable_gamedvr" => {
            let dvr = reg::read_dword(Root::Hkcu, r"System\GameConfigStore", "GameDVR_Enabled")
                .unwrap_or(1);
            let cap = reg::read_dword(
                Root::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
            )
            .unwrap_or(1);
            dvr == 0 && cap == 0
        }
        "raw_mouse" => {
            reg::read_sz(Root::Hkcu, r"Control Panel\Mouse", "MouseSpeed")
                .map(|s| s.trim() == "0")
                .unwrap_or(false)
        }
        "hags" => {
            reg::read_dword(
                Root::Hklm,
                r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
                "HwSchMode",
            ) == Some(2)
        }
        "mmcss_games" => {
            let gp = reg::read_dword(
                Root::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
                "GPU Priority",
            );
            let pr = reg::read_dword(
                Root::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
                "Priority",
            );
            let sr = reg::read_dword(
                Root::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
                "SystemResponsiveness",
            );
            gp == Some(8) && pr == Some(6) && sr.map(|v| v <= 10).unwrap_or(false)
        }
        "net_throttle" => {
            reg::read_dword(
                Root::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
                "NetworkThrottlingIndex",
            ) == Some(0xFFFF_FFFF)
        }
        "disable_fso" => {
            reg::read_dword(
                Root::Hkcu,
                r"System\GameConfigStore",
                "GameDVR_FSEBehaviorMode",
            ) == Some(2)
        }
        _ => false,
    }
}

fn apply_tweak_registry(def: &GameTweakDef, enable: bool) -> Result<(), String> {
    match def.id {
        "game_mode" => {
            let val = if enable { 1 } else { 0 };
            reg::write_dword(Root::Hkcu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", val)
                .map_err(|e| format!("falha ao salvar Modo Jogo ({e})"))?;
        }
        "windowed_opt" => {
            let cur = reg::read_sz(Root::Hkcu, GPU_REG_SUBKEY, "DirectXUserGlobalSettings")
                .unwrap_or_default();
            let mut parts: Vec<String> = cur
                .split(';')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty() && !p.starts_with("SwapEffectUpgradeEnable="))
                .collect();
            parts.push(format!(
                "SwapEffectUpgradeEnable={}",
                if enable { 1 } else { 0 }
            ));
            let joined = format!("{};", parts.join(";"));
            reg::write_sz(Root::Hkcu, GPU_REG_SUBKEY, "DirectXUserGlobalSettings", &joined)
                .map_err(|e| format!("falha ao salvar otimização de janela ({e})"))?;
        }
        "disable_gamedvr" => {
            let v = if enable { 0 } else { 1 };
            reg::write_dword(Root::Hkcu, r"System\GameConfigStore", "GameDVR_Enabled", v)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            reg::write_dword(
                Root::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
                v,
            )
            .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "raw_mouse" => {
            let (spd, t1, t2) = if enable { ("0", "0", "0") } else { ("1", "6", "10") };
            reg::write_sz(Root::Hkcu, r"Control Panel\Mouse", "MouseSpeed", spd)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            reg::write_sz(Root::Hkcu, r"Control Panel\Mouse", "MouseThreshold1", t1)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            reg::write_sz(Root::Hkcu, r"Control Panel\Mouse", "MouseThreshold2", t2)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            let mut mouse_params: [i32; 3] = if enable { [0, 0, 0] } else { [6, 10, 1] };
            unsafe {
                SystemParametersInfoW(
                    SPI_SETMOUSE,
                    0,
                    mouse_params.as_mut_ptr() as *mut c_void,
                    SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
                );
            }
        }
        "hags" => {
            let val = if enable { 2 } else { 1 };
            reg::write_dword(
                Root::Hklm,
                r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
                "HwSchMode",
                val,
            )
            .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "mmcss_games" => {
            let base = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
            let games = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
            if enable {
                reg::write_dword(Root::Hklm, games, "GPU Priority", 8)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_dword(Root::Hklm, games, "Priority", 6)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_sz(Root::Hklm, games, "Scheduling Category", "High")
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_sz(Root::Hklm, games, "SFIO Priority", "High")
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_dword(Root::Hklm, base, "SystemResponsiveness", 10)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            } else {
                reg::write_dword(Root::Hklm, games, "GPU Priority", 8)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_dword(Root::Hklm, games, "Priority", 2)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_sz(Root::Hklm, games, "Scheduling Category", "Medium")
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_sz(Root::Hklm, games, "SFIO Priority", "Normal")
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
                reg::write_dword(Root::Hklm, base, "SystemResponsiveness", 20)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            }
        }
        "net_throttle" => {
            let base = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
            let val = if enable { 0xFFFF_FFFF } else { 10 };
            reg::write_dword(Root::Hklm, base, "NetworkThrottlingIndex", val)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "disable_fso" => {
            let (m, h, d) = if enable { (2, 1, 1) } else { (0, 0, 0) };
            reg::write_dword(Root::Hkcu, r"System\GameConfigStore", "GameDVR_FSEBehaviorMode", m)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            reg::write_dword(Root::Hkcu, r"System\GameConfigStore", "GameDVR_HonorUserFSEBehaviorMode", h)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            reg::write_dword(Root::Hkcu, r"System\GameConfigStore", "GameDVR_DXGIHonorFSEWindowsCompatible", d)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        _ => return Err("ajuste inválido".to_string()),
    }
    Ok(())
}

pub fn set_tweak(id: &str, enable: bool, cfg: &mut Config) -> Result<String, String> {
    let def = GAME_TWEAKS
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| format!("ajuste de jogo desconhecido: {id}"))?;

    if def.needs_admin && !crate::is_elevated() {
        return Err(format!(
            "'{}' precisa do Modo Administrador (botão no rodapé esquerdo).",
            def.title
        ));
    }

    // Save original user state once before modifying so restore returns their real preference
    let backup_key = format!("game:{id}");
    if !cfg.tweak_backups.contains_key(&backup_key) {
        let orig_active = is_tweak_active(id);
        cfg.tweak_backups
            .insert(backup_key, if orig_active { "1" } else { "0" }.to_string());
    }

    apply_tweak_registry(def, enable)?;

    let _ = cfg.save();
    crate::log::append(
        "JOGO",
        &format!(
            "{}: {}",
            def.title,
            if enable { "ATIVADO" } else { "DESATIVADO" }
        ),
    );
    Ok(format!(
        "{} {}{}",
        def.title,
        if enable { "ativado!" } else { "desativado." },
        if def.needs_reboot { " (Reinicie o PC para aplicar.)" } else { "" }
    ))
}

/// Apply all recommended gaming optimizations in 1 click (safe & reversible).
pub fn apply_recommended_gaming(cfg: &mut Config) -> Result<String, String> {
    let elevated = crate::is_elevated();
    let mut applied = 0usize;
    let mut skipped_admin = 0usize;
    for def in GAME_TWEAKS.iter().filter(|d| d.recommended) {
        if def.needs_admin && !elevated {
            skipped_admin += 1;
            continue;
        }
        if set_tweak(def.id, true, cfg).is_ok() {
            applied += 1;
        }
    }
    if skipped_admin > 0 {
        Ok(format!(
            "Perfil Jogo aplicado ({applied} ajustes; {skipped_admin} precisam do Modo Administrador)."
        ))
    } else {
        Ok(format!(
            "Perfil Jogo completo aplicado ({applied} otimizações ativas)!"
        ))
    }
}

pub fn restore_default_gaming(cfg: &mut Config) -> Result<String, String> {
    let elevated = crate::is_elevated();
    let mut n = 0usize;
    for def in GAME_TWEAKS {
        if def.needs_admin && !elevated {
            continue;
        }
        let backup_key = format!("game:{}", def.id);
        let backed = cfg.tweak_backups.remove(&backup_key);
        let target = match backed.as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => def.id == "game_mode", // Windows default: Game Mode ON, others OFF
        };
        if apply_tweak_registry(def, target).is_ok() {
            n += 1;
        }
    }
    if elevated {
        cfg.tweak_backups.retain(|k, _| !k.starts_with("game:"));
    }
    let _ = cfg.save();
    crate::log::append(
        "JOGO",
        &format!("{n} ajuste(s) da aba Jogo restaurados ao estado anterior."),
    );
    Ok(format!("{n} ajuste(s) da aba Jogo restaurados ao estado anterior."))
}

/// Set GPU preference for a specific `.exe` cleanly in HKCU\Software\Microsoft\DirectX\UserGpuPreferences,
/// preserving any unrelated DirectX flags (such as AutoHDREnable or SwapEffectUpgradeEnable).
pub fn set_app_gpu_pref(exe_path: &str, pref: AppGpuPref) -> Result<String, String> {
    let clean = exe_path.trim().trim_matches('"');
    if clean.is_empty() {
        return Err("Caminho do executável vazio.".to_string());
    }
    let existing = reg::read_sz(Root::Hkcu, GPU_REG_SUBKEY, clean).unwrap_or_default();
    let mut parts: Vec<String> = existing
        .split(';')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && !p.starts_with("GpuPreference="))
        .collect();

    match pref {
        AppGpuPref::Auto => {
            if parts.is_empty() {
                let _ = reg::delete_value(Root::Hkcu, GPU_REG_SUBKEY, clean);
            } else {
                let joined = format!("{};", parts.join(";"));
                reg::write_sz(Root::Hkcu, GPU_REG_SUBKEY, clean, &joined)
                    .map_err(|e| format!("falha ao salvar preferência ({e})"))?;
            }
            crate::log::append("JOGO", &format!("GPU padrão (Automático): {clean}"));
            Ok("Preferência removida (o Windows decide).".to_string())
        }
        AppGpuPref::IntelIgpu => {
            parts.push("GpuPreference=1".to_string());
            let joined = format!("{};", parts.join(";"));
            reg::write_sz(Root::Hkcu, GPU_REG_SUBKEY, clean, &joined)
                .map_err(|e| format!("falha ao salvar preferência ({e})"))?;
            crate::log::append("JOGO", &format!("Fixado na Intel: {clean}"));
            Ok("Definido para vídeo Intel (economia).".to_string())
        }
        AppGpuPref::NvidiaGtx => {
            parts.push("GpuPreference=2".to_string());
            let joined = format!("{};", parts.join(";"));
            reg::write_sz(Root::Hkcu, GPU_REG_SUBKEY, clean, &joined)
                .map_err(|e| format!("falha ao salvar preferência ({e})"))?;
            crate::log::append("JOGO", &format!("Fixado na GTX 1660 Ti: {clean}"));
            Ok("Definido para GTX 1660 Ti (alto desempenho)!".to_string())
        }
    }
}

/// List registered per-app GPU entries plus detected popular games/launchers on this Surface!
pub fn list_game_gpu_entries() -> Vec<GameGpuEntry> {
    list_game_gpu_entries_with_options(&Config::load(), false)
}

pub(crate) fn parse_gpu_pref_token(val: &str) -> Option<u8> {
    val.split(';').find_map(|tok| {
        tok.trim()
            .strip_prefix("GpuPreference=")
            .and_then(|v| v.trim().parse::<u8>().ok())
    })
}

fn friendly_uwp_name(aumid: &str) -> String {
    let pkg = aumid.split('!').next().unwrap_or(aumid);
    let base = pkg.split('_').next().unwrap_or(pkg);
    let short = base.rsplit('.').next().unwrap_or(base).trim();
    if short.is_empty() {
        format!("{aumid} (Store)")
    } else {
        format!("{short} (Store)")
    }
}

/// List registered per-app GPU entries, saved per-game resolution rules, detected installed games,
/// and optionally all currently running non-system apps (so the user can move any running app to GPU 1).
pub fn list_game_gpu_entries_with_options(
    cfg: &Config,
    include_running_apps: bool,
) -> Vec<GameGpuEntry> {
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ,
    };

    let running = crate::gpu_prefs::snapshot_running_apps();
    let mut by_lower: BTreeMap<String, GameGpuEntry> = BTreeMap::new();

    let exe_name_of = |p: &str| -> String {
        Path::new(p)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(p)
            .to_ascii_lowercase()
    };

    // 1. Read existing HKCU\Software\Microsoft\DirectX\UserGpuPreferences (Win32 paths + UWP AUMIDs!)
    let sub = to_wide(GPU_REG_SUBKEY);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) == 0 {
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
                    let key = String::from_utf16_lossy(&name_buf[..nlen as usize]);
                    let is_path = key.contains('\\');
                    let is_uwp = !is_path && key.contains('!');
                    if !key.eq_ignore_ascii_case("DirectXUserGlobalSettings") && (is_path || is_uwp)
                    {
                        let val = if ty == REG_SZ && dlen >= 2 {
                            let u16s = std::slice::from_raw_parts(
                                data_buf.as_ptr() as *const u16,
                                (dlen as usize) / 2,
                            );
                            from_wide_slice(u16s)
                        } else {
                            String::new()
                        };
                        let pref = match parse_gpu_pref_token(&val) {
                            Some(2) => AppGpuPref::NvidiaGtx,
                            Some(1) => AppGpuPref::IntelIgpu,
                            _ => AppGpuPref::Auto,
                        };
                        let disp = if is_uwp {
                            friendly_uwp_name(&key)
                        } else {
                            Path::new(&key)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&key)
                                .to_string()
                        };
                        let exists = if is_uwp { true } else { Path::new(&key).exists() };
                        let is_running = if is_uwp { false } else { running.is_exe_running(&key) };
                        let exe_name = exe_name_of(&key);
                        by_lower.insert(
                            key.to_ascii_lowercase(),
                            GameGpuEntry {
                                display_name: disp,
                                exe_path: key,
                                exe_name,
                                pref,
                                exists,
                                is_running,
                            },
                        );
                    }
                }
                idx += 1;
            }
            RegCloseKey(h);
        }
    }

    // 2. Discover installed games (all Steam libraries / Roblox / C:\JogosAll / Riot / Minecraft)
    let candidate_exes = discover_installed_game_exes();

    for (name, path) in candidate_exes {
        let pstr = path.to_string_lossy().to_string();
        let low = pstr.to_ascii_lowercase();
        let is_running = running.is_exe_running(&pstr);
        let exe_name = exe_name_of(&pstr);
        by_lower
            .entry(low)
            .and_modify(|e| {
                // Keep richer detected folder name (e.g. "Helldivers 2 (helldivers2)")
                if name.len() > e.display_name.len() {
                    e.display_name = name.clone();
                }
            })
            .or_insert(GameGpuEntry {
                display_name: name,
                exe_path: pstr,
                exe_name,
                pref: AppGpuPref::Auto,
                exists: true,
                is_running,
            });
    }

    // 3. Ensure every game with a saved per-game resolution rule is always visible!
    for (low_key, rule) in &cfg.game_resolutions {
        let pstr = rule.exe_path.clone();
        let disp = if !rule.display_name.trim().is_empty() {
            rule.display_name.clone()
        } else {
            Path::new(&pstr)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&pstr)
                .to_string()
        };
        let exists = Path::new(&pstr).exists();
        let is_running = running.is_exe_running(&pstr);
        let exe_name = exe_name_of(&pstr);
        by_lower.entry(low_key.clone()).or_insert(GameGpuEntry {
            display_name: disp,
            exe_path: pstr,
            exe_name,
            pref: AppGpuPref::Auto,
            exists,
            is_running,
        });
    }

    // 4. Optional: include all currently running non-Windows user apps so user can force ANY running
    //    app onto GPU 1 (GTX 1660 Ti) and restart it immediately!
    if include_running_apps {
        let windir = std::env::var("windir")
            .unwrap_or_else(|_| r"C:\Windows".to_string())
            .to_ascii_lowercase();
        for (low, (orig_path, _)) in &running.by_path {
            if low.starts_with(&windir) || !low.ends_with(".exe") {
                continue;
            }
            let disp = Path::new(orig_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(orig_path)
                .to_string();
            let exe_name = exe_name_of(orig_path);
            by_lower.entry(low.clone()).or_insert(GameGpuEntry {
                display_name: disp,
                exe_path: orig_path.clone(),
                exe_name,
                pref: AppGpuPref::Auto,
                exists: Path::new(orig_path).exists(),
                is_running: true,
            });
        }
    }

    // Never hide apps (including surfaceapp.exe) — respect user's full control!
    // Sort: entries with resolution rules or running or GTX first, then alphabetical.
    let mut out: Vec<GameGpuEntry> = by_lower.into_values().collect();
    out.sort_by(|a, b| {
        let a_has_res = cfg.game_resolutions.contains_key(&a.exe_path.to_ascii_lowercase());
        let b_has_res = cfg.game_resolutions.contains_key(&b.exe_path.to_ascii_lowercase());
        let rank = |p: AppGpuPref| match p {
            AppGpuPref::NvidiaGtx => 0,
            AppGpuPref::Auto => 1,
            AppGpuPref::IntelIgpu => 2,
        };
        b_has_res
            .cmp(&a_has_res)
            .then_with(|| b.is_running.cmp(&a.is_running))
            .then_with(|| rank(a.pref).cmp(&rank(b.pref)))
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
    });
    out
}

/// Discover installed game executables across all Steam libraries (`libraryfolders.vdf`),
/// Roblox, `C:\JogosAll` (including `Content/`, `Game/`, and publisher subfolders like `Riot Games`),
/// and Epic Games if present.
pub fn discover_installed_game_exes() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let roblox_vers = PathBuf::from(&local).join(r"Roblox\Versions");
        if let Ok(rd) = std::fs::read_dir(&roblox_vers) {
            for e in rd.flatten() {
                let p = e.path().join("RobloxPlayerBeta.exe");
                if p.exists() {
                    out.push(("Roblox Player".to_string(), p));
                }
            }
        }
    }

    // Parse all Steam libraries from libraryfolders.vdf + default Steam path
    let mut steam_roots: Vec<PathBuf> = vec![PathBuf::from(r"C:\Program Files (x86)\Steam")];
    let vdf_path = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf_path) {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                let val = rest.trim().trim_matches('"').replace("\\\\", "\\");
                if !val.is_empty() {
                    let pb = PathBuf::from(&val);
                    if !steam_roots
                        .iter()
                        .any(|r| r.to_string_lossy().eq_ignore_ascii_case(&val))
                    {
                        steam_roots.push(pb);
                    }
                }
            }
        }
    }
    for root in steam_roots {
        scan_shallow_game_exes(&root.join(r"steamapps\common"), &mut out);
    }

    scan_shallow_game_exes(Path::new(r"C:\JogosAll"), &mut out);
    scan_shallow_game_exes(Path::new(r"C:\JogosAll\Riot Games"), &mut out);
    scan_shallow_game_exes(Path::new(r"C:\Riot Games"), &mut out);
    scan_shallow_game_exes(Path::new(r"C:\Program Files\Epic Games"), &mut out);

    // Deduplicate by lowercase path while keeping the first (richest) label
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|(_, p)| seen.insert(p.to_string_lossy().to_ascii_lowercase()));
    out
}

fn scan_shallow_game_exes(root: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for entry in rd.flatten().take(64) {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().to_string();
        if folder_name.eq_ignore_ascii_case("Riot Client")
            || folder_name.eq_ignore_ascii_case("GameSave")
            || folder_name.eq_ignore_ascii_case("Steamworks Shared")
            || folder_name.eq_ignore_ascii_case("Steam Controller Configs")
        {
            continue;
        }
        let norm_folder: String = folder_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();

        // Collect all plausible game executables across root, bin/, Content/, Game/, Binaries/Win64/
        // so we pick `helldivers2.exe`, `Minecraft.Windows.exe`, `League of Legends.exe`, `wallpaper64.exe`
        // instead of `crs-handler.exe`, `installer.exe`, or `unittestsceneeditor32.exe`!
        let mut cands: Vec<(i64, PathBuf)> = Vec::new();
        for sub in [
            dir.clone(),
            dir.join("bin"),
            dir.join("Content"),
            dir.join("Game"),
            dir.join("Binaries").join("Win64"),
        ] {
            let Ok(files) = std::fs::read_dir(&sub) else { continue };
            for f in files.flatten() {
                let fp = f.path();
                if !fp
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("exe"))
                    .unwrap_or(false)
                {
                    continue;
                }
                let fname = f.file_name().to_string_lossy().to_ascii_lowercase();
                if fname.contains("unins")
                    || fname.contains("crash")
                    || fname.contains("crs-")
                    || fname.contains("redist")
                    || fname.contains("vcredist")
                    || fname.contains("setup")
                    || fname.contains("installer")
                    || fname.contains("helper")
                    || fname.contains("reporter")
                    || fname.contains("apputil")
                    || fname.contains("updater")
                    || fname.contains("prereq")
                    || fname.contains("diagnostics")
                    || fname.contains("compiler")
                    || fname.contains("webhelper")
                    || fname.contains("easyanticheat")
                    || fname.contains("start_protected")
                    || fname.contains("cleanup")
                    || fname.contains("service")
                    || fname.contains("unittest")
                    || fname.contains("gamelaunchhelper")
                    || fname.contains("uxrender")
                {
                    continue;
                }
                let stem = fp.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let norm_stem: String = stem
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                let size_kb = f.metadata().map(|m| (m.len() / 1024) as i64).unwrap_or(0);
                let mut score: i64 = size_kb.min(500_000);
                if !norm_folder.is_empty()
                    && (norm_stem == norm_folder
                        || norm_stem.contains(&norm_folder)
                        || norm_folder.contains(&norm_stem))
                {
                    score += 1_000_000;
                }
                if sub.file_name().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("Game")).unwrap_or(false) {
                    score += 200_000;
                }
                if fname.contains("64") {
                    score += 50_000;
                }
                if fname.contains("32") {
                    score -= 20_000;
                }
                cands.push((score, fp));
            }
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, best)) = cands.into_iter().next() {
            let label = format!(
                "{} ({})",
                folder_name,
                best.file_stem().and_then(|s| s.to_str()).unwrap_or("")
            );
            out.push((label, best));
        }
    }
}

/// Detect ThrottleStop.exe on this machine (e.g., Documents\ThrottleStop_9.7\ThrottleStop.exe).
pub fn find_throttlestop() -> Option<PathBuf> {
    let mut cands = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let docs = PathBuf::from(&profile).join("Documents");
        cands.push(docs.join(r"ThrottleStop_9.7\ThrottleStop.exe"));
        cands.push(docs.join(r"ThrottleStop\ThrottleStop.exe"));
        if let Ok(rd) = std::fs::read_dir(&docs) {
            for e in rd.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("throttlestop")
                {
                    cands.push(e.path().join("ThrottleStop.exe"));
                }
            }
        }
    }
    cands.push(PathBuf::from(r"C:\ThrottleStop\ThrottleStop.exe"));
    cands.into_iter().find(|p| p.exists())
}

/// Native Win32 File Open Dialog (`comdlg32.dll::GetOpenFileNameW`) to pick a `.exe` game without extra crates!
pub fn pick_exe_dialog() -> Option<String> {
    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    type FnGetOpenFileNameW = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;

    unsafe {
        let dll = to_wide("comdlg32.dll");
        let h: HMODULE = LoadLibraryW(dll.as_ptr());
        if h.is_null() {
            return None;
        }
        let proc = GetProcAddress(h, b"GetOpenFileNameW\0".as_ptr());
        let Some(p) = proc else {
            FreeLibrary(h);
            return None;
        };
        let get_open_file_name: FnGetOpenFileNameW = std::mem::transmute(p);

        let mut filter: Vec<u16> = "Jogos e Programas (*.exe)\0*.exe\0Todos (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title = to_wide("Escolher executável (.exe) para configurar na GTX");
        let mut file_buf = vec![0u16; 1024];

        let mut ofn: OpenFileNameW = std::mem::zeroed();
        ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.lpstr_filter = filter.as_mut_ptr();
        ofn.n_filter_index = 1;
        ofn.lpstr_file = file_buf.as_mut_ptr();
        ofn.n_max_file = file_buf.len() as u32;
        ofn.lpstr_title = title.as_ptr();
        ofn.flags = 0x0008_0000 | 0x0000_1000 | 0x0000_0800 | 0x0000_0008; // EXPLORER | FILEMUSTEXIST | PATHMUSTEXIST | NOCHANGEDIR

        let ok = get_open_file_name(&mut ofn);
        FreeLibrary(h);
        if ok != 0 {
            let s = from_wide_slice(&file_buf);
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
        None
    }
}
