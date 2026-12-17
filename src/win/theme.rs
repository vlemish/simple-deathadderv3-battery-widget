//! Palette that follows the Windows taskbar theme.

use windows::Win32::Foundation::COLORREF;

use super::settings;
use crate::common::palette::Palette;

pub fn current() -> Palette {
    Palette::new(!settings::taskbar_is_light())
}

pub fn colorref(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF))
}
