#![cfg_attr(windows, windows_subsystem = "windows")]

mod common;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    win::run()
}

#[cfg(target_os = "linux")]
fn main() {
    linux::run();
}
