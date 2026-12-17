//! Razer HID access on Linux: feature reports through /dev/hidrawN ioctls.

use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::common::protocol::{Hid, REPORT_LEN, Report};

const RAZER_VENDOR: &str = "00001532";
const SYSFS_HIDRAW: &str = "/sys/class/hidraw";

// _IOC(_IOC_READ | _IOC_WRITE, 'H', nr, REPORT_LEN) from linux/hidraw.h.
const fn feature_ioctl(nr: u64) -> u64 {
    (3 << 30) | ((REPORT_LEN as u64) << 16) | ((b'H' as u64) << 8) | nr
}
const HIDIOCSFEATURE: u64 = feature_ioctl(0x06);
const HIDIOCGFEATURE: u64 = feature_ioctl(0x07);

static PERMISSION_HINT_SHOWN: AtomicBool = AtomicBool::new(false);

pub struct Device {
    file: File,
    /// The hidrawN name, to find the USB device in sysfs.
    node: String,
}

impl Hid for Device {
    fn candidates() -> Vec<String> {
        let Ok(entries) = fs::read_dir(SYSFS_HIDRAW) else { return Vec::new() };
        let mut nodes: Vec<(bool, String)> = entries
            .filter_map(|entry| {
                let node = entry.ok()?.file_name().into_string().ok()?;
                let uevent = fs::read_to_string(Path::new(SYSFS_HIDRAW).join(&node).join("device/uevent")).ok()?;
                let (vendor, interface) = parse_uevent(&uevent)?;
                (vendor == RAZER_VENDOR).then(|| (interface != 0, format!("/dev/{node}")))
            })
            .collect();
        // Interface 0 is the control interface; Linux has one node per interface, so no collections to skip.
        nodes.sort();
        nodes.into_iter().map(|(_, path)| path).collect()
    }

    fn open(path: &str) -> Option<Device> {
        match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => Some(Device { file, node: path.trim_start_matches("/dev/").to_string() }),
            Err(error) => {
                if error.kind() == ErrorKind::PermissionDenied && !PERMISSION_HINT_SHOWN.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "razer-battery-tray: no permission to open {path}. Install the udev rule \
                         70-razer-battery-tray.rules (included in the .rpm), then replug the receiver."
                    );
                }
                None
            }
        }
    }

    fn set_feature(&self, report: &Report) -> bool {
        let mut buffer = *report;
        unsafe { libc::ioctl(self.file.as_raw_fd(), HIDIOCSFEATURE as _, buffer.as_mut_ptr()) >= 0 }
    }

    fn get_feature(&self, report: &mut Report) -> bool {
        unsafe { libc::ioctl(self.file.as_raw_fd(), HIDIOCGFEATURE as _, report.as_mut_ptr()) >= 0 }
    }

    /// The USB product string, as on Windows. The hidraw device's grandparent is the USB device.
    fn product_name(&self) -> Option<String> {
        let hid_device: PathBuf = fs::canonicalize(Path::new(SYSFS_HIDRAW).join(&self.node).join("device")).ok()?;
        let name = fs::read_to_string(hid_device.parent()?.parent()?.join("product")).ok()?;
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

/// Vendor ID (8 hex digits) and USB interface number from a HID device's uevent file.
fn parse_uevent(uevent: &str) -> Option<(&str, u32)> {
    let field = |key: &str| uevent.lines().find_map(|line| line.strip_prefix(key));
    // HID_ID=0003:00001532:000000C3 (bus:vendor:product)
    let vendor = field("HID_ID=")?.split(':').nth(1)?;
    // HID_PHYS=usb-0000:00:14.0-3/input0
    let interface = field("HID_PHYS=")?.rsplit_once("/input")?.1.parse().ok()?;
    Some((vendor, interface))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_kernel_headers() {
        assert_eq!(HIDIOCSFEATURE, 0xC05B_4806);
        assert_eq!(HIDIOCGFEATURE, 0xC05B_4807);
    }

    #[test]
    fn parses_vendor_and_interface() {
        let uevent = "DRIVER=hid-generic\nHID_ID=0003:00001532:000000C3\nHID_NAME=Razer DeathAdder V3 Pro\n\
                      HID_PHYS=usb-0000:00:14.0-3/input0\nMODALIAS=hid:b0003g0001v00001532p000000C3\n";
        assert_eq!(parse_uevent(uevent), Some(("00001532", 0)));
        assert_eq!(parse_uevent("HID_ID=0003:00001532:000000C3\nHID_PHYS=usb-0000:00:14.0-3/input2\n"), Some(("00001532", 2)));
        assert_eq!(parse_uevent("HID_ID=0003:00001532:000000C3\n"), None);
    }
}
