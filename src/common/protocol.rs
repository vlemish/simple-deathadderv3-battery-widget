//! Razer HID protocol: 90-byte feature reports on the mouse's control interface (same protocol as OpenRazer).
//! The platform supplies the device access through `Hid`.

use std::marker::PhantomData;
use std::thread::sleep;
use std::time::Duration;

/// Report ID byte followed by the 90-byte Razer report.
pub const REPORT_LEN: usize = 91;
pub type Report = [u8; REPORT_LEN];

/// 0x1F is used by the DeathAdder V3 Pro and other current wireless mice; the rest cover older devices.
const TRANSACTION_IDS: [u8; 3] = [0x1F, 0x3F, 0xFF];

const CLASS_POWER: u8 = 0x07;
const CMD_BATTERY_LEVEL: u8 = 0x80;
const CMD_CHARGING_STATUS: u8 = 0x84;

const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATUS_TIMEOUT: u8 = 0x04;

pub const FALLBACK_NAME: &str = "Razer mouse";

/// An open Razer HID interface.
pub trait Hid: Sized {
    /// Paths of the Razer HID interfaces, the most likely control interface first.
    fn candidates() -> Vec<String>;
    fn open(path: &str) -> Option<Self>;
    fn set_feature(&self, report: &Report) -> bool;
    fn get_feature(&self, report: &mut Report) -> bool;
    fn product_name(&self) -> Option<String>;
}

pub struct Reading {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, PartialEq)]
pub enum ReadError {
    NotFound,
    /// The receiver answered but the mouse did not: it is asleep or switched off.
    Asleep,
}

pub struct Mouse<D> {
    path: String,
    transaction_id: u8,
    pub name: String,
    device: PhantomData<D>,
}

impl<D: Hid> Mouse<D> {
    pub fn find() -> Option<Self> {
        for path in D::candidates() {
            let Some(device) = D::open(&path) else { continue };
            for transaction_id in TRANSACTION_IDS {
                let answered = match query(&device, transaction_id, CMD_BATTERY_LEVEL) {
                    Ok(_) => true,
                    Err(error) => error == ReadError::Asleep,
                };
                if answered {
                    let name = device.product_name().unwrap_or_else(|| FALLBACK_NAME.to_string());
                    return Some(Mouse { path, transaction_id, name, device: PhantomData });
                }
            }
        }
        None
    }

    pub fn read(&self) -> Result<Reading, ReadError> {
        let device = D::open(&self.path).ok_or(ReadError::NotFound)?;
        read(&device, self.transaction_id)
    }
}

fn read(device: &impl Hid, transaction_id: u8) -> Result<Reading, ReadError> {
    let level = query(device, transaction_id, CMD_BATTERY_LEVEL)?;
    let charging = query(device, transaction_id, CMD_CHARGING_STATUS).is_ok_and(|flag| flag == 1);
    Ok(Reading { percent: percent(level), charging })
}

/// The mouse reports the level as 0–255.
fn percent(level: u8) -> u8 {
    ((u32::from(level) * 100 + 127) / 255) as u8
}

fn request(transaction_id: u8, command: u8) -> Report {
    let mut request = [0u8; REPORT_LEN];
    request[2] = transaction_id;
    request[6] = 0x02; // argument count
    request[7] = CLASS_POWER;
    request[8] = command;
    request[89] = request[3..89].iter().fold(0, |checksum, byte| checksum ^ byte);
    request
}

fn query(device: &impl Hid, transaction_id: u8, command: u8) -> Result<u8, ReadError> {
    if !device.set_feature(&request(transaction_id, command)) {
        return Err(ReadError::NotFound);
    }

    for attempt in 0..10 {
        sleep(Duration::from_millis(if attempt == 0 { 50 } else { 25 }));
        let mut response = [0u8; REPORT_LEN];
        if !device.get_feature(&mut response) {
            return Err(ReadError::NotFound);
        }
        if response[1] == STATUS_BUSY {
            continue;
        }
        if response[2] != transaction_id || response[7] != CLASS_POWER || response[8] != command {
            return Err(ReadError::NotFound);
        }
        return match response[1] {
            STATUS_OK => Ok(response[10]),
            STATUS_TIMEOUT => Err(ReadError::Asleep),
            _ => Err(ReadError::NotFound),
        };
    }
    Err(ReadError::Asleep)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::*;

    /// Answers each `get_feature` with the next queued (status, value), echoing the last request.
    struct Fake {
        sent: RefCell<Vec<Report>>,
        statuses: RefCell<VecDeque<(u8, u8)>>,
        reply_command: Cell<Option<u8>>,
    }

    impl Fake {
        fn new(statuses: &[(u8, u8)]) -> Fake {
            Fake {
                sent: RefCell::new(Vec::new()),
                statuses: RefCell::new(statuses.iter().copied().collect()),
                reply_command: Cell::new(None),
            }
        }
    }

    impl Hid for Fake {
        fn candidates() -> Vec<String> {
            Vec::new()
        }
        fn open(_: &str) -> Option<Self> {
            None
        }
        fn set_feature(&self, report: &Report) -> bool {
            self.sent.borrow_mut().push(*report);
            true
        }
        fn get_feature(&self, report: &mut Report) -> bool {
            let Some((status, value)) = self.statuses.borrow_mut().pop_front() else { return false };
            *report = *self.sent.borrow().last().unwrap();
            report[1] = status;
            report[10] = value;
            if let Some(command) = self.reply_command.get() {
                report[8] = command;
            }
            true
        }
        fn product_name(&self) -> Option<String> {
            None
        }
    }

    #[test]
    fn request_has_power_class_and_checksum() {
        let report = request(0x1F, CMD_BATTERY_LEVEL);
        assert_eq!(report[2], 0x1F);
        assert_eq!(&report[6..9], &[0x02, 0x07, 0x80]);
        assert_eq!(report[89], 0x02 ^ 0x07 ^ 0x80);
    }

    #[test]
    fn query_retries_while_busy() {
        let fake = Fake::new(&[(STATUS_BUSY, 0), (STATUS_BUSY, 0), (STATUS_OK, 200)]);
        assert_eq!(query(&fake, 0x1F, CMD_BATTERY_LEVEL), Ok(200));
    }

    #[test]
    fn timeout_means_asleep() {
        let fake = Fake::new(&[(STATUS_TIMEOUT, 0)]);
        assert_eq!(query(&fake, 0x1F, CMD_BATTERY_LEVEL), Err(ReadError::Asleep));
    }

    #[test]
    fn reply_to_another_command_is_rejected() {
        let fake = Fake::new(&[(STATUS_OK, 1)]);
        fake.reply_command.set(Some(CMD_CHARGING_STATUS));
        assert_eq!(query(&fake, 0x1F, CMD_BATTERY_LEVEL), Err(ReadError::NotFound));
    }

    #[test]
    fn failed_read_means_not_found() {
        let fake = Fake::new(&[]);
        assert_eq!(query(&fake, 0x1F, CMD_BATTERY_LEVEL), Err(ReadError::NotFound));
    }

    #[test]
    fn read_combines_level_and_charging() {
        let fake = Fake::new(&[(STATUS_OK, 255), (STATUS_OK, 1)]);
        let reading = read(&fake, 0x1F).unwrap();
        assert_eq!((reading.percent, reading.charging), (100, true));
    }

    #[test]
    fn percent_rounds_to_nearest() {
        assert_eq!(percent(0), 0);
        assert_eq!(percent(128), 50);
        assert_eq!(percent(255), 100);
    }
}
