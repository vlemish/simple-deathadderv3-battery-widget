//! What the app knows about the mouse, and the text and gauge shown for it on every platform.

use super::graphics::Gauge;
use super::palette::Palette;
use super::protocol::{FALLBACK_NAME, Hid, Mouse, ReadError, Reading};

const LOW_BATTERY_PERCENT: u8 = 20;

#[derive(PartialEq)]
pub enum Status {
    Connected,
    Asleep,
    NotFound,
}

/// What the details panel (Windows) or notification (Linux) shows.
pub struct Content {
    pub gauge: Gauge,
    pub name: String,
    pub detail: String,
    pub percent: String,
}

pub struct State<D> {
    mouse: Option<Mouse<D>>,
    reading: Option<Reading>,
    /// Local time of the last successful reading, as "HH:MM".
    read_at: String,
    status: Status,
    local_time: fn() -> String,
}

impl<D: Hid> State<D> {
    pub fn new(local_time: fn() -> String) -> State<D> {
        State { mouse: None, reading: None, read_at: String::new(), status: Status::NotFound, local_time }
    }

    pub fn refresh(&mut self) {
        let mut result = self.read();
        // The receiver may have been re-plugged under a new device path.
        if matches!(result, Err(ReadError::NotFound)) && self.mouse.take().is_some() {
            result = self.read();
        }
        self.apply(result);
    }

    fn read(&mut self) -> Result<Reading, ReadError> {
        if self.mouse.is_none() {
            self.mouse = Mouse::find();
        }
        self.mouse.as_ref().ok_or(ReadError::NotFound)?.read()
    }

    fn apply(&mut self, result: Result<Reading, ReadError>) {
        match result {
            Ok(reading) => {
                self.reading = Some(reading);
                self.read_at = (self.local_time)();
                self.status = Status::Connected;
            }
            Err(ReadError::Asleep) => self.status = Status::Asleep,
            Err(ReadError::NotFound) => {
                self.mouse = None;
                self.status = Status::NotFound;
            }
        }
    }

    pub fn gauge(&self, palette: &Palette) -> Gauge {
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

    pub fn name(&self) -> &str {
        self.mouse.as_ref().map_or(FALLBACK_NAME, |mouse| mouse.name.as_str())
    }

    pub fn tooltip(&self) -> String {
        let name = self.name();
        match &self.reading {
            Some(reading) => format!("{name}\n{}%, {}", reading.percent, self.detail().to_lowercase()),
            None => format!("{name}\n{}", self.detail()),
        }
    }

    pub fn detail(&self) -> String {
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

    pub fn percent(&self) -> String {
        self.reading.as_ref().map_or("–".to_string(), |reading| format!("{}%", reading.percent))
    }

    pub fn content(&self, palette: &Palette) -> Content {
        Content { gauge: self.gauge(palette), name: self.name().to_string(), detail: self.detail(), percent: self.percent() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::palette::DARK;
    use crate::common::protocol::Report;

    struct NoDevice;

    impl Hid for NoDevice {
        fn candidates() -> Vec<String> {
            Vec::new()
        }
        fn open(_: &str) -> Option<Self> {
            None
        }
        fn set_feature(&self, _: &Report) -> bool {
            false
        }
        fn get_feature(&self, _: &mut Report) -> bool {
            false
        }
        fn product_name(&self) -> Option<String> {
            None
        }
    }

    fn state() -> State<NoDevice> {
        State::new(|| "14:20".to_string())
    }

    #[test]
    fn no_receiver() {
        let mut state = state();
        state.refresh();
        assert_eq!(state.tooltip(), "Razer mouse\nReceiver not found");
        assert_eq!(state.percent(), "–");
    }

    #[test]
    fn on_battery_then_disconnected_keeps_last_level() {
        let mut state = state();
        state.apply(Ok(Reading { percent: 85, charging: false }));
        assert_eq!(state.tooltip(), "Razer mouse\n85%, on battery, updated 14:20");
        assert_eq!(state.gauge(&DARK).fill, DARK.foreground);

        state.apply(Err(ReadError::NotFound));
        assert_eq!(state.detail(), "Not connected, last read 14:20");
        assert_eq!(state.gauge(&DARK).fill, DARK.muted);
        assert_eq!(state.gauge(&DARK).level, Some(85));
    }

    #[test]
    fn charging_and_low_colors() {
        let mut state = state();
        state.apply(Ok(Reading { percent: 15, charging: true }));
        assert_eq!(state.detail(), "Charging, updated 14:20");
        assert_eq!(state.gauge(&DARK).fill, DARK.charging);

        state.apply(Ok(Reading { percent: 15, charging: false }));
        assert_eq!(state.gauge(&DARK).fill, DARK.low);
    }

    #[test]
    fn asleep() {
        let mut state = state();
        state.apply(Err(ReadError::Asleep));
        assert_eq!(state.detail(), "Mouse asleep");
        assert!(!state.gauge(&DARK).charging);
    }
}
