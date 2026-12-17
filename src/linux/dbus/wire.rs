//! D-Bus message format: little-endian marshalling of the types this app uses, and message headers.
//! Offsets are relative to the start of the message or body; both start 8-aligned, so alignment matches.

pub const METHOD_CALL: u8 = 1;
pub const METHOD_RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

pub const NO_REPLY_EXPECTED: u8 = 0x1;

const FIELD_PATH: u8 = 1;
const FIELD_INTERFACE: u8 = 2;
const FIELD_MEMBER: u8 = 3;
const FIELD_ERROR_NAME: u8 = 4;
const FIELD_REPLY_SERIAL: u8 = 5;
const FIELD_DESTINATION: u8 = 6;
const FIELD_SENDER: u8 = 7;
const FIELD_SIGNATURE: u8 = 8;

/// Size of the fixed header part, up to and including the length of the header field array.
pub const FIXED_HEADER: usize = 16;

#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn align(&mut self, alignment: usize) {
        let padding = self.buf.len().next_multiple_of(alignment) - self.buf.len();
        self.buf.extend(std::iter::repeat_n(0, padding));
    }

    pub fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn bool(&mut self, value: bool) {
        self.u32(u32::from(value));
    }

    pub fn i32(&mut self, value: i32) {
        self.align(4);
        self.buf.extend(value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.align(4);
        self.buf.extend(value.to_le_bytes());
    }

    /// Also used for object paths.
    pub fn str(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.buf.extend(value.as_bytes());
        self.buf.push(0);
    }

    pub fn signature(&mut self, value: &str) {
        self.buf.push(value.len() as u8);
        self.buf.extend(value.as_bytes());
        self.buf.push(0);
    }

    pub fn variant(&mut self, signature: &str, value: impl FnOnce(&mut Writer)) {
        self.signature(signature);
        value(self);
    }

    /// `element_alignment` is 8 for structs and dict entries, otherwise the element type's alignment.
    pub fn array(&mut self, element_alignment: usize, elements: impl FnOnce(&mut Writer)) {
        self.align(4);
        let length_at = self.buf.len();
        self.buf.extend([0; 4]);
        self.align(element_alignment);
        let start = self.buf.len();
        elements(self);
        let length = (self.buf.len() - start) as u32;
        self.buf[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }

    #[cfg(test)]
    pub fn bytes(&mut self, value: &[u8]) {
        self.array(1, |writer| writer.buf.extend(value));
    }

    pub fn structure(&mut self) {
        self.align(8);
    }

    /// One `{sv}` entry of an `a{sv}` array.
    pub fn entry(&mut self, key: &str, signature: &str, value: impl FnOnce(&mut Writer)) {
        self.structure();
        self.str(key);
        self.variant(signature, value);
    }
}

pub struct Reader<'a> {
    buf: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader { buf, pos: 0 }
    }

    pub fn align(&mut self, alignment: usize) -> Option<()> {
        self.pos = self.pos.next_multiple_of(alignment);
        (self.pos <= self.buf.len()).then_some(())
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let bytes = self.buf.get(self.pos..self.pos.checked_add(len)?)?;
        self.pos += len;
        Some(bytes)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.align(4)?;
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(self.u32()? as i32)
    }

    #[cfg(test)]
    pub fn bool(&mut self) -> Option<bool> {
        Some(self.u32()? != 0)
    }

    pub fn str(&mut self) -> Option<&'a str> {
        let len = self.u32()? as usize;
        let bytes = self.take(len + 1)?;
        std::str::from_utf8(&bytes[..len]).ok()
    }

    pub fn signature(&mut self) -> Option<&'a str> {
        let len = usize::from(self.u8()?);
        let bytes = self.take(len + 1)?;
        std::str::from_utf8(&bytes[..len]).ok()
    }

    /// Returns the end position; read elements while `pos < end`.
    pub fn array(&mut self, element_alignment: usize) -> Option<usize> {
        let len = self.u32()? as usize;
        self.align(element_alignment)?;
        let end = self.pos.checked_add(len)?;
        (end <= self.buf.len()).then_some(end)
    }

    /// Skips one value of each type in `signature`.
    pub fn skip_all(&mut self, mut signature: &str) -> Option<()> {
        while !signature.is_empty() {
            signature = self.skip(signature)?;
        }
        Some(())
    }

    /// Skips one value of the single complete type at the start of `signature`; returns the rest of the signature.
    pub fn skip<'s>(&mut self, signature: &'s str) -> Option<&'s str> {
        let (code, rest) = (signature.as_bytes().first()?, &signature[1..]);
        match code {
            b'y' => {
                self.take(1)?;
            }
            b'n' | b'q' => {
                self.align(2)?;
                self.take(2)?;
            }
            b'b' | b'i' | b'u' | b'h' => {
                self.u32()?;
            }
            b'x' | b't' | b'd' => {
                self.align(8)?;
                self.take(8)?;
            }
            b's' | b'o' => {
                self.str()?;
            }
            b'g' => {
                self.signature()?;
            }
            b'v' => {
                let inner = self.signature()?;
                self.skip(inner)?;
            }
            b'a' => {
                let element_len = single_type_len(rest)?;
                let element = &rest[..element_len];
                let end = self.array(alignment(element.as_bytes()[0]))?;
                while self.pos < end {
                    self.skip(element)?;
                }
                self.pos = end;
                return Some(&rest[element_len..]);
            }
            b'(' | b'{' => {
                self.align(8)?;
                let mut fields = rest;
                while !fields.starts_with([')', '}']) {
                    fields = self.skip(fields)?;
                }
                return Some(&fields[1..]);
            }
            _ => return None,
        }
        Some(rest)
    }
}

fn alignment(code: u8) -> usize {
    match code {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// Length of the single complete type at the start of `signature`.
fn single_type_len(signature: &str) -> Option<usize> {
    let bytes = signature.as_bytes();
    match bytes.first()? {
        b'a' => Some(1 + single_type_len(&signature[1..])?),
        b'(' | b'{' => {
            let mut depth = 0;
            for (index, byte) in bytes.iter().enumerate() {
                match byte {
                    b'(' | b'{' => depth += 1,
                    b')' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(index + 1);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        _ => Some(1),
    }
}

#[derive(Default)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub reply_serial: Option<u32>,
    pub destination: Option<String>,
    pub sender: Option<String>,
    pub signature: String,
    pub body: Vec<u8>,
}

impl Message {
    pub fn body(&self) -> Reader<'_> {
        Reader::new(&self.body)
    }

    pub fn is(&self, interface: &str, member: &str) -> bool {
        self.interface.as_deref() == Some(interface) && self.member.as_deref() == Some(member)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::default();
        writer.u8(b'l');
        writer.u8(self.kind);
        writer.u8(self.flags);
        writer.u8(1);
        writer.u32(self.body.len() as u32);
        writer.u32(self.serial);
        writer.array(8, |fields| {
            let mut string = |code: u8, signature: &str, value: &Option<String>| {
                if let Some(value) = value {
                    fields.structure();
                    fields.u8(code);
                    fields.variant(signature, |field| field.str(value));
                }
            };
            string(FIELD_PATH, "o", &self.path);
            string(FIELD_INTERFACE, "s", &self.interface);
            string(FIELD_MEMBER, "s", &self.member);
            string(FIELD_ERROR_NAME, "s", &self.error_name);
            string(FIELD_DESTINATION, "s", &self.destination);
            string(FIELD_SENDER, "s", &self.sender);
            if let Some(reply_serial) = self.reply_serial {
                fields.structure();
                fields.u8(FIELD_REPLY_SERIAL);
                fields.variant("u", |field| field.u32(reply_serial));
            }
            if !self.signature.is_empty() {
                fields.structure();
                fields.u8(FIELD_SIGNATURE);
                fields.variant("g", |field| field.signature(&self.signature));
            }
        });
        writer.align(8);
        writer.buf.extend(&self.body);
        writer.buf
    }

    /// Total length of the message at the start of `buf`, once its fixed header has arrived.
    pub fn total_len(buf: &[u8]) -> Option<usize> {
        let header: &[u8; FIXED_HEADER] = buf.get(..FIXED_HEADER)?.try_into().ok()?;
        if header[0] != b'l' {
            // Big-endian senders do not exist on the platforms this app runs on.
            return None;
        }
        let body_len = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        let fields_len = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
        Some((FIXED_HEADER + fields_len).next_multiple_of(8) + body_len)
    }

    pub fn decode(buf: &[u8]) -> Option<Message> {
        let mut reader = Reader::new(buf);
        if reader.u8()? != b'l' {
            return None;
        }
        let mut message = Message { kind: reader.u8()?, flags: reader.u8()?, ..Default::default() };
        reader.u8()?;
        let body_len = reader.u32()? as usize;
        message.serial = reader.u32()?;
        let end = reader.array(8)?;
        while reader.pos < end {
            reader.align(8)?;
            let code = reader.u8()?;
            let signature = reader.signature()?;
            match (code, signature) {
                (FIELD_PATH, "o") => message.path = Some(reader.str()?.to_string()),
                (FIELD_INTERFACE, "s") => message.interface = Some(reader.str()?.to_string()),
                (FIELD_MEMBER, "s") => message.member = Some(reader.str()?.to_string()),
                (FIELD_ERROR_NAME, "s") => message.error_name = Some(reader.str()?.to_string()),
                (FIELD_DESTINATION, "s") => message.destination = Some(reader.str()?.to_string()),
                (FIELD_SENDER, "s") => message.sender = Some(reader.str()?.to_string()),
                (FIELD_REPLY_SERIAL, "u") => message.reply_serial = Some(reader.u32()?),
                (FIELD_SIGNATURE, "g") => message.signature = reader.signature()?.to_string(),
                _ => {
                    reader.skip(signature)?;
                }
            }
        }
        reader.align(8)?;
        message.body = reader.take(body_len)?.to_vec();
        Some(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_aligned() {
        let mut writer = Writer::default();
        writer.u8(7);
        writer.u32(0x0102_0304);
        writer.str("ab");
        writer.signature("u");
        writer.i32(-1);
        assert_eq!(
            writer.buf,
            [7, 0, 0, 0, 4, 3, 2, 1, 2, 0, 0, 0, b'a', b'b', 0, 1, b'u', 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]
        );
    }

    #[test]
    fn array_length_excludes_padding_before_first_struct() {
        let mut writer = Writer::default();
        writer.array(8, |array| {
            array.structure();
            array.i32(1);
        });
        // length u32, 4 bytes padding to 8, one i32.
        assert_eq!(writer.buf, [4, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn empty_struct_array_still_pads() {
        let mut writer = Writer::default();
        writer.u8(0);
        writer.array(8, |_| {});
        assert_eq!(writer.buf, [0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn skip_walks_nested_types() {
        let mut writer = Writer::default();
        writer.array(8, |array| {
            array.entry("a", "s", |value| value.str("x"));
            array.entry("b", "(iiay)", |value| {
                value.structure();
                value.i32(2);
                value.i32(3);
                value.bytes(&[1, 2, 3]);
            });
        });
        writer.u32(42);

        let mut reader = Reader::new(&writer.buf);
        assert_eq!(reader.skip("a{sv}u"), Some("u"));
        assert_eq!(reader.u32(), Some(42));
    }

    #[test]
    fn message_round_trip() {
        let mut body = Writer::default();
        body.str("hello");
        body.u32(5);
        let message = Message {
            kind: METHOD_CALL,
            serial: 9,
            path: Some("/a/b".into()),
            interface: Some("x.y".into()),
            member: Some("Z".into()),
            destination: Some(":1.4".into()),
            reply_serial: Some(3),
            signature: "su".into(),
            body: body.buf,
            ..Default::default()
        };
        let encoded = message.encode();
        assert_eq!(Message::total_len(&encoded), Some(encoded.len()));

        let decoded = Message::decode(&encoded).unwrap();
        assert_eq!((decoded.kind, decoded.serial), (METHOD_CALL, 9));
        assert_eq!(decoded.path.as_deref(), Some("/a/b"));
        assert!(decoded.is("x.y", "Z"));
        assert_eq!(decoded.destination.as_deref(), Some(":1.4"));
        assert_eq!(decoded.reply_serial, Some(3));
        assert_eq!(decoded.signature, "su");
        let mut reader = decoded.body();
        assert_eq!(reader.str(), Some("hello"));
        assert_eq!(reader.u32(), Some(5));
    }
}
