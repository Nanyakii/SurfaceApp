//! 100% Native NVIDIA GTX management via cfgmgr32.dll + Registry + on-demand NVML.
//! ZERO PowerShell calls! Disable/Enable runs in ~50-200 ms instead of 8,000+ ms.

use crate::{from_wide_slice, to_wide};
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CR_SUCCESS: u32 = 0;
const DN_HAS_PROBLEM: u32 = 0x0000_0400;
const CM_PROB_DISABLED: u32 = 22;
const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x0000_0100;
const CM_GETIDLIST_FILTER_CLASS: u32 = 0x0000_0200;
const CM_LOCATE_DEVNODE_NORMAL: u32 = 0x0000_0000;
const CM_DISABLE_UI_NOT_OK: u32 = 0x0000_0004;
const CM_DRP_DEVICEDESC: u32 = 0x0000_0001;
const CM_DRP_FRIENDLYNAME: u32 = 0x0000_000D;
const CM_DRP_DEVICE_POWER_DATA: u32 = 0x0000_001F;
const POWER_DEVICE_D0: u32 = 1;

const DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";

#[repr(C)]
struct DevPropKey {
    fmtid: GUID,
    pid: u32,
}

// DEVPKEY_Device_PowerData = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 32
const DEVPKEY_DEVICE_POWERDATA: DevPropKey = DevPropKey {
    fmtid: GUID {
        data1: 0xa45c_254e,
        data2: 0xdf1c,
        data3: 0x4efd,
        data4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    },
    pid: 32,
};

type FnGetDevIdListSizeW =
    unsafe extern "system" fn(*mut u32, *const u16, u32) -> u32;
type FnGetDevIdListW =
    unsafe extern "system" fn(*const u16, *mut u16, u32, u32) -> u32;
type FnLocateDevNodeW =
    unsafe extern "system" fn(*mut u32, *mut u16, u32) -> u32;
type FnGetDevNodeStatus =
    unsafe extern "system" fn(*mut u32, *mut u32, u32, u32) -> u32;
type FnGetDevNodeRegPropW =
    unsafe extern "system" fn(u32, u32, *mut u32, *mut c_void, *mut u32, u32) -> u32;
type FnGetDevNodePropertyW =
    unsafe extern "system" fn(u32, *const DevPropKey, *mut u32, *mut u8, *mut u32, u32) -> u32;
type FnDisableDevNode = unsafe extern "system" fn(u32, u32) -> u32;
type FnEnableDevNode = unsafe extern "system" fn(u32, u32) -> u32;

struct CfgMgrApi {
    _module: HMODULE,
    get_list_size: FnGetDevIdListSizeW,
    get_list: FnGetDevIdListW,
    locate: FnLocateDevNodeW,
    get_status: FnGetDevNodeStatus,
    get_prop: FnGetDevNodeRegPropW,
    get_dev_prop: Option<FnGetDevNodePropertyW>,
    disable: FnDisableDevNode,
    enable: FnEnableDevNode,
}

unsafe impl Send for CfgMgrApi {}
unsafe impl Sync for CfgMgrApi {}

static CFGMGR_API: OnceLock<Option<CfgMgrApi>> = OnceLock::new();
static FRIENDLY_NAME_CACHE: OnceLock<Mutex<(String, String)>> = OnceLock::new();

impl CfgMgrApi {
    fn get() -> Option<&'static Self> {
        CFGMGR_API
            .get_or_init(|| unsafe {
                let name = to_wide("cfgmgr32.dll");
                let module = LoadLibraryW(name.as_ptr());
                if module.is_null() {
                    return None;
                }
                macro_rules! sym {
                    ($s:literal, $t:ty) => {{
                        let p = GetProcAddress(module, concat!($s, "\0").as_ptr());
                        if p.is_none() {
                            FreeLibrary(module);
                            return None;
                        }
                        std::mem::transmute::<_, $t>(p.unwrap())
                    }};
                }
                let get_dev_prop = GetProcAddress(module, b"CM_Get_DevNode_PropertyW\0".as_ptr())
                    .map(|p| std::mem::transmute::<_, FnGetDevNodePropertyW>(p));
                Some(Self {
                    _module: module,
                    get_list_size: sym!("CM_Get_Device_ID_List_SizeW", FnGetDevIdListSizeW),
                    get_list: sym!("CM_Get_Device_ID_ListW", FnGetDevIdListW),
                    locate: sym!("CM_Locate_DevNodeW", FnLocateDevNodeW),
                    get_status: sym!("CM_Get_DevNode_Status", FnGetDevNodeStatus),
                    get_prop: sym!("CM_Get_DevNode_Registry_PropertyW", FnGetDevNodeRegPropW),
                    get_dev_prop,
                    disable: sym!("CM_Disable_DevNode", FnDisableDevNode),
                    enable: sym!("CM_Enable_DevNode", FnEnableDevNode),
                })
            })
            .as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GtxState {
    Active,
    Disabled,
    Detached,
    Problem(u32),
}

impl GtxState {
    pub fn label(&self) -> String {
        match self {
            GtxState::Active => "Ativa".to_string(),
            GtxState::Disabled => "Desativada".to_string(),
            GtxState::Detached => "Desconectada".to_string(),
            GtxState::Problem(code) => format!("Problema ({code})"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GtxInfo {
    pub state: GtxState,
    pub instance_id: String,
    pub friendly_name: String,
    pub config_flags: Option<u32>,
}

/// Detect the NVIDIA discrete GPU natively via cfgmgr32.dll (< 0.5 ms).
pub fn detect_gtx(known_id: Option<&str>) -> GtxInfo {
    let Some(api) = CfgMgrApi::get() else {
        return GtxInfo {
            state: GtxState::Detached,
            instance_id: known_id.unwrap_or("").to_string(),
            friendly_name: "NVIDIA GeForce GTX".to_string(),
            config_flags: None,
        };
    };

    // 1. Scan present Display devices for PCI\VEN_10DE
    let filter = to_wide(DISPLAY_CLASS_GUID);
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut len: u32 = 0;
    let mut found_id: Option<String> = None;

    unsafe {
        if (api.get_list_size)(&mut len, filter.as_ptr(), flags) == CR_SUCCESS && len > 1 {
            let mut buf = vec![0u16; len as usize];
            if (api.get_list)(filter.as_ptr(), buf.as_mut_ptr(), len, flags) == CR_SUCCESS {
                let mut start = 0usize;
                while start < buf.len() && buf[start] != 0 {
                    let end = buf[start..]
                        .iter()
                        .position(|&c| c == 0)
                        .map(|p| start + p)
                        .unwrap_or(buf.len());
                    let id = String::from_utf16_lossy(&buf[start..end]);
                    if id.to_ascii_uppercase().contains("VEN_10DE") {
                        found_id = Some(id);
                        break;
                    }
                    start = end + 1;
                }
            }
        }
    }

    let instance_id = match found_id {
        Some(id) => id,
        None => {
            let fallback = known_id.unwrap_or("").to_string();
            let cf = if !fallback.is_empty() {
                read_config_flags(&fallback)
            } else {
                None
            };
            return GtxInfo {
                state: GtxState::Detached,
                instance_id: fallback,
                friendly_name: "NVIDIA GeForce GTX".to_string(),
                config_flags: cf,
            };
        }
    };

    query_instance_with_api(&api, &instance_id)
}

/// Fast state check when we already know the exact InstanceId.
pub fn query_gtx_by_id(instance_id: &str) -> GtxInfo {
    if instance_id.is_empty() {
        return detect_gtx(None);
    }
    let Some(api) = CfgMgrApi::get() else {
        return GtxInfo {
            state: GtxState::Detached,
            instance_id: instance_id.to_string(),
            friendly_name: "NVIDIA GeForce GTX".to_string(),
            config_flags: None,
        };
    };
    query_instance_with_api(&api, instance_id)
}

fn query_instance_with_api(api: &CfgMgrApi, instance_id: &str) -> GtxInfo {
    let mut wide_id = to_wide(instance_id);
    let mut devinst: u32 = 0;
    let cf = read_config_flags(instance_id);

    unsafe {
        let cr = (api.locate)(&mut devinst, wide_id.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL);
        if cr != CR_SUCCESS {
            return GtxInfo {
                state: GtxState::Detached,
                instance_id: instance_id.to_string(),
                friendly_name: "NVIDIA GeForce GTX".to_string(),
                config_flags: cf,
            };
        }

        let mut status: u32 = 0;
        let mut problem: u32 = 0;
        let state = if (api.get_status)(&mut status, &mut problem, devinst, 0) == CR_SUCCESS {
            if (status & DN_HAS_PROBLEM) != 0 {
                if problem == CM_PROB_DISABLED {
                    GtxState::Disabled
                } else {
                    GtxState::Problem(problem)
                }
            } else {
                GtxState::Active
            }
        } else {
            GtxState::Detached
        };

        let friendly_name = cached_friendly_name(api, devinst, instance_id);

        GtxInfo {
            state,
            instance_id: instance_id.to_string(),
            friendly_name,
            config_flags: cf,
        }
    }
}

fn cached_friendly_name(api: &CfgMgrApi, devinst: u32, instance_id: &str) -> String {
    let cache = FRIENDLY_NAME_CACHE.get_or_init(|| Mutex::new((String::new(), String::new())));
    if let Ok(g) = cache.lock() {
        if g.0 == instance_id && !g.1.is_empty() {
            return g.1.clone();
        }
    }
    let name = unsafe {
        read_dev_string(api, devinst, CM_DRP_FRIENDLYNAME)
            .or_else(|| read_dev_string(api, devinst, CM_DRP_DEVICEDESC))
            .unwrap_or_else(|| "NVIDIA GeForce GTX".to_string())
    };
    if let Ok(mut g) = cache.lock() {
        g.0 = instance_id.to_string();
        g.1 = name.clone();
    }
    name
}

/// Checks `DEVPKEY_Device_PowerData` (`CM_POWER_DATA.PD_MostRecentPowerState`) without waking the GPU.
/// Returns `Some(true)` for `PowerDeviceD0`, `Some(false)` for `D1..=D3` (sleeping/D3cold), or `None` if unreadable.
pub fn query_device_d0(instance_id: &str) -> Option<bool> {
    if instance_id.is_empty() {
        return None;
    }
    let api = CfgMgrApi::get()?;
    let mut wide_id = to_wide(instance_id);
    let mut devinst: u32 = 0;
    unsafe {
        if (api.locate)(&mut devinst, wide_id.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let mut buf = [0u8; 64];
        if let Some(get_dp) = api.get_dev_prop {
            let mut ptype: u32 = 0;
            let mut sz = buf.len() as u32;
            if get_dp(
                devinst,
                &DEVPKEY_DEVICE_POWERDATA,
                &mut ptype,
                buf.as_mut_ptr(),
                &mut sz,
                0,
            ) == CR_SUCCESS
                && sz >= 8
            {
                let state = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
                if state != 0 {
                    return Some(state == POWER_DEVICE_D0);
                }
            }
        }
        let mut rtype: u32 = 0;
        let mut sz = buf.len() as u32;
        if (api.get_prop)(
            devinst,
            CM_DRP_DEVICE_POWER_DATA,
            &mut rtype,
            buf.as_mut_ptr() as *mut c_void,
            &mut sz,
            0,
        ) == CR_SUCCESS
            && sz >= 8
        {
            let state = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
            if state != 0 {
                return Some(state == POWER_DEVICE_D0);
            }
        }
    }
    None
}

/// Returns `true` unless the GPU is confirmed in a low-power sleep state (`D1..=D3`).
pub fn is_gtx_in_d0(instance_id: &str) -> bool {
    query_device_d0(instance_id).unwrap_or(true)
}

unsafe fn read_dev_string(api: &CfgMgrApi, devinst: u32, prop: u32) -> Option<String> {
    let mut reg_type: u32 = 0;
    let mut bytes: u32 = 512;
    let mut buf = vec![0u16; 256];
    let cr = (api.get_prop)(
        devinst,
        prop,
        &mut reg_type,
        buf.as_mut_ptr() as *mut c_void,
        &mut bytes,
        0,
    );
    if cr == CR_SUCCESS && bytes >= 2 {
        let s = from_wide_slice(&buf);
        if !s.trim().is_empty() {
            return Some(s);
        }
    }
    None
}

/// Disable the GTX natively via CM_Disable_DevNode (~50-150 ms), falling back to pnputil.exe.
pub fn disable_gtx(instance_id: &str) -> Result<u64, String> {
    if instance_id.is_empty() {
        return Err("GTX não encontrada.".to_string());
    }
    let t0 = Instant::now();

    if let Some(api) = CfgMgrApi::get() {
        let mut wide_id = to_wide(instance_id);
        let mut devinst: u32 = 0;
        unsafe {
            let cr_loc = (api.locate)(&mut devinst, wide_id.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL);
            if cr_loc == CR_SUCCESS {
                let cr_dis = (api.disable)(devinst, CM_DISABLE_UI_NOT_OK);
                if cr_dis == CR_SUCCESS {
                    return Ok(t0.elapsed().as_millis() as u64);
                }
            }
        }
    }

    // Ultra-fast fallback: pnputil.exe (~80 ms, still 100x faster than PowerShell!)
    let out = Command::new("pnputil.exe")
        .args(["/disable-device", instance_id])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Não foi possível desativar a GTX: {e}"))?;

    if out.status.success() {
        Ok(t0.elapsed().as_millis() as u64)
    } else {
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let detail = format!("{msg} {err}").trim().to_string();
        if detail.is_empty() {
            Err("Não foi possível desativar a GTX (verifique o Modo Administrador).".to_string())
        } else {
            Err(format!("Não foi possível desativar a GTX: {detail}"))
        }
    }
}

/// Enable the GTX natively via CM_Enable_DevNode (~100-300 ms), falling back to pnputil.exe.
pub fn enable_gtx(instance_id: &str) -> Result<u64, String> {
    if instance_id.is_empty() {
        return Err("GTX não encontrada.".to_string());
    }
    let t0 = Instant::now();

    if let Some(api) = CfgMgrApi::get() {
        let mut wide_id = to_wide(instance_id);
        let mut devinst: u32 = 0;
        unsafe {
            let cr_loc = (api.locate)(&mut devinst, wide_id.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL);
            if cr_loc == CR_SUCCESS {
                let cr_en = (api.enable)(devinst, 0);
                if cr_en == CR_SUCCESS {
                    return Ok(t0.elapsed().as_millis() as u64);
                }
            }
        }
    }

    let out = Command::new("pnputil.exe")
        .args(["/enable-device", instance_id])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Não foi possível reativar a GTX: {e}"))?;

    if out.status.success() {
        Ok(t0.elapsed().as_millis() as u64)
    } else {
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let detail = format!("{msg} {err}").trim().to_string();
        if detail.is_empty() {
            Err("Não foi possível reativar a GTX (verifique o Modo Administrador).".to_string())
        } else {
            Err(format!("Não foi possível reativar a GTX: {detail}"))
        }
    }
}

pub fn read_config_flags(instance_id: &str) -> Option<u32> {
    let subkey = to_wide(&format!(r"SYSTEM\CurrentControlSet\Enum\{instance_id}"));
    let val_name = to_wide("ConfigFlags");
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) != 0 {
            return None;
        }
        let mut val: u32 = 0;
        let mut size: u32 = 4;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            &mut val as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if rc == 0 {
            Some(val)
        } else {
            None
        }
    }
}

/// Clear ConfigFlags -> 0 directly (requires SYSTEM), or run the SurfaceApp-Limpar SYSTEM task.
pub fn clear_config_flags_direct(instance_id: &str) -> Result<String, String> {
    let cur = read_config_flags(instance_id).ok_or("chave do dispositivo não encontrada")?;
    if cur == 0 {
        return Ok("ConfigFlags já era 0".to_string());
    }
    let subkey = to_wide(&format!(r"SYSTEM\CurrentControlSet\Enum\{instance_id}"));
    let val_name = to_wide("ConfigFlags");
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc_open = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &mut hkey,
        );
        if rc_open != 0 {
            return Err(format!("sem permissão direta (código {rc_open})"));
        }
        let zero: u32 = 0;
        let rc_set = RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_DWORD,
            &zero as *const u32 as *const u8,
            4,
        );
        RegCloseKey(hkey);
        if rc_set == 0 {
            Ok(format!("ConfigFlags {cur} -> 0"))
        } else {
            Err(format!("RegSetValueExW falhou ({rc_set})"))
        }
    }
}

pub fn trigger_clear_flag_task(instance_id: &str) -> Result<String, String> {
    if let Ok(msg) = clear_config_flags_direct(instance_id) {
        return Ok(msg);
    }
    let out = Command::new("schtasks.exe")
        .args(["/Run", "/TN", "SurfaceApp-Limpar"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("schtasks falhou: {e}"))?;
    if out.status.success() {
        Ok("ConfigFlags -> 0 (via tarefa SYSTEM)".to_string())
    } else {
        Err("falha ao executar tarefa SurfaceApp-Limpar".to_string())
    }
}

// =========================================================================
// On-demand NVML Telemetry (GUI ONLY — unloads nvml.dll immediately so we
// never hold an NVIDIA driver handle open when the user detaches the screen!)
// =========================================================================

#[derive(Debug, Clone, Default)]
pub struct NvmlTelemetry {
    pub name: String,
    pub driver_version: String,
    pub temp_c: u32,
    pub clock_graphics_mhz: u32,
    pub clock_mem_mhz: u32,
    pub power_w: f32,
    pub gpu_util_pct: u32,
    pub vram_used_mb: u64,
    pub vram_total_mb: u64,
}

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

pub fn read_nvml_telemetry_if_d0(instance_id: &str) -> Option<NvmlTelemetry> {
    if !is_gtx_in_d0(instance_id) {
        return None;
    }
    read_nvml_telemetry()
}

pub fn read_nvml_telemetry() -> Option<NvmlTelemetry> {
    unsafe {
        let dll = to_wide("nvml.dll");
        let h = LoadLibraryW(dll.as_ptr());
        if h.is_null() {
            return None;
        }
        let result = read_nvml_inner(h);
        FreeLibrary(h);
        result
    }
}

unsafe fn read_nvml_inner(h: HMODULE) -> Option<NvmlTelemetry> {
    type FnInit = unsafe extern "C" fn() -> i32;
    type FnShutdown = unsafe extern "C" fn() -> i32;
    type FnGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type FnGetStr = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
    type FnGetDriver = unsafe extern "C" fn(*mut u8, u32) -> i32;
    type FnGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type FnGetClock = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type FnGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type FnGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
    type FnGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

    macro_rules! load_opt {
        ($name:literal, $t:ty) => {
            GetProcAddress(h, concat!($name, "\0").as_ptr()).map(|f| std::mem::transmute::<_, $t>(f))
        };
    }

    let init = load_opt!("nvmlInit_v2", FnInit)?;
    let shutdown = load_opt!("nvmlShutdown", FnShutdown)?;
    let get_handle = load_opt!("nvmlDeviceGetHandleByIndex_v2", FnGetHandle)?;

    if init() != 0 {
        return None;
    }

    let mut dev: *mut c_void = std::ptr::null_mut();
    let ok = get_handle(0, &mut dev) == 0 && !dev.is_null();
    if !ok {
        shutdown();
        return None;
    }

    let mut tel = NvmlTelemetry::default();

    if let Some(f) = load_opt!("nvmlDeviceGetName", FnGetStr) {
        let mut buf = [0u8; 96];
        if f(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            tel.name = String::from_utf8_lossy(&buf[..end]).to_string();
        }
    }
    if let Some(f) = load_opt!("nvmlSystemGetDriverVersion", FnGetDriver) {
        let mut buf = [0u8; 64];
        if f(buf.as_mut_ptr(), buf.len() as u32) == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            tel.driver_version = String::from_utf8_lossy(&buf[..end]).to_string();
        }
    }
    if let Some(f) = load_opt!("nvmlDeviceGetTemperature", FnGetTemp) {
        let _ = f(dev, 0, &mut tel.temp_c);
    }
    if let Some(f) = load_opt!("nvmlDeviceGetClockInfo", FnGetClock) {
        let _ = f(dev, 0, &mut tel.clock_graphics_mhz); // NVML_CLOCK_GRAPHICS
        let _ = f(dev, 2, &mut tel.clock_mem_mhz); // NVML_CLOCK_MEM
    }
    if let Some(f) = load_opt!("nvmlDeviceGetPowerUsage", FnGetPower) {
        let mut mw: u32 = 0;
        if f(dev, &mut mw) == 0 {
            tel.power_w = mw as f32 / 1000.0;
        }
    }
    if let Some(f) = load_opt!("nvmlDeviceGetUtilizationRates", FnGetUtil) {
        let mut u = NvmlUtilization { gpu: 0, memory: 0 };
        if f(dev, &mut u) == 0 {
            tel.gpu_util_pct = u.gpu;
        }
    }
    if let Some(f) = load_opt!("nvmlDeviceGetMemoryInfo", FnGetMem) {
        let mut m = NvmlMemory {
            total: 0,
            free: 0,
            used: 0,
        };
        if f(dev, &mut m) == 0 {
            tel.vram_used_mb = m.used / (1024 * 1024);
            tel.vram_total_mb = m.total / (1024 * 1024);
        }
    }

    shutdown();
    Some(tel)
}
