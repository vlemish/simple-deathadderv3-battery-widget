#![windows_subsystem = "windows"]

mod graphics;
mod icon;
mod popup;
mod razer;
mod settings;
mod theme;

use std::cell::RefCell;
use std::mem;
use std::sync::atomic::{AtomicU32, Ordering};

use graphics::Gauge;
use popup::Content;
use razer::{FALLBACK_NAME, Mouse, ReadError, Reading};
use theme::Palette;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HICON, KillTimer, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, SetTimer, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_DESTROY, WM_DEVICECHANGE,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

const CLASS_NAME: PCWSTR = w!("RazerBatteryTray");
const WM_TRAY: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;

const TIMER_POLL: usize = 1;
const TIMER_DEVICE_CHANGE: usize = 2;
/// Battery level changes slowly; clicking the icon reads it on demand.
const POLL_INTERVAL_MS: u32 = 20 * 60 * 1000;
/// Device-change messages come in bursts; refresh once they settle.
const DEVICE_CHANGE_DELAY_MS: u32 = 2_000;
const DBT_DEVNODES_CHANGED: usize = 0x0007;

const MENU_REFRESH: usize = 1;
const MENU_AUTOSTART: usize = 2;
const MENU_EXIT: usize = 3;

const LOW_BATTERY_PERCENT: u8 = 20;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

#[derive(PartialEq)]
enum Status {
    Connected,
    Asleep,
    NotFound,
}

struct App {
    hwnd: HWND,
    mouse: Option<Mouse>,
    reading: Option<Reading>,
    /// Local time of the last successful reading, as "HH:MM".
    read_at: String,
    status: Status,
    icon: HICON,
}

impl App {
    fn refresh(&mut self) {
        let mut result = self.read();
        // The receiver may have been re-plugged under a new device path.
        if matches!(result, Err(ReadError::NotFound)) && self.mouse.take().is_some() {
            result = self.read();
        }
        match result {
            Ok(reading) => {
                self.reading = Some(reading);
                self.read_at = local_time();
                self.status = Status::Connected;
            }
            Err(ReadError::Asleep) => self.status = Status::Asleep,
            Err(ReadError::NotFound) => {
                self.mouse = None;
                self.status = Status::NotFound;
            }
        }
        self.redraw();
    }

    fn read(&mut self) -> Result<Reading, ReadError> {
        if self.mouse.is_none() {
            self.mouse = Mouse::find();
        }
        self.mouse.as_ref().ok_or(ReadError::NotFound)?.read()
    }

    fn redraw(&mut self) {
        self.update_tray(NIM_MODIFY);
        popup::update(self.popup_content());
    }

    fn update_tray(&mut self, message: NOTIFY_ICON_MESSAGE) {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        if let Ok(icon) = icon::from_pixels(&graphics::mouse_gauge(size, &self.gauge())) {
            let previous = mem::replace(&mut self.icon, icon);
            if !previous.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(previous);
                }
            }
        }

        let mut data = self.notify_data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = self.icon;
        let tip: Vec<u16> = self.tooltip().encode_utf16().take(data.szTip.len() - 1).collect();
        data.szTip[..tip.len()].copy_from_slice(&tip);
        unsafe {
            let _ = Shell_NotifyIconW(message, &data);
        }
    }

    fn remove_tray(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.notify_data());
        }
    }

    /// Screen rectangle of the tray icon, or the cursor position if the shell cannot tell.
    fn icon_rect(&self) -> RECT {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            ..Default::default()
        };
        unsafe { Shell_NotifyIconGetRect(&identifier) }.unwrap_or_else(|_| {
            let mut cursor = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cursor);
            }
            RECT { left: cursor.x, top: cursor.y, right: cursor.x, bottom: cursor.y }
        })
    }

    fn notify_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            ..Default::default()
        }
    }

    fn gauge(&self) -> Gauge {
        let palette = Palette::current();
        let stale = self.status != Status::Connected;
        let charging = !stale && self.reading.as_ref().is_some_and(|reading| reading.charging);
        let fill = match &self.reading {
            _ if stale => palette.muted,
            _ if charging => palette.charging,
            Some(reading) if reading.percent <= LOW_BATTERY_PERCENT => palette.low,
            _ => palette.foreground,
        };
        Gauge {
            level: self.reading.as_ref().map(|reading| reading.percent),
            charging,
            outline: if stale { palette.muted } else { palette.foreground },
            fill,
        }
    }

    fn name(&self) -> &str {
        self.mouse.as_ref().map_or(FALLBACK_NAME, |mouse| mouse.name.as_str())
    }

    fn tooltip(&self) -> String {
        let name = self.name();
        match &self.reading {
            Some(reading) => format!("{name}\n{}%, {}", reading.percent, self.detail().to_lowercase()),
            None => format!("{name}\n{}", self.detail()),
        }
    }

    fn detail(&self) -> String {
        let read_at = &self.read_at;
        match (&self.status, &self.reading) {
            (Status::Connected, Some(reading)) if reading.charging => format!("Charging, updated {read_at}"),
            (Status::Connected, _) => format!("On battery, updated {read_at}"),
            (Status::Asleep, Some(_)) => format!("Mouse asleep, last read {read_at}"),
            (Status::Asleep, None) => "Mouse asleep".to_string(),
            (Status::NotFound, Some(_)) => format!("Not connected, last read {read_at}"),
            (Status::NotFound, None) => "Receiver not found".to_string(),
        }
    }

    fn popup_content(&self) -> Content {
        Content {
            gauge: self.gauge(),
            name: self.name().to_string(),
            detail: self.detail(),
            percent: self.reading.as_ref().map_or("–".to_string(), |reading| format!("{}%", reading.percent)),
        }
    }
}

/// Skips the action if the app is not created yet or is already in use further up the stack.
fn with_app<R>(action: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(action))
}

fn local_time() -> String {
    let time = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", time.wHour, time.wMinute)
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let _single_instance = CreateMutexW(None, false, w!(r"Local\RazerBatteryTray"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }

        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&class);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        // A hidden top-level window (not message-only) so it receives TaskbarCreated and device-change broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            w!("Razer Battery Tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        popup::create(instance.into())?;

        let app = App {
            hwnd,
            mouse: None,
            reading: None,
            read_at: String::new(),
            status: Status::NotFound,
            icon: HICON::default(),
        };
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        with_app(|app| {
            app.update_tray(NIM_ADD);
            app.refresh();
        });
        SetTimer(Some(hwnd), TIMER_POLL, POLL_INTERVAL_MS, None);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_TIMER => {
                if wparam.0 == TIMER_DEVICE_CHANGE {
                    let _ = KillTimer(Some(hwnd), TIMER_DEVICE_CHANGE);
                }
                with_app(App::refresh);
                LRESULT(0)
            }
            WM_TRAY => {
                match lparam.0 as u32 {
                    WM_LBUTTONUP => toggle_popup(),
                    WM_RBUTTONUP => show_menu(hwnd),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DEVICECHANGE if wparam.0 == DBT_DEVNODES_CHANGED => {
                SetTimer(Some(hwnd), TIMER_DEVICE_CHANGE, DEVICE_CHANGE_DELAY_MS, None);
                LRESULT(1)
            }
            WM_SETTINGCHANGE => {
                // Repaint in case the taskbar switched between light and dark.
                with_app(App::redraw);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_DESTROY => {
                with_app(App::remove_tray);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if message != 0 && message == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                with_app(|app| app.update_tray(NIM_ADD));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn toggle_popup() {
    if popup::just_closed() {
        return;
    }
    let shown = with_app(|app| {
        app.refresh();
        (app.popup_content(), app.icon_rect())
    });
    if let Some((content, anchor)) = shown {
        popup::show(content, anchor);
    }
}

/// Runs a modal menu loop, so it must not be called while `APP` is borrowed.
unsafe fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let autostart_flags = if settings::autostart_enabled() { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Refresh now"));
        let _ = AppendMenuW(menu, autostart_flags, MENU_AUTOSTART, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Exit"));

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        // Without this the menu does not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, cursor.x, cursor.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match command.0 as usize {
            MENU_REFRESH => {
                with_app(App::refresh);
            }
            MENU_AUTOSTART => settings::set_autostart(!settings::autostart_enabled()),
            MENU_EXIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}
