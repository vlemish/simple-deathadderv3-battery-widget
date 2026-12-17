//! Colors (0xRRGGBB) that match the Windows 11 taskbar and flyouts.

use windows::Win32::Foundation::COLORREF;

use crate::settings;

pub struct Palette {
    pub dark: bool,
    pub foreground: u32,
    pub secondary: u32,
    /// Asleep, disconnected, or unknown.
    pub muted: u32,
    pub low: u32,
    pub charging: u32,
    pub panel: u32,
    pub track: u32,
}

const DARK: Palette = Palette {
    dark: true,
    foreground: 0xFFFFFF,
    secondary: 0xC5C5C5,
    muted: 0x9E9E9E,
    low: 0xFF6B6B,
    charging: 0x6CCB5F,
    panel: 0x2C2C2C,
    track: 0x4D4D4D,
};

const LIGHT: Palette = Palette {
    dark: false,
    foreground: 0x1C1C1C,
    secondary: 0x5D5D5D,
    muted: 0x7A7A7A,
    low: 0xC42B1C,
    charging: 0x0F7B0F,
    panel: 0xF3F3F3,
    track: 0xD1D1D1,
};

impl Palette {
    pub fn current() -> Palette {
        if settings::taskbar_is_light() { LIGHT } else { DARK }
    }
}

pub fn colorref(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF))
}
