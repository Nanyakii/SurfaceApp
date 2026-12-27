//! Non-destructive Physical Keyboard Backlight LED probe & sync state.
//! - Probes HID LampArray (`UsagePage 0x0059`) + Windows Dynamic Lighting (`HKCU\Software\Microsoft\Lighting`)
//!   without opening exclusive HID handles or mutating SurfaceHidMini firmware state.
//! - On Surface Book 3 (where `HID\TARGET_KIP` is encapsulated by `SurfaceHidMini` and no public WMI
//!   class exposes keyboard backlight), cleanly syncs with `Config::kbd_led_sync_enabled` and
//!   `Config::kbd_led_level` (`0..=3`: 0 = off, 1 = low, 2 = medium, 3 = high).

use crate::config::Config;
use crate::reg::{self, Root};
use crate::to_wide;
use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const USAGE_PAGE_LIGHTING: u16 = 0x0059;
const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyboardLedState {
    pub level: u8,
    pub is_on: bool,
    pub hardware_read: bool,
}

impl KeyboardLedState {
    pub fn from_level(level: u8, hardware_read: bool) -> Self {
        let clamped = level.min(3);
        Self {
            level: clamped,
            is_on: clamped > 0,
            hardware_read,
        }
    }

    pub fn brightness_factor(self) -> f32 {
        match self.level {
            0 => 0.0,
            1 => 0.35,
            2 => 0.68,
            _ => 1.0,
        }
    }

    pub fn level_label(self) -> &'static str {
        match self.level {
            0 => "Apagado",
            1 => "Baixo (1/3)",
            2 => "Médio (2/3)",
            _ => "Máximo (3/3)",
        }
    }
}

#[repr(C)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    _reserved: [u16; 62],
}

/// Non-destructively probes whether a Windows Dynamic Lighting / HID LampArray (`UsagePage 0x0059`)
/// keyboard backlight device is readable. Returns `None` on standard Surface Book 3 `SurfaceHidMini`
/// where keyboard backlight is EC-managed.
pub fn probe_hardware_led() -> Option<KeyboardLedState> {
    if !has_hid_lamp_array_device() {
        return None;
    }

    let subkey = r"Software\Microsoft\Lighting";
    let enabled = reg::read_dword(Root::Hkcu, subkey, "AmbientLightingEnabled")?;
    if enabled == 0 {
        return Some(KeyboardLedState::from_level(0, true));
    }
    let brightness = reg::read_dword(Root::Hkcu, subkey, "Brightness").unwrap_or(67);
    let level = match brightness {
        0 => 0,
        1..=35 => 1,
        36..=72 => 2,
        _ => 3,
    };
    Some(KeyboardLedState::from_level(level, true))
}

fn has_hid_lamp_array_device() -> bool {
    type FnGetHidGuid = unsafe extern "system" fn(*mut GUID);
    type FnGetPreparsed = unsafe extern "system" fn(HANDLE, *mut *mut c_void) -> u8;
    type FnFreePreparsed = unsafe extern "system" fn(*mut c_void) -> u8;
    type FnGetCaps = unsafe extern "system" fn(*mut c_void, *mut HidpCaps) -> i32;

    unsafe {
        let dll = to_wide("hid.dll");
        let hmod = LoadLibraryW(dll.as_ptr());
        if hmod.is_null() {
            return false;
        }

        let Some(p_guid) = GetProcAddress(hmod, b"HidD_GetHidGuid\0".as_ptr()) else {
            FreeLibrary(hmod);
            return false;
        };
        let Some(p_prep) = GetProcAddress(hmod, b"HidD_GetPreparsedData\0".as_ptr()) else {
            FreeLibrary(hmod);
            return false;
        };
        let Some(p_free) = GetProcAddress(hmod, b"HidD_FreePreparsedData\0".as_ptr()) else {
            FreeLibrary(hmod);
            return false;
        };
        let Some(p_caps) = GetProcAddress(hmod, b"HidP_GetCaps\0".as_ptr()) else {
            FreeLibrary(hmod);
            return false;
        };

        let get_hid_guid: FnGetHidGuid = std::mem::transmute(p_guid);
        let get_preparsed: FnGetPreparsed = std::mem::transmute(p_prep);
        let free_preparsed: FnFreePreparsed = std::mem::transmute(p_free);
        let get_caps: FnGetCaps = std::mem::transmute(p_caps);

        let mut hid_guid: GUID = std::mem::zeroed();
        get_hid_guid(&mut hid_guid);

        let hdev = SetupDiGetClassDevsW(
            &hid_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if hdev == INVALID_HANDLE_VALUE as isize || hdev == 0 {
            FreeLibrary(hmod);
            return false;
        }

        let mut found = false;
        let mut idx: u32 = 0;
        loop {
            let mut if_data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            if_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(hdev, std::ptr::null(), &hid_guid, idx, &mut if_data) == 0
            {
                break;
            }
            idx += 1;

            let mut req_size: u32 = 0;
            SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &if_data,
                std::ptr::null_mut(),
                0,
                &mut req_size,
                std::ptr::null_mut(),
            );
            if req_size == 0 || req_size > 8192 {
                continue;
            }

            let mut buf = vec![0u8; req_size as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &if_data,
                detail,
                req_size,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }

            let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            // DesiredAccess = 0 -> metadata-only open (never blocks or locks HID device)
            let h = CreateFileW(
                path_ptr,
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                continue;
            }

            let mut prep: *mut c_void = std::ptr::null_mut();
            if get_preparsed(h, &mut prep) != 0 && !prep.is_null() {
                let mut caps: HidpCaps = std::mem::zeroed();
                if get_caps(prep, &mut caps) == HIDP_STATUS_SUCCESS
                    && caps.usage_page == USAGE_PAGE_LIGHTING
                {
                    found = true;
                }
                let _ = free_preparsed(prep);
            }
            CloseHandle(h);
            if found {
                break;
            }
        }

        SetupDiDestroyDeviceInfoList(hdev);
        FreeLibrary(hmod);
        found
    }
}

/// Reads the effective keyboard LED state, probing LampArray hardware when `cfg.kbd_led_sync_enabled`
/// is true and falling back cleanly to `cfg.kbd_led_level` (`0..=3`).
pub fn read_keyboard_led(cfg: &Config) -> KeyboardLedState {
    if cfg.kbd_led_sync_enabled {
        if let Some(hw) = probe_hardware_led() {
            return hw;
        }
    }
    KeyboardLedState::from_level(cfg.kbd_led_level, false)
}

/// Sets the keyboard LED level (`0..=3`) in `cfg` and persists it.
pub fn set_keyboard_led_level(cfg: &mut Config, level: u8) -> KeyboardLedState {
    let clamped = level.min(3);
    cfg.kbd_led_level = clamped;
    let _ = cfg.save();
    KeyboardLedState::from_level(clamped, false)
}

/// Cycles keyboard LED level `0 -> 1 -> 2 -> 3 -> 0` (matching Surface Book 3 hardware key steps).
pub fn cycle_keyboard_led_level(cfg: &mut Config) -> KeyboardLedState {
    let next = (cfg.kbd_led_level.min(3) + 1) % 4;
    set_keyboard_led_level(cfg, next)
}

/// Toggles keyboard LED between OFF (`0`) and default medium (`2`).
pub fn toggle_keyboard_led(cfg: &mut Config) -> KeyboardLedState {
    let next = if cfg.kbd_led_level.min(3) == 0 { 2 } else { 0 };
    set_keyboard_led_level(cfg, next)
}
