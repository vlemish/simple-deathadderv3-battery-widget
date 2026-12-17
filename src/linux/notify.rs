//! Desktop notification with the battery details; the Linux counterpart of the Windows details panel.

use super::dbus::{Connection, Message, Writer};
use crate::common::graphics::{self, Gauge};
use crate::common::state::Content;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const IMAGE_SIZE: i32 = 64;

/// Returns the serial of the call; its reply carries the notification ID.
pub fn show(bus: &mut Connection, replaces_id: u32, content: &Content) -> u32 {
    let mut body = Writer::default();
    body.str("Razer Battery Tray");
    body.u32(replaces_id);
    body.str("input-mouse");
    body.str(&content.name);
    body.str(&format!("{}\n{}", content.percent, content.detail));
    body.array(4, |_| {});
    body.array(8, |hints| {
        hints.entry("image-data", "(iiibiiay)", |value| write_image(value, &content.gauge));
        hints.entry("desktop-entry", "s", |value| value.str("razer-battery-tray"));
        // Do not keep it in the notification history.
        hints.entry("transient", "b", |value| value.bool(true));
    });
    body.i32(-1);
    bus.call(SERVICE, PATH, SERVICE, "Notify", "susssasa{sv}i", body)
}

pub fn id_from_reply(reply: &Message) -> Option<u32> {
    reply.body().u32()
}

/// (iiibiiay): width, height, row stride, has alpha, bits per sample, channels, RGBA bytes with straight alpha.
fn write_image(writer: &mut Writer, gauge: &Gauge) {
    let pixels = graphics::mouse_gauge(IMAGE_SIZE, gauge);
    writer.structure();
    writer.i32(pixels.width);
    writer.i32(pixels.height);
    writer.i32(pixels.width * 4);
    writer.bool(true);
    writer.i32(8);
    writer.i32(4);
    writer.array(1, |bytes| {
        for pixel in &pixels.data {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            bytes.buf.extend([red, green, blue, alpha]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::dbus::wire::Reader;

    #[test]
    fn image_is_rgba() {
        let gauge = Gauge { level: Some(50), charging: false, outline: 0x112233, fill: 0x112233 };
        let mut writer = Writer::default();
        write_image(&mut writer, &gauge);
        let mut reader = Reader::new(&writer.buf);
        assert_eq!((reader.i32(), reader.i32(), reader.i32()), (Some(64), Some(64), Some(256)));
        assert_eq!((reader.bool(), reader.i32(), reader.i32()), (Some(true), Some(8), Some(4)));
        let end = reader.array(1).unwrap();
        let data = &writer.buf[reader.pos..end];
        assert_eq!(data.len(), 64 * 64 * 4);
        let opaque = data.chunks(4).find(|pixel| pixel[3] == 255).unwrap();
        assert_eq!(&opaque[..3], &[0x11, 0x22, 0x33]);
    }
}
