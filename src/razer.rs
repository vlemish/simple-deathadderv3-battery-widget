//! Razer HID protocol: 90-byte feature reports on the mouse's MI_00 interface (same protocol as OpenRazer).

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetFeature, HidD_GetHidGuid, HidD_GetProductString, HidD_SetFeature};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::core::{HSTRING, PCWSTR};

const RAZER_VENDOR: &str = "vid_1532";
/// Report ID byte followed by the 90-byte Razer report.
const REPORT_LEN: usize = 91;
/// 0x1F is used by the DeathAdder V3 Pro and other current wireless mice; the rest cover older devices.
const TRANSACTION_IDS: [u8; 3] = [0x1F, 0x3F, 0xFF];

const CLASS_POWER: u8 = 0x07;
const CMD_BATTERY_LEVEL: u8 = 0x80;
const CMD_CHARGING_STATUS: u8 = 0x84;

const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATUS_TIMEOUT: u8 = 0x04;

pub const FALLBACK_NAME: &str = "Razer mouse";

pub struct Reading {
    pub percent: u8,
    pub charging: bool,
}

pub enum ReadError {
    NotFound,
    /// The receiver answered but the mouse did not: it is asleep or switched off.
    Asleep,
}

pub struct Mouse {
    path: String,
    transaction_id: u8,
    pub name: String,
}

impl Mouse {
    pub fn find() -> Option<Mouse> {
        let mut paths: Vec<String> = interface_paths()
            .into_iter()
            .filter(|path| path.to_lowercase().contains(RAZER_VENDOR))
            .collect();
        paths.sort_by_key(|path| !is_control_interface(path));

        for path in paths {
            let Some(device) = Device::open(&path) else { continue };
            for transaction_id in TRANSACTION_IDS {
                let answered = match device.query(transaction_id, CMD_BATTERY_LEVEL) {
                    Ok(_) => true,
                    Err(error) => matches!(error, ReadError::Asleep),
                };
                if answered {
                    let name = device.product_name().unwrap_or_else(|| FALLBACK_NAME.to_string());
                    return Some(Mouse { path, transaction_id, name });
                }
            }
        }
        None
    }

    pub fn read(&self) -> Result<Reading, ReadError> {
        let device = Device::open(&self.path).ok_or(ReadError::NotFound)?;
        let level = device.query(self.transaction_id, CMD_BATTERY_LEVEL)?;
        let charging = device.query(self.transaction_id, CMD_CHARGING_STATUS).is_ok_and(|flag| flag == 1);
        let percent = ((u32::from(level) * 100 + 127) / 255) as u8;
        Ok(Reading { percent, charging })
    }
}

fn is_control_interface(path: &str) -> bool {
    let path = path.to_lowercase();
    path.contains("mi_00") && !path.contains("&col")
}

fn interface_paths() -> Vec<String> {
    let guid = unsafe { HidD_GetHidGuid() };
    // The list can grow between the size query and the read; retry in that case.
    for _ in 0..3 {
        let mut len = 0u32;
        let result =
            unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &guid, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
        if result != CR_SUCCESS {
            return Vec::new();
        }
        let mut buffer = vec![0u16; len as usize];
        let result =
            unsafe { CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut buffer, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
        if result == CR_SUCCESS {
            return buffer.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
        }
    }
    Vec::new()
}

struct Device(HANDLE);

impl Device {
    fn open(path: &str) -> Option<Device> {
        // Windows holds mouse collections exclusively; zero access rights still allow feature reports.
        let handle = unsafe {
            CreateFileW(
                &HSTRING::from(path),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        handle.ok().map(Device)
    }

    fn query(&self, transaction_id: u8, command: u8) -> Result<u8, ReadError> {
        let mut request = [0u8; REPORT_LEN];
        request[2] = transaction_id;
        request[6] = 0x02; // argument count
        request[7] = CLASS_POWER;
        request[8] = command;
        request[89] = request[3..89].iter().fold(0, |checksum, byte| checksum ^ byte);

        if unsafe { HidD_SetFeature(self.0, request.as_ptr().cast(), REPORT_LEN as u32) } == 0 {
            return Err(ReadError::NotFound);
        }

        for attempt in 0..10 {
            sleep(Duration::from_millis(if attempt == 0 { 50 } else { 25 }));
            let mut response = [0u8; REPORT_LEN];
            if unsafe { HidD_GetFeature(self.0, response.as_mut_ptr().cast(), REPORT_LEN as u32) } == 0 {
                return Err(ReadError::NotFound);
            }
            if response[1] == STATUS_BUSY {
                continue;
            }
            if response[2] != transaction_id || response[7] != CLASS_POWER || response[8] != command {
                return Err(ReadError::NotFound);
            }
            return match response[1] {
                STATUS_OK => Ok(response[10]),
                STATUS_TIMEOUT => Err(ReadError::Asleep),
                _ => Err(ReadError::NotFound),
            };
        }
        Err(ReadError::Asleep)
    }

    fn product_name(&self) -> Option<String> {
        let mut buffer = [0u16; 127];
        let size = (buffer.len() * 2) as u32;
        if unsafe { HidD_GetProductString(self.0, buffer.as_mut_ptr().cast(), size) } == 0 {
            return None;
        }
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        let name = String::from_utf16_lossy(&buffer[..len]).trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
