//! Single instance, start on login, local time, and timers.

use std::fs::{self, File};
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::time::Duration;

const APP_ID: &str = "razer-battery-tray";

/// Holds a lock for the lifetime of the process; `None` if another instance has it.
pub fn single_instance() -> Option<File> {
    let directory = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    let uid = unsafe { libc::getuid() };
    let file = File::create(format!("{directory}/{APP_ID}-{uid}.lock")).ok()?;
    let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    locked.then_some(file)
}

fn autostart_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config.join("autostart").join(format!("{APP_ID}.desktop")))
}

pub fn autostart_enabled() -> bool {
    autostart_file().is_some_and(|file| file.exists())
}

pub fn set_autostart(enabled: bool) {
    let Some(file) = autostart_file() else { return };
    if !enabled {
        let _ = fs::remove_file(file);
        return;
    }
    let Ok(executable) = std::env::current_exe() else { return };
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Razer Battery Tray\nComment=Battery level of a wireless Razer mouse\n\
         Exec=\"{}\"\nIcon=input-mouse\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        executable.display()
    );
    if let Some(directory) = file.parent() {
        let _ = fs::create_dir_all(directory);
    }
    let _ = fs::write(file, entry);
}

unsafe extern "C" {
    fn tzset();
}

pub fn local_time() -> String {
    unsafe {
        // Picks up a time zone change since the last call.
        tzset();
        let now = libc::time(std::ptr::null_mut());
        let mut time: libc::tm = mem::zeroed();
        libc::localtime_r(&now, &mut time);
        format!("{:02}:{:02}", time.tm_hour, time.tm_min)
    }
}

/// A timer on CLOCK_BOOTTIME, which keeps counting during suspend, so an overdue poll runs right after resume.
pub struct Timer(OwnedFd);

impl Timer {
    pub fn new() -> io::Result<Timer> {
        let fd = unsafe { libc::timerfd_create(libc::CLOCK_BOOTTIME, libc::TFD_NONBLOCK | libc::TFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Timer(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    /// Fires after `delay`, then every `interval` if given. Re-arming restarts the delay.
    pub fn start(&self, delay: Duration, interval: Option<Duration>) {
        let timespec = |duration: Duration| libc::timespec {
            tv_sec: duration.as_secs() as _,
            tv_nsec: libc::c_long::from(duration.subsec_nanos() as i32),
        };
        let spec = libc::itimerspec { it_value: timespec(delay), it_interval: timespec(interval.unwrap_or_default()) };
        unsafe {
            libc::timerfd_settime(self.fd(), 0, &spec, std::ptr::null_mut());
        }
    }

    /// Clears the expiration; true if the timer had fired.
    pub fn fired(&self) -> bool {
        let mut expirations = 0u64;
        let len = unsafe { libc::read(self.fd(), (&raw mut expirations).cast(), mem::size_of::<u64>()) };
        len == mem::size_of::<u64>() as isize
    }
}
