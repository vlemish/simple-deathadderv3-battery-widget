//! Converts rendered pixels into a tray icon.

use std::{mem, ptr, slice};

use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP, HDC};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};
use windows::core::Result;

use crate::common::graphics::Pixels;

/// The result must be freed with `DestroyIcon`.
pub fn from_pixels(pixels: &Pixels) -> Result<HICON> {
    let (width, height) = (pixels.width, pixels.height);
    let (color, bits) = create_dib(None, width, height)?;
    bits.copy_from_slice(&pixels.data);

    // Ignored for 32-bit icons with alpha, but CreateIconIndirect requires a mask.
    let mask_row_bytes = ((width + 15) / 16 * 2) as usize;
    let mask_bits = vec![0u8; mask_row_bytes * height as usize];
    unsafe {
        let mask = CreateBitmap(width, height, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Top-down 32-bit bitmap and its pixel memory, which lives as long as the bitmap.
pub fn create_dib<'a>(dc: Option<HDC>, width: i32, height: i32) -> Result<(HBITMAP, &'a mut [u32])> {
    let header = BITMAPINFOHEADER {
        biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits = ptr::null_mut();
    unsafe {
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        Ok((bitmap, slice::from_raw_parts_mut(bits.cast::<u32>(), (width * height) as usize)))
    }
}
