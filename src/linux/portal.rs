//! Light or dark preference from the XDG desktop portal (GNOME and KDE both provide it).

use super::dbus::{Connection, Message, Writer};
use super::dbus::wire::Reader;

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
/// Values of color-scheme: 0 no preference, 1 dark, 2 light.
const PREFER_DARK: u32 = 1;

pub const MATCH_RULE: &str = "type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged',\
                              path='/org/freedesktop/portal/desktop',arg0='org.freedesktop.appearance',arg1='color-scheme'";

/// Returns the serial of the call; pass its reply to `dark_from_reply`.
pub fn request(bus: &mut Connection) -> u32 {
    let mut body = Writer::default();
    body.str(NAMESPACE);
    body.str(KEY);
    // Read (unlike the newer ReadOne) works with every portal version; it wraps the value in an extra variant.
    bus.call(SERVICE, PATH, INTERFACE, "Read", "ss", body)
}

pub fn dark_from_reply(reply: &Message) -> Option<bool> {
    color_scheme(&mut reply.body()).map(|value| value == PREFER_DARK)
}

/// Some(dark) if the message is a color-scheme change.
pub fn dark_from_signal(signal: &Message) -> Option<bool> {
    if !signal.is(INTERFACE, "SettingChanged") {
        return None;
    }
    let mut body = signal.body();
    if (body.str()?, body.str()?) != (NAMESPACE, KEY) {
        return None;
    }
    color_scheme(&mut body).map(|value| value == PREFER_DARK)
}

/// Reads a `u` inside any number of variants.
fn color_scheme(reader: &mut Reader) -> Option<u32> {
    loop {
        match reader.signature()? {
            "v" => continue,
            "u" => return reader.u32(),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_nested_variants() {
        let mut writer = Writer::default();
        writer.variant("v", |inner| inner.variant("u", |value| value.u32(1)));
        assert_eq!(color_scheme(&mut Reader::new(&writer.buf)), Some(1));
    }
}
