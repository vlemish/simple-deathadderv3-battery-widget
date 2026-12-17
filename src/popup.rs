//! Flyout panel shown above the tray when the icon is clicked. Closes when it loses focus or on Esc.
//! It keeps its own copy of the content, so it never touches the app state while painting.

use std::cell::{Cell, RefCell};
use std::mem;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BLENDFUNCTION, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FW_SEMIBOLD,
    FillRect, GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, HWND_TOPMOST, IDC_ARROW, LoadCursorW, RegisterClassW,
    SW_HIDE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, ShowWindow, WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

use crate::graphics::{self, Gauge, Pixels};
use crate::icon;
use crate::theme::{Palette, colorref};

const CLASS_NAME: PCWSTR = w!("RazerBatteryTrayPopup");

// Layout in device-independent pixels.
const WIDTH: f32 = 264.0;
const PADDING: f32 = 12.0;
const ICON_SIZE: f32 = 32.0;
const ICON_GAP: f32 = 10.0;
const TITLE_HEIGHT: f32 = 18.0;
const ROW_GAP: f32 = 8.0;
const ROW_HEIGHT: f32 = 18.0;
const HEIGHT: f32 = PADDING + ICON_SIZE + ROW_GAP + ROW_HEIGHT + PADDING;
const BAR_HEIGHT: f32 = 4.0;
const PERCENT_WIDTH: f32 = 40.0;
const TITLE_FONT: f32 = 13.0;
const DETAIL_FONT: f32 = 12.0;
const PERCENT_FONT: f32 = 14.0;
/// Distance from the taskbar and the screen edges.
const SCREEN_MARGIN: f32 = 12.0;

/// A click on the tray icon first closes the open popup; do not reopen it on the same click.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

pub struct Content {
    pub gauge: Gauge,
    pub name: String,
    pub detail: String,
    pub percent: String,
}

thread_local! {
    static WINDOW: Cell<HWND> = Cell::new(HWND::default());
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    static HIDDEN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static CONTENT: RefCell<Option<Content>> = const { RefCell::new(None) };
}

pub fn create(instance: HINSTANCE) -> Result<()> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS_NAME,
            w!("Mouse battery"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            mem::size_of_val(&corners) as u32,
        );
        WINDOW.set(hwnd);
    }
    Ok(())
}

pub fn just_closed() -> bool {
    HIDDEN_AT.get().is_some_and(|hidden_at| hidden_at.elapsed() < REOPEN_GUARD)
}

/// `anchor` is the tray icon's screen rectangle.
pub fn show(content: Content, anchor: RECT) {
    let hwnd = WINDOW.get();
    CONTENT.with(|cell| *cell.borrow_mut() = Some(content));
    unsafe {
        let dark = BOOL::from(Palette::current().dark);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), mem::size_of::<BOOL>() as u32);
        let (scale, position) = placement(anchor);
        SCALE.set(scale);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            position.left,
            position.top,
            position.right - position.left,
            position.bottom - position.top,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Repaints with new content if the popup is open.
pub fn update(content: Content) {
    CONTENT.with(|cell| *cell.borrow_mut() = Some(content));
    unsafe {
        let _ = InvalidateRect(Some(WINDOW.get()), None, false);
    }
}

/// Size and position: centered on the icon, on the taskbar's inner side, inside the work area.
fn placement(anchor: RECT) -> (f32, RECT) {
    let center = POINT { x: (anchor.left + anchor.right) / 2, y: (anchor.top + anchor.bottom) / 2 };
    unsafe {
        let monitor = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let mut info = MONITORINFO { cbSize: mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);

        let scale = dpi as f32 / 96.0;
        let scaled = |value: f32| (value * scale).round() as i32;
        let (width, height, margin) = (scaled(WIDTH), scaled(HEIGHT), scaled(SCREEN_MARGIN));
        let (screen, work) = (info.rcMonitor, info.rcWork);
        let fit = |value: i32, low: i32, high: i32| value.min(high).max(low);
        let centered_x = fit(center.x - width / 2, work.left + margin, work.right - margin - width);
        let centered_y = fit(center.y - height / 2, work.top + margin, work.bottom - margin - height);

        // The taskbar is on the screen edge nearest to the icon. Using the icon rather than the work area
        // also handles an auto-hidden taskbar and icons in the overflow flyout.
        let (left, top) = match nearest_edge(anchor, screen) {
            Edge::Bottom => (centered_x, work.bottom.min(anchor.top) - margin - height),
            Edge::Top => (centered_x, work.top.max(anchor.bottom) + margin),
            Edge::Left => (work.left.max(anchor.right) + margin, centered_y),
            Edge::Right => (work.right.min(anchor.left) - margin - width, centered_y),
        };
        (scale, RECT { left, top, right: left + width, bottom: top + height })
    }
}

enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

fn nearest_edge(anchor: RECT, screen: RECT) -> Edge {
    let distances = [
        (screen.bottom - anchor.bottom, Edge::Bottom),
        (anchor.top - screen.top, Edge::Top),
        (anchor.left - screen.left, Edge::Left),
        (screen.right - anchor.right, Edge::Right),
    ];
    distances.into_iter().min_by_key(|(distance, _)| *distance).map_or(Edge::Bottom, |(_, edge)| edge)
}

fn hide(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    HIDDEN_AT.set(Some(Instant::now()));
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_ACTIVATE if wparam.0 & 0xFFFF == 0 => {
            hide(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => {
            hide(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            unsafe { paint(hwnd) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let (width, height) = (client.right, client.bottom);

        // Draw off-screen first to avoid flicker.
        let buffer_dc = CreateCompatibleDC(Some(dc));
        let buffer = CreateCompatibleBitmap(dc, width, height);
        let previous = SelectObject(buffer_dc, buffer.into());
        CONTENT.with(|cell| {
            if let Some(content) = cell.borrow().as_ref() {
                draw(buffer_dc, width, height, SCALE.get(), content);
            }
        });
        let _ = BitBlt(dc, 0, 0, width, height, Some(buffer_dc), 0, 0, SRCCOPY);

        SelectObject(buffer_dc, previous);
        let _ = DeleteObject(buffer.into());
        let _ = DeleteDC(buffer_dc);
        let _ = EndPaint(hwnd, &paint);
    }
}

unsafe fn draw(dc: HDC, width: i32, height: i32, scale: f32, content: &Content) {
    let palette = Palette::current();
    let scaled = |value: f32| (value * scale).round() as i32;
    let padding = scaled(PADDING);
    unsafe {
        let background = CreateSolidBrush(colorref(palette.panel));
        FillRect(dc, &RECT { left: 0, top: 0, right: width, bottom: height }, background);
        let _ = DeleteObject(background.into());
        SetBkMode(dc, TRANSPARENT);

        let icon_size = scaled(ICON_SIZE);
        blend(dc, padding, padding, &graphics::mouse_gauge(icon_size, &content.gauge));

        let text_left = padding + icon_size + scaled(ICON_GAP);
        let title = RECT { left: text_left, top: padding - scaled(1.0), right: width - padding, bottom: padding + scaled(TITLE_HEIGHT) };
        let detail = RECT { left: text_left, top: title.bottom, right: width - padding, bottom: padding + icon_size };
        let ellipsis = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        text(dc, &content.name, scaled(TITLE_FONT), true, w!("Segoe UI Variable Text"), palette.foreground, title, ellipsis);
        text(dc, &content.detail, scaled(DETAIL_FONT), false, w!("Segoe UI Variable Text"), palette.secondary, detail, ellipsis);

        let row_top = padding + icon_size + scaled(ROW_GAP);
        let row_bottom = row_top + scaled(ROW_HEIGHT);
        let percent_width = scaled(PERCENT_WIDTH);
        let bar_height = scaled(BAR_HEIGHT).max(2);
        let bar_width = width - 2 * padding - percent_width - scaled(8.0);
        let bar = graphics::bar(bar_width, bar_height, content.gauge.level, palette.track, content.gauge.fill);
        blend(dc, padding, row_top + (row_bottom - row_top - bar_height) / 2, &bar);
        let percent = RECT { left: width - padding - percent_width, top: row_top, right: width - padding, bottom: row_bottom };
        text(dc, &content.percent, scaled(PERCENT_FONT), true, w!("Segoe UI Variable Text"), palette.foreground, percent, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn text(dc: HDC, value: &str, size: i32, semibold: bool, face: PCWSTR, color: u32, mut area: RECT, format: DRAW_TEXT_FORMAT) {
    let weight = if semibold { FW_SEMIBOLD.0 } else { FW_NORMAL.0 } as i32;
    let mut value: Vec<u16> = value.encode_utf16().collect();
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            face,
        );
        let previous = SelectObject(dc, font.into());
        SetTextColor(dc, colorref(color));
        DrawTextW(dc, &mut value, &mut area, format | DT_NOPREFIX);
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
    }
}

/// Draws pixels with alpha onto `dc`.
unsafe fn blend(dc: HDC, x: i32, y: i32, pixels: &Pixels) {
    let Ok((bitmap, bits)) = icon::create_dib(Some(dc), pixels.width, pixels.height) else { return };
    // AlphaBlend expects premultiplied alpha.
    for (target, &pixel) in bits.iter_mut().zip(&pixels.data) {
        let alpha = pixel >> 24;
        let premultiply = |shift: u32| ((pixel >> shift) & 0xFF) * alpha / 255 << shift;
        *target = (alpha << 24) | premultiply(16) | premultiply(8) | premultiply(0);
    }
    unsafe {
        let source = CreateCompatibleDC(Some(dc));
        let previous = SelectObject(source, bitmap.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = AlphaBlend(dc, x, y, pixels.width, pixels.height, source, 0, 0, pixels.width, pixels.height, blend);
        SelectObject(source, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(source);
    }
}
