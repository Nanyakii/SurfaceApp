//! Segunda tela virtual (Virtual Display Driver, ROOT\DISPLAY\0000).
//! Desativar libera a memoria de video/DWM da tela extra; reativar volta
//! exatamente como estava. Nunca mexe no painel fisico nem em GPU real:
//! so aceita dispositivo ROOT\DISPLAY ou com "virtual" no nome.

use crate::{from_wide_slice, to_wide};
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CR_SUCCESS: u32 = 0;
const DN_HAS_PROBLEM: u32 = 0x0000_0400;
const CM_PROB_DISABLED: u32 = 22;
const CM_GETIDLIST_FILTER_CLASS: u32 = 0x0000_0200;
const CM_LOCATE_DEVNODE_NORMAL: u32 = 0;
const CM_DISABLE_UI_NOT_OK: u32 = 0x0000_0004;
const CM_DRP_DEVICEDESC: u32 = 1;
const CM_DRP_FRIENDLYNAME: u32 = 0x0D;
const DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";

type FnSize = unsafe extern "system" fn(*mut u32, *const u16, u32) -> u32;
type FnList = unsafe extern "system" fn(*const u16, *mut u16, u32, u32) -> u32;
type FnLocate = unsafe extern "system" fn(*mut u32, *mut u16, u32) -> u32;
type FnStatus = unsafe extern "system" fn(*mut u32, *mut u32, u32, u32) -> u32;
type FnProp = unsafe extern "system" fn(u32, u32, *mut u32, *mut c_void, *mut u32, u32) -> u32;
type FnToggle = unsafe extern "system" fn(u32, u32) -> u32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDisplay {
    pub instance_id: String,
    pub name: String,
    pub enabled: bool,
}

pub fn is_virtual_display_id(instance_id: &str, name: &str) -> bool {
    let id = instance_id.to_ascii_uppercase();
    id.starts_with("ROOT\\DISPLAY") || name.to_ascii_lowercase().contains("virtual")
}

struct Api {
    _m: HMODULE,
    size: FnSize,
    list: FnList,
    locate: FnLocate,
    status: FnStatus,
    prop: FnProp,
    disable: FnToggle,
    enable: FnToggle,
}

fn api() -> Option<Api> {
    unsafe {
        let name = to_wide("cfgmgr32.dll");
        let m = LoadLibraryW(name.as_ptr());
        if m.is_null() {
            return None;
        }
        macro_rules! sym {
            ($s:literal, $t:ty) => {{
                match GetProcAddress(m, concat!($s, "\0").as_ptr()) {
                    Some(p) => std::mem::transmute::<_, $t>(p),
                    None => {
                        FreeLibrary(m);
                        return None;
                    }
                }
            }};
        }
        Some(Api {
            _m: m,
            size: sym!("CM_Get_Device_ID_List_SizeW", FnSize),
            list: sym!("CM_Get_Device_ID_ListW", FnList),
            locate: sym!("CM_Locate_DevNodeW", FnLocate),
            status: sym!("CM_Get_DevNode_Status", FnStatus),
            prop: sym!("CM_Get_DevNode_Registry_PropertyW", FnProp),
            disable: sym!("CM_Disable_DevNode", FnToggle),
            enable: sym!("CM_Enable_DevNode", FnToggle),
        })
    }
}

fn prop_str(api: &Api, node: u32, prop: u32) -> String {
    unsafe {
        let mut ty = 0u32;
        let mut len = 0u32;
        if (api.prop)(node, prop, &mut ty, std::ptr::null_mut(), &mut len, 0) != CR_SUCCESS
            || len == 0
        {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize / 2) + 1];
        let mut len2 = len;
        if (api.prop)(
            node,
            prop,
            &mut ty,
            buf.as_mut_ptr() as *mut c_void,
            &mut len2,
            0,
        ) != CR_SUCCESS
        {
            return String::new();
        }
        from_wide_slice(&buf)
    }
}

pub fn detect_virtual_display() -> Option<VirtualDisplay> {
    let api = api()?;
    let filter = to_wide(DISPLAY_CLASS_GUID);
    let flags = CM_GETIDLIST_FILTER_CLASS; // sem PRESENT: acha tambem desativada
    let mut len = 0u32;
    unsafe {
        if (api.size)(&mut len, filter.as_ptr(), flags) != CR_SUCCESS || len <= 1 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if (api.list)(filter.as_ptr(), buf.as_mut_ptr(), len, flags) != CR_SUCCESS {
            return None;
        }
        let mut start = 0usize;
        while start < buf.len() && buf[start] != 0 {
            let end = buf[start..]
                .iter()
                .position(|&c| c == 0)
                .map(|p| start + p)
                .unwrap_or(buf.len());
            let id = String::from_utf16_lossy(&buf[start..end]);
            start = end + 1;
            let mut node = 0u32;
            let mut idw = to_wide(&id);
            if (api.locate)(&mut node, idw.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                continue;
            }
            let friendly = prop_str(&api, node, CM_DRP_FRIENDLYNAME);
            let desc = prop_str(&api, node, CM_DRP_DEVICEDESC);
            let name = if friendly.is_empty() { desc } else { friendly };
            if !is_virtual_display_id(&id, &name) {
                continue;
            }
            let mut st = 0u32;
            let mut prob = 0u32;
            let _ = (api.status)(&mut st, &mut prob, node, 0);
            let enabled = !(st & DN_HAS_PROBLEM != 0 && prob == CM_PROB_DISABLED);
            return Some(VirtualDisplay {
                instance_id: id,
                name: if name.is_empty() {
                    "Tela virtual".to_string()
                } else {
                    name
                },
                enabled,
            });
        }
    }
    None
}

pub fn set_virtual_display_enabled(enabled: bool) -> Result<String, String> {
    let vd = detect_virtual_display()
        .ok_or("Segunda tela virtual não encontrada neste PC.".to_string())?;
    if vd.enabled == enabled {
        return Ok(if enabled {
            "Tela virtual já estava ligada.".to_string()
        } else {
            "Tela virtual já estava desligada.".to_string()
        });
    }
    if !crate::is_elevated() {
        return Err("Precisa de Administrador para ligar/desligar a tela virtual.".to_string());
    }
    let api = api().ok_or("cfgmgr32 indisponível.".to_string())?;
    let rc = unsafe {
        let mut node = 0u32;
        let mut idw = to_wide(&vd.instance_id);
        if (api.locate)(&mut node, idw.as_mut_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return Err("Não localizei a tela virtual.".to_string());
        }
        if enabled {
            (api.enable)(node, 0)
        } else {
            (api.disable)(node, CM_DISABLE_UI_NOT_OK)
        }
    };
    if rc != CR_SUCCESS {
        // Fallback pnputil (mesmo caminho do Guardião GTX)
        let verb = if enabled { "/enable-device" } else { "/disable-device" };
        let out = Command::new("pnputil.exe")
            .args([verb, &vd.instance_id])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "Windows recusou {} a tela virtual (código {rc}).",
                if enabled { "ligar" } else { "desligar" }
            ));
        }
    }
    crate::log::append(
        "TELA-VIRTUAL",
        &format!(
            "{} {} ({})",
            if enabled { "Ligada" } else { "Desligada" },
            vd.name,
            vd.instance_id
        ),
    );
    Ok(if enabled {
        "Tela virtual ligada de volta.".to_string()
    } else {
        "Tela virtual desligada. Memória de vídeo liberada; religa aqui quando quiser.".to_string()
    })
}
