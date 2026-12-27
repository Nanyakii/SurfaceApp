//! 100% Native Windows Power API (powrprof.dll + Registry + CallNtPowerInformation).
//! - NO conflicting "Ultimate Performance" plan (which breaks Modern Standby S0ix
//!   and locks out the Windows 11 Power Mode slider on Surface Book 3!).
//! - Direct native Windows 11 Power Mode overlay control (PowerSetActiveOverlayScheme).
//! - Instant (< 2 ms) read/write of all 11 AC power settings with original backup.
//! - Live native CPU frequency readout (MHz / Max MHz / Turbo state).

use crate::config::Config;
use crate::{from_wide_slice, to_wide};
use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{FreeLibrary, LocalFree, ERROR_NO_MORE_ITEMS, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Power::{
    CallNtPowerInformation, PowerDeleteScheme, PowerEnumerate, PowerGetActiveScheme,
    PowerReadACValueIndex, PowerReadDCValueIndex, PowerReadFriendlyName, PowerSetActiveScheme,
    PowerWriteACValueIndex, PowerWriteDCValueIndex, ProcessorInformation, ACCESS_SCHEME,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> GUID {
    GUID {
        data1: d1,
        data2: d2,
        data3: d3,
        data4: d4,
    }
}

pub fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

pub fn guid_to_string(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

// Subgroups
const SUB_PROCESSOR: GUID = guid(0x5453_3251, 0x82be, 0x4824, [0x96, 0xc1, 0x47, 0xb6, 0x0b, 0x74, 0x0d, 0x00]);
const SUB_PCIE: GUID = guid(0x501a_4d13, 0x42af, 0x4429, [0x9f, 0xd1, 0xa8, 0x21, 0x8c, 0x26, 0x8e, 0x20]);
const SUB_INTEL_GPU: GUID = guid(0x44f3_beca, 0xa7c0, 0x460e, [0x9d, 0xf2, 0xbb, 0x8b, 0x99, 0xe0, 0xcb, 0xa6]);
const SUB_WIFI: GUID = guid(0x19cb_b8fa, 0x5279, 0x450e, [0x9f, 0xac, 0x8a, 0x3d, 0x5f, 0xed, 0xd0, 0xc1]);
const SUB_USB: GUID = guid(0x2a73_7441, 0x1930, 0x4402, [0x8d, 0x77, 0xb2, 0xbe, 0xbb, 0xa3, 0x08, 0xa3]);
const SUB_DISK: GUID = guid(0x0012_ee47, 0x9041, 0x4b5d, [0x9b, 0x77, 0x53, 0x5f, 0xba, 0x8b, 0x14, 0x42]);
const SUB_BUTTONS: GUID = guid(0x4f97_1e89, 0xeebd, 0x4455, [0xa8, 0xde, 0x9e, 0x59, 0x04, 0x0e, 0x73, 0x47]);
const SUB_SLEEP: GUID = guid(0x238c_9fa8, 0x0aad, 0x41ed, [0x83, 0xf4, 0x97, 0xbe, 0x24, 0x2c, 0x8f, 0x20]);

// Settings
const SET_SYSCOOLPOL: GUID = guid(0x94d3_a615, 0xa899, 0x4ac5, [0xae, 0x2b, 0xe4, 0xd8, 0xf6, 0x34, 0x36, 0x7f]);
const SET_PERFBOOSTMODE: GUID = guid(0xbe33_7238, 0x0d82, 0x4146, [0xa9, 0x60, 0x4f, 0x37, 0x49, 0xd4, 0x70, 0xc7]);
const SET_PERFBOOSTPOL: GUID = guid(0x45bc_c044, 0xd885, 0x43e2, [0x86, 0x05, 0xee, 0x0e, 0xc6, 0xe9, 0x6b, 0x59]);
const SET_PERFEPP: GUID = guid(0x3668_7f9e, 0xe3a5, 0x4dbf, [0xb1, 0xdc, 0x15, 0xeb, 0x38, 0x1c, 0x68, 0x63]);
const SET_PROCTHROTTLEMAX: GUID = guid(0xbc50_38f7, 0x23e0, 0x4960, [0x96, 0xda, 0x33, 0xab, 0xaf, 0x59, 0x35, 0xec]);
const SET_PROCTHROTTLEMIN: GUID = guid(0x893d_ee8e, 0x2bef, 0x41e0, [0x89, 0xc6, 0xb5, 0x5d, 0x09, 0x29, 0x96, 0x4c]);
const SET_ASPM: GUID = guid(0xee12_f906, 0xd277, 0x404b, [0xb6, 0xda, 0xe5, 0xfa, 0x1a, 0x57, 0x6d, 0xf5]);
const SET_INTEL_GPU: GUID = guid(0x3619_c3f2, 0xafb2, 0x4afc, [0xb0, 0xe9, 0xe7, 0xfe, 0xf3, 0x72, 0xde, 0x36]);
const SET_WIFI: GUID = guid(0x12bb_ebe6, 0x58d6, 0x4636, [0x95, 0xbb, 0x32, 0x17, 0xef, 0x86, 0x7c, 0x1a]);
const SET_USB: GUID = guid(0x48e6_b7a6, 0x50f5, 0x4782, [0xa5, 0xd4, 0x53, 0xbb, 0x8f, 0x07, 0xe2, 0x26]);
const SET_DISK: GUID = guid(0x6738_e2c4, 0xe8a5, 0x4a42, [0xb1, 0x6a, 0xe0, 0x40, 0xe7, 0x69, 0x75, 0x6e]);
const SET_LIDACTION: GUID = guid(0x5ca8_3367, 0x6e45, 0x459f, [0xa2, 0x7b, 0x47, 0x6b, 0x1d, 0x01, 0xc9, 0x36]);
const SET_STANDBYIDLE: GUID = guid(0x29f6_c1db, 0x86da, 0x48c5, [0x9f, 0xdb, 0xf2, 0xb6, 0x7b, 0x1f, 0x44, 0xda]);

// Windows 11 Power Mode Overlays (native S0ix Surface Book 3 control!)
pub const SCHEME_BALANCED: GUID = guid(0x381b_4222, 0xf694, 0x41f0, [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e]);
pub const OVERLAY_BEST_EFFICIENCY: GUID = guid(0x961c_c777, 0x2547, 0x4f9d, [0x81, 0x74, 0x7d, 0x86, 0x18, 0x1b, 0x8a, 0x7a]);
pub const OVERLAY_BALANCED: GUID = guid(0x0000_0000, 0x0000, 0x0000, [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
pub const OVERLAY_HIGH_PERF: GUID = guid(0x3af9_b8d9, 0x7c97, 0x431d, [0xad, 0x78, 0x34, 0xa8, 0xbf, 0xea, 0x43, 0x9f]);
pub const OVERLAY_BEST_PERFORMANCE: GUID = guid(0xded5_74b5, 0x45a0, 0x4f42, [0x87, 0x37, 0x46, 0x34, 0x5c, 0x09, 0xc2, 0x38]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinPowerMode {
    BestEfficiency,
    Balanced,
    BestPerformance,
    Unknown,
}

impl WinPowerMode {
    pub fn label(self) -> &'static str {
        match self {
            WinPowerMode::BestEfficiency => "Melhor eficiência",
            WinPowerMode::Balanced => "Equilibrado",
            WinPowerMode::BestPerformance => "Melhor desempenho",
            WinPowerMode::Unknown => "Personalizado",
        }
    }
}

pub struct PowerTweakDef {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
    pub recommended: bool,
    pub subgroup: GUID,
    pub setting: GUID,
    pub target_ac: u32,
}

pub const POWER_TWEAKS: &[PowerTweakDef] = &[
    PowerTweakDef {
        id: "max100",
        title: "Turbo do processador liberado (100%)",
        description: "Deixa o processador atingir a velocidade máxima na tomada. Em 99%, o Windows limita a velocidade para economizar.",
        note: "Essencial para fluidez máxima.",
        recommended: true,
        subgroup: SUB_PROCESSOR,
        setting: SET_PROCTHROTTLEMAX,
        target_ac: 100,
    },
    PowerTweakDef {
        id: "resfriamento",
        title: "Ventoinhas primeiro na tomada",
        description: "Acelera as ventoinhas antes de reduzir a velocidade do processador quando o notebook esquenta.",
        note: "Mantém o desempenho firme sob carga.",
        recommended: true,
        subgroup: SUB_PROCESSOR,
        setting: SET_SYSCOOLPOL,
        target_ac: 1,
    },
    PowerTweakDef {
        id: "boost",
        title: "Turbo rápido sob demanda",
        description: "Faz o processador acelerar imediatamente ao abrir programas ou jogos pesados na tomada.",
        note: "Na bateria permanece intacto.",
        recommended: true,
        subgroup: SUB_PROCESSOR,
        setting: SET_PERFBOOSTMODE,
        target_ac: 2,
    },
    PowerTweakDef {
        id: "boost_pol",
        title: "Margem completa do Turbo",
        description: "Libera toda a potência disponível para picos rápidos do processador na tomada.",
        note: "",
        recommended: true,
        subgroup: SUB_PROCESSOR,
        setting: SET_PERFBOOSTPOL,
        target_ac: 100,
    },
    PowerTweakDef {
        id: "epp",
        title: "Resposta imediata do processador",
        description: "Prioriza agilidade ao abrir apps e janelas na tomada, sem esperar economia de energia.",
        note: "Opção oculta do Windows controlada automaticamente.",
        recommended: true,
        subgroup: SUB_PROCESSOR,
        setting: SET_PERFEPP,
        target_ac: 0,
    },
    PowerTweakDef {
        id: "pcie",
        title: "Conexão direta da placa de vídeo e SSD",
        description: "Remove pequenas pausas de economia de energia na comunicação com a GTX 1660 Ti e o SSD na tomada.",
        note: "",
        recommended: true,
        subgroup: SUB_PCIE,
        setting: SET_ASPM,
        target_ac: 0,
    },
    PowerTweakDef {
        id: "intel_gpu",
        title: "Vídeo integrado em desempenho máximo",
        description: "Mantém os gráficos Intel (responsáveis pela tela do Surface) sempre rápidos na tomada.",
        note: "",
        recommended: true,
        subgroup: SUB_INTEL_GPU,
        setting: SET_INTEL_GPU,
        target_ac: 2,
    },
    PowerTweakDef {
        id: "wifi",
        title: "Wi-Fi sem economia de energia",
        description: "Impede o Wi-Fi de dormir na tomada, evitando quedas ou atrasos na conexão.",
        note: "",
        recommended: true,
        subgroup: SUB_WIFI,
        setting: SET_WIFI,
        target_ac: 0,
    },
    PowerTweakDef {
        id: "usb",
        title: "Portas USB sempre ativas",
        description: "Evita desconexões ou pequenos atrasos em mouse, fone e adaptadores USB na tomada.",
        note: "",
        recommended: true,
        subgroup: SUB_USB,
        setting: SET_USB,
        target_ac: 0,
    },
    PowerTweakDef {
        id: "disco",
        title: "SSD sempre pronto",
        description: "Evita pequenas travadinhas quando o SSD sai do modo de repouso na tomada.",
        note: "",
        recommended: true,
        subgroup: SUB_DISK,
        setting: SET_DISK,
        target_ac: 0,
    },
    PowerTweakDef {
        id: "min100",
        title: "Processador sempre no máximo (Opcional)",
        description: "Mantém a velocidade mínima no topo o tempo todo.",
        note: "Não recomendado no Surface Book 3: esquenta mais mesmo parado.",
        recommended: false,
        subgroup: SUB_PROCESSOR,
        setting: SET_PROCTHROTTLEMIN,
        target_ac: 100,
    },
];

#[derive(Debug, Clone)]
pub struct PowerTweakReading {
    pub id: &'static str,
    pub ac_value: Option<u32>,
    pub dc_value: Option<u32>,
    pub is_at_target: bool,
}

#[derive(Clone)]
pub struct PowerSchemeInfo {
    pub guid: GUID,
    pub guid_str: String,
    pub name: String,
    pub is_balanced: bool,
    pub is_active: bool,
}

impl std::fmt::Debug for PowerSchemeInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PowerSchemeInfo")
            .field("guid_str", &self.guid_str)
            .field("name", &self.name)
            .field("is_balanced", &self.is_balanced)
            .field("is_active", &self.is_active)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct PowerSnapshot {
    pub active_scheme_guid: String,
    pub active_scheme_name: String,
    pub is_balanced_scheme: bool,
    pub extra_schemes_count: usize,
    pub overlay_mode: WinPowerMode,
    pub readings: Vec<PowerTweakReading>,
    pub turbo_capped_99: bool,
    pub hidden_count: usize,
    pub no_sleep_lid_ac: bool,
}

pub fn read_scheme_friendly_name(scheme: &GUID) -> String {
    unsafe {
        let mut sz: u32 = 0;
        let rc0 = PowerReadFriendlyName(
            std::ptr::null_mut(),
            scheme,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut sz,
        );
        if rc0 != 0 || sz < 2 {
            return if guid_eq(scheme, &SCHEME_BALANCED) {
                "Equilibrado".to_string()
            } else {
                guid_to_string(scheme)
            };
        }
        let mut buf = vec![0u8; sz as usize];
        let rc = PowerReadFriendlyName(
            std::ptr::null_mut(),
            scheme,
            std::ptr::null(),
            std::ptr::null(),
            buf.as_mut_ptr(),
            &mut sz,
        );
        if rc == 0 && sz >= 2 {
            let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (sz as usize) / 2);
            let s = from_wide_slice(u16s);
            if !s.trim().is_empty() {
                return s;
            }
        }
        guid_to_string(scheme)
    }
}

/// Enumerate all visible Windows power plans natively via `PowerEnumerate` (zero powercfg.exe!).
pub fn list_power_schemes() -> Vec<PowerSchemeInfo> {
    let active = get_active_scheme_guid();
    let mut out = Vec::new();
    unsafe {
        let mut idx: u32 = 0;
        loop {
            let mut g: GUID = std::mem::zeroed();
            let mut sz: u32 = std::mem::size_of::<GUID>() as u32;
            let rc = PowerEnumerate(
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                ACCESS_SCHEME,
                idx,
                &mut g as *mut GUID as *mut u8,
                &mut sz,
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc != 0 {
                break;
            }
            idx += 1;
            out.push(PowerSchemeInfo {
                guid: g,
                guid_str: guid_to_string(&g),
                name: read_scheme_friendly_name(&g),
                is_balanced: guid_eq(&g, &SCHEME_BALANCED),
                is_active: active.map(|a| guid_eq(&a, &g)).unwrap_or(false),
            });
        }
    }
    out
}

fn is_protected_scheme(g: &GUID) -> bool {
    guid_eq(g, &SCHEME_BALANCED)
        || guid_eq(g, &OVERLAY_BEST_EFFICIENCY)
        || guid_eq(g, &OVERLAY_BEST_PERFORMANCE)
        || guid_eq(g, &OVERLAY_HIGH_PERF)
}

/// Cleanly switch to Windows' native `Equilibrado` plan (`381b4222-...`) and delete ALL
/// extra/duplicate custom power plans (such as duplicated "Desempenho Máximo" clones)
/// using native `PowerDeleteScheme` — NEVER creates or duplicates any power plan!
pub fn cleanup_extra_power_schemes() -> Result<String, String> {
    ensure_balanced_scheme()?;
    let schemes = list_power_schemes();
    let mut deleted = 0usize;
    let mut failed_access = 0usize;
    let mut last_err: Option<u32> = None;

    for s in schemes {
        if is_protected_scheme(&s.guid) {
            continue;
        }
        let rc = unsafe { PowerDeleteScheme(std::ptr::null_mut(), &s.guid) };
        if rc == 0 {
            deleted += 1;
            crate::log::append(
                "ENERGIA",
                &format!("Plano extra removido: {} ({})", s.name, s.guid_str),
            );
        } else {
            if rc == 5 {
                failed_access += 1;
            }
            last_err = Some(rc);
        }
    }

    if deleted > 0 && last_err.is_none() {
        Ok(format!(
            "{deleted} plano(s) de energia extra/duplicado(s) apagado(s)! Plano Equilibrado nativo ativo."
        ))
    } else if deleted > 0 && failed_access > 0 {
        Ok(format!(
            "{deleted} plano(s) apagado(s), mas {failed_access} precisa(m) do Modo Administrador."
        ))
    } else if failed_access > 0 {
        Err("Precisa do Modo Administrador para apagar os planos extras restantes.".to_string())
    } else if let Some(rc) = last_err {
        Err(format!("Não foi possível apagar algum plano extra (código {rc})."))
    } else {
        Ok("Tudo limpo! Apenas o plano Equilibrado nativo do Windows está ativo.".to_string())
    }
}

pub fn get_active_scheme_guid() -> Option<GUID> {
    unsafe {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut ptr) == 0 && !ptr.is_null() {
            let g = *ptr;
            LocalFree(ptr as *mut c_void);
            Some(g)
        } else {
            None
        }
    }
}

/// Ensure Windows is on the native S0ix Balanced scheme (required so Windows 11
/// Power Mode overlay works properly on Surface Book 3!).
pub fn ensure_balanced_scheme() -> Result<(), String> {
    let cur = get_active_scheme_guid();
    if let Some(g) = cur {
        if guid_eq(&g, &SCHEME_BALANCED) {
            return Ok(());
        }
    }
    let rc = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &SCHEME_BALANCED) };
    if rc == 0 {
        crate::log::append("ENERGIA", "Plano Equilibrado (nativo Modern Standby) ativado.");
        Ok(())
    } else {
        Err(format!("Não foi possível ativar o plano Equilibrado (código {rc})."))
    }
}

pub fn get_win_power_mode() -> WinPowerMode {
    unsafe {
        let dll = to_wide("powrprof.dll");
        let h: HMODULE = LoadLibraryW(dll.as_ptr());
        if h.is_null() {
            return WinPowerMode::Balanced;
        }
        type FnGetOverlay = unsafe extern "system" fn(*mut GUID) -> u32;
        let mut g: GUID = std::mem::zeroed();
        let ok = if let Some(p) = GetProcAddress(h, b"PowerGetEffectiveOverlayScheme\0".as_ptr()) {
            let f: FnGetOverlay = std::mem::transmute(p);
            f(&mut g) == 0
        } else {
            false
        };
        FreeLibrary(h);
        if !ok {
            return WinPowerMode::Balanced;
        }
        if guid_eq(&g, &OVERLAY_BEST_PERFORMANCE) {
            WinPowerMode::BestPerformance
        } else if guid_eq(&g, &OVERLAY_BEST_EFFICIENCY) {
            WinPowerMode::BestEfficiency
        } else if guid_eq(&g, &OVERLAY_BALANCED) || guid_eq(&g, &SCHEME_BALANCED) {
            WinPowerMode::Balanced
        } else {
            WinPowerMode::Unknown
        }
    }
}

/// Set Windows 11 Power Mode natively via powrprof.dll::PowerSetActiveOverlayScheme!
/// Always ensures the native `Equilibrado` base scheme (`381b4222-...`) is active first so the
/// Windows 11 Power Mode overlay actually takes effect instead of being ignored on a custom plan,
/// and verifies the effective overlay after applying!
pub fn set_win_power_mode(mode: WinPowerMode) -> Result<(), String> {
    let target = match mode {
        WinPowerMode::BestEfficiency => OVERLAY_BEST_EFFICIENCY,
        WinPowerMode::Balanced => OVERLAY_BALANCED,
        WinPowerMode::BestPerformance => OVERLAY_BEST_PERFORMANCE,
        WinPowerMode::Unknown => return Err("Modo de energia inválido.".to_string()),
    };
    ensure_balanced_scheme()?;

    let apply_once = || -> Result<(), String> {
        unsafe {
            let dll = to_wide("powrprof.dll");
            let h: HMODULE = LoadLibraryW(dll.as_ptr());
            if h.is_null() {
                return Err("Não foi possível acessar o controle de energia do Windows.".to_string());
            }
            // On Windows x64 ABI, 16-byte GUID passed by value goes in RCX as pointer to GUID
            type FnSetOverlay = unsafe extern "system" fn(*const GUID) -> u32;
            let rc = if let Some(p) = GetProcAddress(h, b"PowerSetActiveOverlayScheme\0".as_ptr()) {
                let f: FnSetOverlay = std::mem::transmute(p);
                f(&target)
            } else {
                FreeLibrary(h);
                return Err("Troca de modo de energia indisponível neste Windows.".to_string());
            };
            FreeLibrary(h);
            if rc == 0 {
                Ok(())
            } else {
                Err(format!("Não foi possível alterar o modo de energia (código {rc})."))
            }
        }
    };

    apply_once()?;

    // Verify that EffectiveOverlay actually updated (if a custom plan was active it would stay Balanced)
    if get_win_power_mode() != mode {
        ensure_balanced_scheme()?;
        apply_once()?;
        if get_win_power_mode() != mode {
            return Err(format!(
                "O Windows não manteve '{}'. Use 'Limpar planos duplicados' para garantir o plano Equilibrado nativo.",
                mode.label()
            ));
        }
    }

    crate::log::append("ENERGIA", &format!("Modo de energia nativo -> {}", mode.label()));
    Ok(())
}

pub fn read_power_snapshot() -> PowerSnapshot {
    let scheme = get_active_scheme_guid().unwrap_or(SCHEME_BALANCED);
    let mut readings = Vec::with_capacity(POWER_TWEAKS.len());
    let mut turbo_capped_99 = false;

    for def in POWER_TWEAKS {
        let mut ac: u32 = 0;
        let mut dc: u32 = 0;
        let ac_opt = unsafe {
            if PowerReadACValueIndex(
                std::ptr::null_mut(),
                &scheme,
                &def.subgroup,
                &def.setting,
                &mut ac,
            ) == 0
            {
                Some(ac)
            } else {
                None
            }
        };
        let dc_opt = unsafe {
            if PowerReadDCValueIndex(
                std::ptr::null_mut(),
                &scheme,
                &def.subgroup,
                &def.setting,
                &mut dc,
            ) == 0
            {
                Some(dc)
            } else {
                None
            }
        };
        if def.id == "max100" {
            if let Some(v) = ac_opt {
                if v < 100 {
                    turbo_capped_99 = true;
                }
            }
        }
        readings.push(PowerTweakReading {
            id: def.id,
            ac_value: ac_opt,
            dc_value: dc_opt,
            is_at_target: ac_opt == Some(def.target_ac),
        });
    }

    let hidden_count = count_hidden_processor_settings();
    let no_sleep_lid_ac = read_ac_val(&scheme, &SUB_BUTTONS, &SET_LIDACTION) == Some(0);
    let schemes = list_power_schemes();
    let extra_schemes_count = schemes
        .iter()
        .filter(|s| !is_protected_scheme(&s.guid))
        .count();
    let active_scheme_name = schemes
        .iter()
        .find(|s| guid_eq(&s.guid, &scheme))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| read_scheme_friendly_name(&scheme));

    PowerSnapshot {
        active_scheme_guid: guid_to_string(&scheme),
        active_scheme_name,
        is_balanced_scheme: guid_eq(&scheme, &SCHEME_BALANCED),
        extra_schemes_count,
        overlay_mode: get_win_power_mode(),
        readings,
        turbo_capped_99,
        hidden_count,
        no_sleep_lid_ac,
    }
}

fn read_ac_val(scheme: &GUID, subgroup: &GUID, setting: &GUID) -> Option<u32> {
    let mut ac: u32 = 0;
    let rc = unsafe {
        PowerReadACValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, &mut ac)
    };
    if rc == 0 { Some(ac) } else { None }
}

fn read_dc_val(scheme: &GUID, subgroup: &GUID, setting: &GUID) -> Option<u32> {
    let mut dc: u32 = 0;
    let rc = unsafe {
        PowerReadDCValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, &mut dc)
    };
    if rc == 0 { Some(dc) } else { None }
}

fn write_ac_val(scheme: &GUID, subgroup: &GUID, setting: &GUID, val: u32) -> Result<(), u32> {
    let rc = unsafe {
        PowerWriteACValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, val)
    };
    if rc == 0 { Ok(()) } else { Err(rc) }
}

fn write_dc_val(scheme: &GUID, subgroup: &GUID, setting: &GUID, val: u32) -> Result<(), u32> {
    let rc = unsafe {
        PowerWriteDCValueIndex(std::ptr::null_mut(), scheme, subgroup, setting, val)
    };
    if rc == 0 { Ok(()) } else { Err(rc) }
}

/// Toggle "Nao suspender ao fechar a tampa (Tomada)" (LIDACTION = 0, STANDBYIDLE = 0 on AC).
pub fn set_no_sleep_lid_ac(enable: bool, cfg: &mut Config) -> Result<String, String> {
    let scheme = get_active_scheme_guid().ok_or("Não foi possível encontrar o plano de energia ativo.")?;
    if enable {
        if let Some(cur) = read_ac_val(&scheme, &SUB_BUTTONS, &SET_LIDACTION) {
            cfg.tweak_backups
                .entry("lid_action_ac".to_string())
                .or_insert_with(|| cur.to_string());
        }
        if let Some(cur) = read_ac_val(&scheme, &SUB_SLEEP, &SET_STANDBYIDLE) {
            cfg.tweak_backups
                .entry("standby_idle_ac".to_string())
                .or_insert_with(|| cur.to_string());
        }
        write_ac_val(&scheme, &SUB_BUTTONS, &SET_LIDACTION, 0)
            .map_err(|rc| format!("Não foi possível alterar a opção da tampa (código {rc})."))?;
        let _ = write_ac_val(&scheme, &SUB_SLEEP, &SET_STANDBYIDLE, 0);
        unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &scheme) };
        let _ = cfg.save();
        crate::log::append("ENERGIA", "Tampa fechada na tomada -> Não suspender (LIDACTION=0).");
        Ok("Tampa fechada na tomada não suspende mais (ótimo para tela apagada e jogos).".to_string())
    } else {
        let lid_orig = cfg
            .tweak_backups
            .remove("lid_action_ac")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1);
        let idle_orig = cfg
            .tweak_backups
            .remove("standby_idle_ac")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(900);
        write_ac_val(&scheme, &SUB_BUTTONS, &SET_LIDACTION, lid_orig)
            .map_err(|rc| format!("Não foi possível restaurar a opção da tampa (código {rc})."))?;
        let _ = write_ac_val(&scheme, &SUB_SLEEP, &SET_STANDBYIDLE, idle_orig);
        unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &scheme) };
        let _ = cfg.save();
        crate::log::append("ENERGIA", &format!("Tampa fechada restaurada (LIDACTION={lid_orig})."));
        Ok("Comportamento padrão ao fechar a tampa restaurado.".to_string())
    }
}

/// Toggle "Modo Esfriar" (Cool Down Mode) for Surface Book 3 (works on AC and Battery!):
/// - Keeps Active Cooling (fans spin up FIRST to expel heat)
/// - Lowers CPU min state to 5% and caps Turbo (99% + Boost Off + EPP 80) to drop heat quickly
/// - Sets Intel GPU to cool power saving & Windows 11 Power Mode to Melhor Eficiência
/// - Saves previous AC & DC states so disabling restores everything cleanly!
pub fn set_cool_mode(enable: bool, cfg: &mut Config) -> Result<String, String> {
    ensure_balanced_scheme()?;
    let scheme = get_active_scheme_guid().unwrap_or(SCHEME_BALANCED);

    const COOL_TARGETS: &[(&str, &GUID, &GUID, u32, u32)] = &[
        ("resfriamento", &SUB_PROCESSOR, &SET_SYSCOOLPOL, 1, 1),
        ("min100", &SUB_PROCESSOR, &SET_PROCTHROTTLEMIN, 5, 5),
        ("max100", &SUB_PROCESSOR, &SET_PROCTHROTTLEMAX, 99, 100),
        ("boost", &SUB_PROCESSOR, &SET_PERFBOOSTMODE, 0, 2),
        ("epp", &SUB_PROCESSOR, &SET_PERFEPP, 80, 33),
        ("intel_gpu", &SUB_INTEL_GPU, &SET_INTEL_GPU, 0, 1),
    ];

    if enable {
        if !cfg.cool_mode_active {
            let cur_ov = match get_win_power_mode() {
                WinPowerMode::BestEfficiency => "efficiency",
                WinPowerMode::BestPerformance => "performance",
                _ => "balanced",
            };
            cfg.cool_backup_overlay = Some(cur_ov.to_string());
            cfg.cool_backup_ac.clear();
            cfg.cool_backup_dc.clear();
            for &(id, sub, set, _, _) in COOL_TARGETS {
                if let Some(cur) = read_ac_val(&scheme, sub, set) {
                    cfg.cool_backup_ac.insert(id.to_string(), cur);
                }
                if let Some(cur) = read_dc_val(&scheme, sub, set) {
                    cfg.cool_backup_dc.insert(id.to_string(), cur);
                }
            }
        }

        let mut ok_writes = 0usize;
        for &(_, sub, set, cool_val, _) in COOL_TARGETS {
            if write_ac_val(&scheme, sub, set, cool_val).is_ok() {
                ok_writes += 1;
            }
            let _ = write_dc_val(&scheme, sub, set, cool_val);
        }
        if ok_writes == 0 {
            return Err("Não foi possível aplicar o Modo Esfriar no plano de energia.".to_string());
        }
        unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &scheme) };
        let _ = set_win_power_mode(WinPowerMode::BestEfficiency);

        cfg.cool_mode_active = true;
        cfg.save()?;
        crate::log::append(
            "ESFRIAR",
            "Modo Esfriar ATIVADO: ventoinhas priorizadas e Turbo pausado para reduzir a temperatura.",
        );
        Ok("Modo Esfriar ativo: ventoinhas priorizadas e aquecimento reduzido.".to_string())
    } else {
        for &(id, sub, set, _, fallback) in COOL_TARGETS {
            let restore_ac = cfg.cool_backup_ac.get(id).copied().unwrap_or(fallback);
            let _ = write_ac_val(&scheme, sub, set, restore_ac);
            if let Some(restore_dc) = cfg.cool_backup_dc.get(id).copied() {
                let _ = write_dc_val(&scheme, sub, set, restore_dc);
            }
        }
        unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &scheme) };

        let target_mode = match cfg.cool_backup_overlay.as_deref() {
            Some("performance") => WinPowerMode::BestPerformance,
            Some("efficiency") => WinPowerMode::BestEfficiency,
            _ => WinPowerMode::Balanced,
        };
        let _ = set_win_power_mode(target_mode);

        cfg.cool_mode_active = false;
        cfg.cool_backup_overlay = None;
        cfg.cool_backup_ac.clear();
        cfg.cool_backup_dc.clear();
        cfg.save()?;
        crate::log::append(
            "ESFRIAR",
            &format!("Modo Esfriar DESATIVADO: restaurado modo '{}'.", target_mode.label()),
        );
        Ok(format!(
            "Modo Esfriar desativado — desempenho restaurado ({}).",
            target_mode.label()
        ))
    }
}

pub fn set_tweak_enabled(id: &str, enable: bool, cfg: &mut Config) -> Result<String, String> {
    // If Cool Mode is active and user manually adjusts a Cool-controlled setting, restore Cool Mode first
    // so we NEVER poison `power_originais` with temporary Cool Mode values (99 / 0 / 80)!
    if cfg.cool_mode_active
        && matches!(id, "max100" | "min100" | "boost" | "epp" | "intel_gpu" | "resfriamento")
    {
        let _ = set_cool_mode(false, cfg);
    }

    let def = POWER_TWEAKS
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("ajuste desconhecido: {id}"))?;
    let scheme = get_active_scheme_guid().ok_or("Não foi possível encontrar o plano de energia ativo.")?;

    let mut cur_ac: u32 = 0;
    let mut cur_dc: u32 = 0;
    let has_ac = unsafe {
        PowerReadACValueIndex(std::ptr::null_mut(), &scheme, &def.subgroup, &def.setting, &mut cur_ac) == 0
    };
    let has_dc = unsafe {
        PowerReadDCValueIndex(std::ptr::null_mut(), &scheme, &def.subgroup, &def.setting, &mut cur_dc) == 0
    };
    if !has_ac {
        return Err(format!("{}: configuração indisponível neste PC.", def.title));
    }

    if enable {
        cfg.power_originais
            .entry(id.to_string())
            .or_insert([cur_ac, if has_dc { cur_dc } else { cur_ac }]);

        let rc = unsafe {
            PowerWriteACValueIndex(
                std::ptr::null_mut(),
                &scheme,
                &def.subgroup,
                &def.setting,
                def.target_ac,
            )
        };
        if rc != 0 {
            return Err(format!("Não foi possível aplicar \"{}\" (código {rc}).", def.title));
        }
        unsafe {
            PowerSetActiveScheme(std::ptr::null_mut(), &scheme);
        }
        let _ = cfg.save();
        crate::log::append("ENERGIA", &format!("Ligado: {} (AC={})", def.title, def.target_ac));
        Ok(format!("{} ativado na tomada!", def.title))
    } else {
        let orig = cfg.power_originais.remove(id);
        let restore_ac = orig.map(|o| o[0]).unwrap_or_else(|| default_balanced_ac(id));
        let rc = unsafe {
            PowerWriteACValueIndex(
                std::ptr::null_mut(),
                &scheme,
                &def.subgroup,
                &def.setting,
                restore_ac,
            )
        };
        if rc != 0 {
            return Err(format!("Não foi possível restaurar \"{}\" (código {rc}).", def.title));
        }
        if let Some([_, orig_dc]) = orig {
            unsafe {
                let _ = PowerWriteDCValueIndex(
                    std::ptr::null_mut(),
                    &scheme,
                    &def.subgroup,
                    &def.setting,
                    orig_dc,
                );
            }
        }
        unsafe {
            PowerSetActiveScheme(std::ptr::null_mut(), &scheme);
        }
        let _ = cfg.save();
        crate::log::append("ENERGIA", &format!("Restaurado: {} (AC={restore_ac})", def.title));
        Ok(format!("{} voltou ao padrão.", def.title))
    }
}

fn default_balanced_ac(id: &str) -> u32 {
    match id {
        "max100" => 100,
        "min100" => 5,
        "resfriamento" => 1,
        "boost" => 2,
        "boost_pol" => 60,
        "epp" => 33,
        "pcie" => 2,
        "intel_gpu" => 1,
        "wifi" => 0,
        "usb" => 1,
        "disco" => 30,
        _ => 0,
    }
}

/// Apply the optimal Surface Book 3 configuration (Native Balanced S0ix + Best Performance overlay + 10 safe AC tweaks).
pub fn apply_optimal_ac(cfg: &mut Config) -> Result<String, String> {
    // Restore Cool Mode FIRST if active so we never back up Cool Mode values into `power_originais`!
    if cfg.cool_mode_active {
        let _ = set_cool_mode(false, cfg);
    }
    ensure_balanced_scheme()?;
    set_win_power_mode(WinPowerMode::BestPerformance)?;
    let mut ok_count = 0usize;
    let mut errs = Vec::new();
    for def in POWER_TWEAKS.iter().filter(|d| d.recommended) {
        match set_tweak_enabled(def.id, true, cfg) {
            Ok(_) => ok_count += 1,
            Err(e) => errs.push(e),
        }
    }
    if errs.is_empty() {
        Ok(format!("Modo Boost ativado ({ok_count} ajustes + Melhor desempenho)."))
    } else {
        Ok(format!("Melhor desempenho ativo + {ok_count} ajustes ({} avisos).", errs.len()))
    }
}

/// Restore all backed-up AC power settings and Balanced Power Mode.
pub fn restore_all_power(cfg: &mut Config) -> Result<String, String> {
    if cfg.cool_mode_active {
        let _ = set_cool_mode(false, cfg);
    }
    let keys: Vec<String> = cfg.power_originais.keys().cloned().collect();
    let mut n = 0usize;
    for k in keys {
        if set_tweak_enabled(&k, false, cfg).is_ok() {
            n += 1;
        }
    }
    set_win_power_mode(WinPowerMode::Balanced)?;
    Ok(format!("{n} ajuste(s) de energia restaurado(s) + Modo Equilibrado."))
}

fn count_hidden_processor_settings() -> usize {
    let mut hidden = 0;
    for def in POWER_TWEAKS {
        let path = format!(
            r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{}\{}",
            guid_to_string(&def.subgroup),
            guid_to_string(&def.setting)
        );
        if let Some(attr) = read_reg_dword(&path, "Attributes") {
            if (attr & 1) != 0 {
                hidden += 1;
            }
        }
    }
    hidden
}

/// Unhide all processor/power settings natively by setting Attributes = 2 in Registry (instant!).
pub fn unhide_power_settings() -> Result<usize, String> {
    let mut changed = 0usize;
    for def in POWER_TWEAKS {
        let path = format!(
            r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{}\{}",
            guid_to_string(&def.subgroup),
            guid_to_string(&def.setting)
        );
        if write_reg_dword(&path, "Attributes", 2).is_ok() {
            changed += 1;
        }
    }
    if changed == 0 {
        Err("Precisa de permissão de Administrador para liberar opções ocultas.".to_string())
    } else {
        crate::log::append("ENERGIA", &format!("Opções ocultas liberadas nativamente: {changed}"));
        Ok(changed)
    }
}

fn read_reg_dword(subkey: &str, name: &str) -> Option<u32> {
    let k = to_wide(subkey);
    let n = to_wide(name);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, k.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) != 0 {
            return None;
        }
        let mut val: u32 = 0;
        let mut sz: u32 = 4;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(h, n.as_ptr(), std::ptr::null(), &mut ty, &mut val as *mut u32 as *mut u8, &mut sz);
        RegCloseKey(h);
        if rc == 0 { Some(val) } else { None }
    }
}

fn write_reg_dword(subkey: &str, name: &str, val: u32) -> Result<(), u32> {
    let k = to_wide(subkey);
    let n = to_wide(name);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_LOCAL_MACHINE, k.as_ptr(), 0, KEY_SET_VALUE, &mut h);
        if rc != 0 {
            return Err(rc);
        }
        let rc2 = RegSetValueExW(h, n.as_ptr(), 0, REG_DWORD, &val as *const u32 as *const u8, 4);
        RegCloseKey(h);
        if rc2 == 0 { Ok(()) } else { Err(rc2) }
    }
}

// =========================================================================
// Live native CPU frequency via CallNtPowerInformation(ProcessorInformation)
// =========================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[derive(Debug, Clone, Default)]
pub struct CpuClockInfo {
    pub current_mhz: u32,
    pub nominal_mhz: u32,
    pub limit_mhz: u32,
    pub logical_cores: u32,
    pub is_throttled: bool,
    pub prochot_active: bool,
}

pub fn is_prochot_active(cpu: &CpuClockInfo, gtx_temp_c: Option<u32>) -> bool {
    cpu.prochot_active || gtx_temp_c.map(|t| t >= 82).unwrap_or(false)
}

pub fn read_cpu_clocks() -> CpuClockInfo {
    unsafe {
        let mut si: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut si);
        let n = si.dwNumberOfProcessors.clamp(1, 64) as usize;
        let mut buf = vec![ProcessorPowerInformation::default(); n];
        let status = CallNtPowerInformation(
            ProcessorInformation,
            std::ptr::null(),
            0,
            buf.as_mut_ptr() as *mut c_void,
            (n * std::mem::size_of::<ProcessorPowerInformation>()) as u32,
        );
        if status != 0 {
            return CpuClockInfo {
                logical_cores: n as u32,
                ..Default::default()
            };
        }
        let max_cur = buf.iter().map(|p| p.current_mhz).max().unwrap_or(0);
        let nominal = buf.first().map(|p| p.max_mhz).unwrap_or(0);
        let limit = buf.iter().map(|p| p.mhz_limit).min().unwrap_or(nominal);
        let is_throttled = nominal > 0 && limit < nominal;
        let prochot_active = nominal > 0 && limit < nominal.saturating_mul(85) / 100;
        CpuClockInfo {
            current_mhz: max_cur,
            nominal_mhz: nominal,
            limit_mhz: limit,
            logical_cores: n as u32,
            is_throttled,
            prochot_active,
        }
    }
}
