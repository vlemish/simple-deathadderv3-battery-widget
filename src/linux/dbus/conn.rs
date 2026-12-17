//! Session bus connection over a Unix socket. Non-blocking after setup, so the main loop can `poll` it.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};

use super::wire::{ERROR, METHOD_CALL, METHOD_RETURN, Message, NO_REPLY_EXPECTED, SIGNAL, Writer};

const BUS_NAME: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const SETUP_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Connection {
    stream: UnixStream,
    serial: u32,
    received: Vec<u8>,
}

impl Connection {
    pub fn session() -> io::Result<Connection> {
        let stream = connect()?;
        let mut connection = Connection { stream, serial: 0, received: Vec::new() };
        connection.authenticate()?;
        connection.stream.set_nonblocking(true)?;
        connection
            .call_and_wait(BUS_NAME, BUS_PATH, BUS_NAME, "Hello", "", Writer::default())
            .ok_or_else(|| io::Error::other("no reply to Hello"))?;
        Ok(connection)
    }

    pub fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    fn authenticate(&mut self) -> io::Result<()> {
        let uid = unsafe { libc::getuid() };
        let hex_uid: String = uid.to_string().bytes().map(|byte| format!("{byte:02x}")).collect();
        self.stream.write_all(format!("\0AUTH EXTERNAL {hex_uid}\r\n").as_bytes())?;
        let mut line = Vec::new();
        let mut byte = [0u8];
        while !line.ends_with(b"\r\n") {
            if self.stream.read(&mut byte)? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            line.push(byte[0]);
        }
        if !line.starts_with(b"OK ") {
            return Err(io::Error::other("D-Bus authentication rejected"));
        }
        self.stream.write_all(b"BEGIN\r\n")
    }

    fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    fn send(&mut self, mut message: Message) -> u32 {
        message.serial = self.next_serial();
        let bytes = message.encode();
        let mut written = 0;
        while written < bytes.len() {
            match self.stream.write(&bytes[written..]) {
                Ok(count) => written += count,
                Err(error) if error.kind() == ErrorKind::WouldBlock => wait(self.fd(), libc::POLLOUT, None),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                // A broken connection shows up as end of stream on the next read.
                Err(_) => break,
            }
        }
        message.serial
    }

    /// Returns the serial that the reply will refer to.
    pub fn call(&mut self, destination: &str, path: &str, interface: &str, member: &str, signature: &str, body: Writer) -> u32 {
        self.send(Message {
            kind: METHOD_CALL,
            destination: Some(destination.into()),
            path: Some(path.into()),
            interface: Some(interface.into()),
            member: Some(member.into()),
            signature: signature.into(),
            body: body.buf,
            ..Default::default()
        })
    }

    pub fn call_no_reply(&mut self, destination: &str, path: &str, interface: &str, member: &str, signature: &str, body: Writer) {
        self.send(Message {
            kind: METHOD_CALL,
            flags: NO_REPLY_EXPECTED,
            destination: Some(destination.into()),
            path: Some(path.into()),
            interface: Some(interface.into()),
            member: Some(member.into()),
            signature: signature.into(),
            body: body.buf,
            ..Default::default()
        });
    }

    /// Only for setup, before the main loop runs: messages that arrive meanwhile are dropped.
    pub fn call_and_wait(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        body: Writer,
    ) -> Option<Message> {
        let serial = self.call(destination, path, interface, member, signature, body);
        let deadline = Instant::now() + SETUP_TIMEOUT;
        loop {
            for message in self.receive().ok()? {
                if message.reply_serial == Some(serial) {
                    return (message.kind == METHOD_RETURN).then_some(message);
                }
            }
            let remaining = deadline.checked_duration_since(Instant::now())?;
            wait(self.fd(), libc::POLLIN, Some(remaining));
        }
    }

    pub fn add_match(&mut self, rule: &str) {
        let mut body = Writer::default();
        body.str(rule);
        self.call_no_reply(BUS_NAME, BUS_PATH, BUS_NAME, "AddMatch", "s", body);
    }

    /// Returns false if another process owns the name.
    pub fn request_name(&mut self, name: &str) -> bool {
        const DO_NOT_QUEUE: u32 = 0x4;
        const PRIMARY_OWNER: u32 = 1;
        let mut body = Writer::default();
        body.str(name);
        body.u32(DO_NOT_QUEUE);
        self.call_and_wait(BUS_NAME, BUS_PATH, BUS_NAME, "RequestName", "su", body)
            .and_then(|reply| reply.body().u32())
            == Some(PRIMARY_OWNER)
    }

    pub fn reply(&mut self, call: &Message, signature: &str, body: Writer) {
        if call.flags & NO_REPLY_EXPECTED != 0 {
            return;
        }
        self.send(Message {
            kind: METHOD_RETURN,
            destination: call.sender.clone(),
            reply_serial: Some(call.serial),
            signature: signature.into(),
            body: body.buf,
            ..Default::default()
        });
    }

    pub fn error(&mut self, call: &Message, name: &str, text: &str) {
        if call.flags & NO_REPLY_EXPECTED != 0 {
            return;
        }
        let mut body = Writer::default();
        body.str(text);
        self.send(Message {
            kind: ERROR,
            destination: call.sender.clone(),
            reply_serial: Some(call.serial),
            error_name: Some(name.into()),
            signature: "s".into(),
            body: body.buf,
            ..Default::default()
        });
    }

    pub fn signal(&mut self, path: &str, interface: &str, member: &str, signature: &str, body: Writer) {
        self.send(Message {
            kind: SIGNAL,
            path: Some(path.into()),
            interface: Some(interface.into()),
            member: Some(member.into()),
            signature: signature.into(),
            body: body.buf,
            ..Default::default()
        });
    }

    /// Reads what has arrived without blocking. An error means the bus is gone.
    pub fn receive(&mut self) -> io::Result<Vec<Message>> {
        let mut chunk = [0u8; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(count) => self.received.extend(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }

        let mut messages = Vec::new();
        let mut start = 0;
        while self.received.len() - start >= super::wire::FIXED_HEADER {
            let Some(len) = Message::total_len(&self.received[start..]) else {
                return Err(io::Error::other("unsupported D-Bus message"));
            };
            if self.received.len() - start < len {
                break;
            }
            if let Some(message) = Message::decode(&self.received[start..start + len]) {
                messages.push(message);
            }
            start += len;
        }
        self.received.drain(..start);
        if self.received.capacity() > 64 * 1024 && self.received.is_empty() {
            self.received = Vec::new();
        }
        Ok(messages)
    }
}

fn connect() -> io::Result<UnixStream> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    for entry in address.split(';').filter_map(|entry| entry.strip_prefix("unix:")) {
        for key_value in entry.split(',') {
            let stream = if let Some(path) = key_value.strip_prefix("path=") {
                UnixStream::connect(unescape(path))
            } else if let Some(name) = key_value.strip_prefix("abstract=") {
                UnixStream::connect_addr(&SocketAddr::from_abstract_name(unescape(name))?)
            } else {
                continue;
            };
            if let Ok(stream) = stream {
                return Ok(stream);
            }
        }
    }
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| io::Error::other("no session bus address"))?;
    UnixStream::connect(format!("{runtime_dir}/bus"))
}

/// D-Bus addresses escape bytes as %XX.
fn unescape(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(byte) = value.get(index + 1..index + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            result.push(byte);
            index += 3;
            continue;
        }
        result.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

/// Waits until `fd` is ready for `events`, or the timeout passes.
pub fn wait(fd: RawFd, events: i16, timeout: Option<Duration>) {
    let mut poll_fd = libc::pollfd { fd, events, revents: 0 };
    let timeout = timeout.map_or(-1, |timeout| timeout.as_millis().min(i32::MAX as u128) as i32);
    unsafe {
        libc::poll(&mut poll_fd, 1, timeout);
    }
}

#[cfg(test)]
mod tests {
    use super::unescape;

    #[test]
    fn unescapes_address_bytes() {
        assert_eq!(unescape("/run/user/1000/bus"), "/run/user/1000/bus");
        assert_eq!(unescape("/tmp/a%2cb"), "/tmp/a,b");
    }
}
