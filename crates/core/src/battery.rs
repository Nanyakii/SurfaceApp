//! 100% Native Windows Battery IOCTL reader (ZERO PowerShell / ZERO WMI).
//! On Surface Book 3, queries both the 2-cell clipboard (tablet, ~8V) and
//! 3-cell keyboard base (~12.6V) batteries in < 1 ms.

use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

// GUID_DEVINTERFACE_BATTERY = {72631e54-78a4-11d0-bcf7-00aa00b7b32a}
const GUID_DEVINTERFACE_BATTERY: GUID = GUID {
    data1: 0x72631e54,
    data2: 0x78a4,
    data3: 0x11d0,
    data4: [0xbc, 0xf7, 0x00, 0xaa, 0x00, 0xb7, 0xb3, 0x2a],
};

const IOCTL_BATTERY_QUERY_TAG: u32 = 0x0029_4040;
const IOCTL_BATTERY_QUERY_INFORMATION: u32 = 0x0029_4044;
const IOCTL_BATTERY_QUERY_STATUS: u32 = 0x0029_404C;

const BATTERY_POWER_ONLINE: u32 = 0x0000_0001;
const BATTERY_DISCHARGING: u32 = 0x0000_0002;
const BATTERY_CHARGING: u32 = 0x0000_0004;

#[repr(C)]
struct BatteryQueryInformation {
    battery_tag: u32,
    information_level: u32,
    at_rate: i32,
}

#[repr(C)]
struct BatteryInformation {
    capabilities: u32,
    technology: u8,
    reserved: [u8; 3],
    chemistry: [u8; 4],
    designed_capacity: u32,
    full_charged_capacity: u32,
    default_alert1: u32,
    default_alert2: u32,
    critical_bias: u32,
    cycle_count: u32,
}

#[repr(C)]
struct BatteryWaitStatus {
    battery_tag: u32,
    timeout: u32,
    power_state: u32,
    low_capacity: u32,
    high_capacity: u32,
}

#[repr(C)]
struct BatteryStatus {
    power_state: u32,
    capacity: u32,
    voltage: u32,
    rate: i32,
}

#[derive(Debug, Clone)]
pub struct SingleBattery {
    pub index: usize,
    pub percent: u32,
    pub voltage_mv: u32,
    pub designed_mwh: u32,
    pub full_charged_mwh: u32,
    pub cycle_count: u32,
    pub rate_mw: i32,
    pub charging: bool,
    pub discharging: bool,
    pub ac_online: bool,
}

impl SingleBattery {
    pub fn health_pct(&self) -> Option<u32> {
        if self.designed_mwh > 0 && self.full_charged_mwh > 0 {
            Some(((self.full_charged_mwh as u64 * 100) / self.designed_mwh as u64).min(100) as u32)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BatterySnapshot {
    pub ac_online: bool,
    pub total_percent: u32,
    pub batteries: Vec<SingleBattery>,
    /// Tablet clipboard battery (lowest voltage ~7.5-8.8V on Surface Book 3)
    pub tablet_battery: Option<SingleBattery>,
    /// Keyboard base battery (higher voltage ~11.4-13.2V on Surface Book 3)
    pub base_battery: Option<SingleBattery>,
}

pub fn read_batteries() -> BatterySnapshot {
    let mut snap = BatterySnapshot::default();

    unsafe {
        let mut sps: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut sps) != 0 {
            snap.ac_online = sps.ACLineStatus == 1;
            if sps.BatteryLifePercent <= 100 {
                snap.total_percent = sps.BatteryLifePercent as u32;
            }
        }

        let hdev = SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_BATTERY,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if hdev == INVALID_HANDLE_VALUE as isize || hdev == 0 {
            return snap;
        }

        let mut idx: u32 = 0;
        loop {
            let mut if_data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            if_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(
                hdev,
                std::ptr::null(),
                &GUID_DEVINTERFACE_BATTERY,
                idx,
                &mut if_data,
            ) == 0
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
            // On x64 Windows, SP_DEVICE_INTERFACE_DETAIL_DATA_W.cbSize is 8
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
            let hbat = CreateFileW(
                path_ptr,
                0x8000_0000 | 0x4000_0000, // GENERIC_READ | GENERIC_WRITE
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if hbat == INVALID_HANDLE_VALUE || hbat.is_null() {
                continue;
            }

            if let Some(b) = query_single_battery(hbat, snap.batteries.len()) {
                snap.batteries.push(b);
            }
            CloseHandle(hbat);
        }

        SetupDiDestroyDeviceInfoList(hdev);
    }

    // Identify tablet (2-cell ~7.5-8.8V) vs base (3-cell ~11.4-13.2V)
    if snap.batteries.len() >= 2 {
        let mut sorted = snap.batteries.clone();
        sorted.sort_by_key(|b| {
            if b.voltage_mv == 0 {
                u32::MAX
            } else {
                b.voltage_mv
            }
        });
        snap.tablet_battery = Some(sorted[0].clone());
        snap.base_battery = Some(sorted[sorted.len() - 1].clone());
    } else if snap.batteries.len() == 1 {
        snap.tablet_battery = Some(snap.batteries[0].clone());
    }

    if snap.total_percent == 0 && !snap.batteries.is_empty() {
        let sum: u32 = snap.batteries.iter().map(|b| b.percent).sum();
        snap.total_percent = sum / (snap.batteries.len() as u32);
    }

    snap
}

unsafe fn query_single_battery(
    hbat: windows_sys::Win32::Foundation::HANDLE,
    index: usize,
) -> Option<SingleBattery> {
    let wait_timeout: u32 = 0;
    let mut tag: u32 = 0;
    let mut returned: u32 = 0;

    let ok_tag = DeviceIoControl(
        hbat,
        IOCTL_BATTERY_QUERY_TAG,
        &wait_timeout as *const _ as *const c_void,
        std::mem::size_of::<u32>() as u32,
        &mut tag as *mut _ as *mut c_void,
        std::mem::size_of::<u32>() as u32,
        &mut returned,
        std::ptr::null_mut(),
    );
    if ok_tag == 0 || tag == 0 {
        return None;
    }

    let bqi = BatteryQueryInformation {
        battery_tag: tag,
        information_level: 0, // BatteryInformation
        at_rate: 0,
    };
    let mut info: BatteryInformation = std::mem::zeroed();
    let ok_info = DeviceIoControl(
        hbat,
        IOCTL_BATTERY_QUERY_INFORMATION,
        &bqi as *const _ as *const c_void,
        std::mem::size_of::<BatteryQueryInformation>() as u32,
        &mut info as *mut _ as *mut c_void,
        std::mem::size_of::<BatteryInformation>() as u32,
        &mut returned,
        std::ptr::null_mut(),
    );
    if ok_info == 0 {
        return None;
    }

    let bws = BatteryWaitStatus {
        battery_tag: tag,
        timeout: 0,
        power_state: 0,
        low_capacity: 0,
        high_capacity: 0,
    };
    let mut st: BatteryStatus = std::mem::zeroed();
    let ok_st = DeviceIoControl(
        hbat,
        IOCTL_BATTERY_QUERY_STATUS,
        &bws as *const _ as *const c_void,
        std::mem::size_of::<BatteryWaitStatus>() as u32,
        &mut st as *mut _ as *mut c_void,
        std::mem::size_of::<BatteryStatus>() as u32,
        &mut returned,
        std::ptr::null_mut(),
    );
    if ok_st == 0 {
        return None;
    }

    let denom = if info.full_charged_capacity > 0 {
        info.full_charged_capacity
    } else {
        info.designed_capacity
    };
    let percent = if denom > 0 && st.capacity != u32::MAX {
        ((st.capacity as u64 * 100 + (denom as u64 / 2)) / denom as u64).min(100) as u32
    } else {
        0
    };

    Some(SingleBattery {
        index,
        percent,
        voltage_mv: if st.voltage == u32::MAX { 0 } else { st.voltage },
        designed_mwh: info.designed_capacity,
        full_charged_mwh: info.full_charged_capacity,
        cycle_count: info.cycle_count,
        rate_mw: if st.rate == i32::MIN { 0 } else { st.rate },
        charging: (st.power_state & BATTERY_CHARGING) != 0,
        discharging: (st.power_state & BATTERY_DISCHARGING) != 0,
        ac_online: (st.power_state & BATTERY_POWER_ONLINE) != 0,
    })
}
