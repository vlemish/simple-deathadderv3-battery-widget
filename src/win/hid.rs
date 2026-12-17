//! Razer HID access on Windows: feature reports on the mouse's MI_00 interface.

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetFeature, HidD_GetHidGuid, HidD_GetProductString, HidD_SetFeature};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::core::{HSTRING, PCWSTR};

use crate::common::protocol::{Hid, REPORT_LEN, Report};

const RAZER_VENDOR: &str = "vid_1532";

pub struct Device(HANDLE);

impl Hid for Device {
    fn candidates() -> Vec<String> {
        let mut paths: Vec<String> =
            interface_paths().into_iter().filter(|path| path.to_lowercase().contains(RAZER_VENDOR)).collect();
        paths.sort_by_key(|path| !is_control_interface(path));
        paths
    }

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

    fn set_feature(&self, report: &Report) -> bool {
        unsafe { HidD_SetFeature(self.0, report.as_ptr().cast(), REPORT_LEN as u32) != 0 }
    }

    fn get_feature(&self, report: &mut Report) -> bool {
        unsafe { HidD_GetFeature(self.0, report.as_mut_ptr().cast(), REPORT_LEN as u32) != 0 }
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
