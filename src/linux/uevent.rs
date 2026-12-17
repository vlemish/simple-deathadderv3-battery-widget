//! Kernel device events (no root needed), used like WM_DEVICECHANGE on Windows.

use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

pub struct DeviceEvents(OwnedFd);

impl DeviceEvents {
    pub fn open() -> io::Result<DeviceEvents> {
        unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                libc::NETLINK_KOBJECT_UEVENT,
            );
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let socket = OwnedFd::from_raw_fd(fd);
            let mut address: libc::sockaddr_nl = mem::zeroed();
            address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            // Group 1: events straight from the kernel.
            address.nl_groups = 1;
            let bound = libc::bind(fd, (&raw const address).cast(), mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t);
            if bound < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(DeviceEvents(socket))
        }
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    /// Reads all pending events; true if any was about a hidraw device.
    pub fn drain(&self) -> bool {
        let mut buffer = [0u8; 8192];
        let mut hidraw = false;
        loop {
            let len = unsafe { libc::recv(self.fd(), buffer.as_mut_ptr().cast(), buffer.len(), 0) };
            if len <= 0 {
                return hidraw;
            }
            hidraw |= is_hidraw_event(&buffer[..len as usize]);
        }
    }
}

/// An event is "action@devpath" followed by NUL-separated KEY=value fields.
fn is_hidraw_event(event: &[u8]) -> bool {
    event.split(|&byte| byte == 0).any(|field| field == b"SUBSYSTEM=hidraw")
}

#[cfg(test)]
mod tests {
    use super::is_hidraw_event;

    #[test]
    fn detects_hidraw_subsystem() {
        assert!(is_hidraw_event(b"add@/devices/x/hidraw/hidraw3\0ACTION=add\0SUBSYSTEM=hidraw\0DEVNAME=hidraw3\0"));
        assert!(!is_hidraw_event(b"add@/devices/x/input/input9\0ACTION=add\0SUBSYSTEM=input\0"));
    }
}
