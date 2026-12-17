//! Linux tray icon, menu, and details notification. One thread: a `poll` loop over the session bus,
//! kernel device events, and two timers.

mod dbus;
mod hidraw;
mod notify;
mod portal;
mod system;
mod tray;
mod uevent;

use std::time::Duration;

use dbus::wire::{ERROR, METHOD_CALL, METHOD_RETURN, SIGNAL};
use dbus::{Connection, Message, Writer};
use system::Timer;
use tray::{Action, Tray, View};
use uevent::DeviceEvents;

use crate::common::palette::Palette;
use crate::common::state::State;
use crate::common::{DEVICE_CHANGE_DELAY_SECS, POLL_INTERVAL_SECS};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const WATCHER_MATCH_RULE: &str = "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',\
                                  member='NameOwnerChanged',arg0='org.kde.StatusNotifierWatcher'";

struct App {
    bus: Connection,
    bus_name: String,
    state: State<hidraw::Device>,
    tray: Tray,
    /// The GNOME top bar is dark in both light and dark mode.
    gnome: bool,
    /// The desktop's light or dark preference, for notifications and other panels.
    dark: bool,
    notification_id: u32,
    pending_notification: Option<u32>,
    pending_theme: Option<u32>,
    pending_register: Option<u32>,
}

impl App {
    fn view(&self) -> View {
        let tooltip = self.state.tooltip();
        let (name, detail) = tooltip.split_once('\n').unwrap_or((&tooltip, ""));
        View {
            gauge: self.state.gauge(&Palette::new(self.gnome || self.dark)),
            name: name.to_string(),
            detail: detail.to_string(),
            autostart: system::autostart_enabled(),
        }
    }

    fn redraw(&mut self) {
        let view = self.view();
        self.tray.update(&mut self.bus, view);
    }

    fn refresh(&mut self) {
        self.state.refresh();
        self.redraw();
    }

    fn show_details(&mut self) {
        self.refresh();
        let content = self.state.content(&Palette::new(self.dark));
        self.pending_notification = Some(notify::show(&mut self.bus, self.notification_id, &content));
    }

    fn register(&mut self) {
        let mut body = Writer::default();
        body.str(&self.bus_name);
        self.pending_register = Some(self.bus.call(WATCHER, WATCHER_PATH, WATCHER, "RegisterStatusNotifierItem", "s", body));
    }

    /// Returns false when the app should exit.
    fn handle(&mut self, message: Message) -> bool {
        match message.kind {
            METHOD_CALL => match self.tray.handle(&mut self.bus, &message) {
                Some(Action::ShowDetails) => self.show_details(),
                Some(Action::Refresh) => self.refresh(),
                Some(Action::ToggleAutostart) => {
                    system::set_autostart(!system::autostart_enabled());
                    self.redraw();
                }
                Some(Action::Exit) => return false,
                None => {}
            },
            METHOD_RETURN | ERROR => self.handle_reply(&message),
            SIGNAL => self.handle_signal(&message),
            _ => {}
        }
        true
    }

    fn handle_reply(&mut self, reply: &Message) {
        let serial = reply.reply_serial;
        if serial.is_some() && serial == self.pending_notification {
            self.pending_notification = None;
            if let Some(id) = notify::id_from_reply(reply).filter(|_| reply.kind == METHOD_RETURN) {
                self.notification_id = id;
            }
        } else if serial.is_some() && serial == self.pending_theme {
            self.pending_theme = None;
            if let Some(dark) = portal::dark_from_reply(reply).filter(|_| reply.kind == METHOD_RETURN) {
                self.dark = dark;
                self.redraw();
            }
        } else if serial.is_some() && serial == self.pending_register {
            self.pending_register = None;
            if reply.kind == ERROR {
                eprintln!(
                    "razer-battery-tray: no tray found. On GNOME, enable the AppIndicator extension; \
                     the icon appears as soon as it is on."
                );
            }
        }
    }

    fn handle_signal(&mut self, signal: &Message) {
        if let Some(dark) = portal::dark_from_signal(signal) {
            self.dark = dark;
            self.redraw();
        } else if signal.is("org.freedesktop.DBus", "NameOwnerChanged") {
            // The tray host started or restarted: register again, like TaskbarCreated on Windows.
            let mut args = signal.body();
            let (name, _, new_owner) = (args.str(), args.str(), args.str());
            if name == Some(WATCHER) && new_owner.is_some_and(|owner| !owner.is_empty()) {
                self.register();
            }
        }
    }
}

fn is_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop.eq_ignore_ascii_case("GNOME")))
}

pub fn run() {
    let Some(_single_instance) = system::single_instance() else { return };
    let mut bus = match Connection::session() {
        Ok(bus) => bus,
        Err(error) => {
            eprintln!("razer-battery-tray: cannot connect to the session bus: {error}");
            std::process::exit(1);
        }
    };
    let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    bus.request_name(&bus_name);
    bus.add_match(WATCHER_MATCH_RULE);
    bus.add_match(portal::MATCH_RULE);

    let mut state = State::new(system::local_time);
    state.refresh();
    let mut app = App {
        bus,
        bus_name,
        state,
        tray: Tray::new(View::default()),
        gnome: is_gnome(),
        dark: false,
        notification_id: 0,
        pending_notification: None,
        pending_theme: None,
        pending_register: None,
    };
    app.tray = Tray::new(app.view());
    app.pending_theme = Some(portal::request(&mut app.bus));
    app.register();

    let (Ok(poll_timer), Ok(device_timer)) = (Timer::new(), Timer::new()) else {
        eprintln!("razer-battery-tray: cannot create timers");
        std::process::exit(1);
    };
    let poll_interval = Duration::from_secs(POLL_INTERVAL_SECS);
    poll_timer.start(poll_interval, Some(poll_interval));
    // Without device events, replugging the receiver is still picked up by the next poll or click.
    let device_events = DeviceEvents::open().ok();

    loop {
        let watched = [app.bus.fd(), poll_timer.fd(), device_timer.fd(), device_events.as_ref().map_or(-1, DeviceEvents::fd)];
        let mut fds = watched.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            continue;
        }
        if fds[0].revents != 0 {
            // The session is ending when the bus goes away.
            let Ok(messages) = app.bus.receive() else { return };
            for message in messages {
                if !app.handle(message) {
                    return;
                }
            }
        }
        if poll_timer.fired() | device_timer.fired() {
            app.refresh();
        }
        if device_events.as_ref().is_some_and(DeviceEvents::drain) {
            device_timer.start(Duration::from_secs(DEVICE_CHANGE_DELAY_SECS), None);
        }
    }
}
