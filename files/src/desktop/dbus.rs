//! As much of D-Bus as we need, on its unix socket: connect, call, and answer calls.
//! Little-endian only, which is all one machine's bus carries here.

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::Duration;

pub const METHOD_CALL: u8 = 1;
pub const METHOD_RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

const NO_REPLY_EXPECTED: u8 = 1;
/// The most a message may hold; the bus's own limit is twice this.
const LONGEST: usize = 1 << 26;

/// A value of any of the bus's types.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(f64),
    Str(String),
    ObjectPath(String),
    Signature(String),
    /// An array of bytes, `ay`: what file names come as.
    Bytes(Vec<u8>),
    /// Any other array, with its elements' type; a dictionary is one of `Entry`.
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    Entry(Box<Value>, Box<Value>),
    Variant(Box<Value>),
}

impl Value {
    pub fn signature(&self) -> String {
        match self {
            Value::Byte(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::Double(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::ObjectPath(_) => "o".into(),
            Value::Signature(_) => "g".into(),
            Value::Bytes(_) => "ay".into(),
            Value::Array(of, _) => format!("a{of}"),
            Value::Struct(fields) => {
                format!("({})", fields.iter().map(Value::signature).collect::<String>())
            }
            Value::Entry(k, v) => format!("{{{}{}}}", k.signature(), v.signature()),
            Value::Variant(_) => "v".into(),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::ObjectPath(s) | Value::Signature(s) => Some(s),
            _ => None,
        }
    }

    pub fn strings(list: impl IntoIterator<Item = impl Into<String>>) -> Value {
        Value::Array("s".into(), list.into_iter().map(|s| Value::Str(s.into())).collect())
    }

    /// An `a{sv}`, the bus's way to pass options.
    pub fn options(list: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        let entry = |(k, v): (&str, Value)| {
            Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))))
        };
        Value::Array("{sv}".into(), list.into_iter().map(entry).collect())
    }

    /// What an `a{sv}` holds under `key`.
    pub fn option(&self, key: &str) -> Option<&Value> {
        let Value::Array(_, entries) = self else { return None };
        entries.iter().find_map(|e| match e {
            Value::Entry(k, v) if k.as_str() == Some(key) => match &**v {
                Value::Variant(inner) => Some(&**inner),
                other => Some(other),
            },
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    pub reply_serial: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub destination: String,
    pub sender: String,
    pub body: Vec<Value>,
}

impl Message {
    pub fn call(destination: &str, path: &str, interface: &str, member: &str) -> Message {
        Message {
            kind: METHOD_CALL,
            destination: destination.into(),
            path: path.into(),
            interface: interface.into(),
            member: member.into(),
            ..Message::default()
        }
    }

    pub fn signature(&self) -> String {
        self.body.iter().map(Value::signature).collect()
    }
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("D-Bus: {why}"))
}

/// A connection to a bus, past its greeting.
#[derive(Debug)]
pub struct Connection {
    stream: UnixStream,
    serial: u32,
    /// Messages that came while a reply was waited for.
    held: std::collections::VecDeque<Message>,
}

impl Connection {
    /// Connects to the first address of the list that answers, as in
    /// `DBUS_SESSION_BUS_ADDRESS`.
    pub fn open(address: &OsStr) -> io::Result<Connection> {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no session bus");
        for entry in address.as_bytes().split(|&b| b == b';') {
            match socket(entry).and_then(Connection::greet) {
                Ok(c) => return Ok(c),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn greet(mut stream: UnixStream) -> io::Result<Connection> {
        // EXTERNAL: "I am this user", which the bus checks with the kernel
        let uid = rustix::process::getuid().as_raw().to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        stream.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            line.push(byte[0]);
            if line.len() > 1024 {
                break;
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(bad("the bus would not let us in"));
        }
        stream.write_all(b"BEGIN\r\n")?;
        let mut c = Connection { stream, serial: 0, held: Default::default() };
        let hello = Message::call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
        );
        c.request(hello)?;
        Ok(c)
    }

    /// How long [`Connection::receive`] waits; `None` for ever.
    pub fn set_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(wait)
    }

    /// Takes `name` on the bus; false when another has it.
    pub fn own(&mut self, name: &str) -> io::Result<bool> {
        let mut call = Message::call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
        );
        const DO_NOT_QUEUE: u32 = 4;
        call.body = vec![Value::Str(name.into()), Value::U32(DO_NOT_QUEUE)];
        let reply = self.request(call)?;
        // we are the owner now, or were
        Ok(matches!(reply.body.first(), Some(Value::U32(1 | 4))))
    }

    /// Sends and gives the message's serial number.
    pub fn send(&mut self, mut message: Message) -> io::Result<u32> {
        self.serial += 1;
        message.serial = self.serial;
        self.stream.write_all(&encode(&message))?;
        Ok(self.serial)
    }

    /// Calls and waits for the answer; an error answer is an error.
    pub fn request(&mut self, call: Message) -> io::Result<Message> {
        let serial = self.send(call)?;
        loop {
            let m = self.read()?;
            if (m.kind == METHOD_RETURN || m.kind == ERROR) && m.reply_serial == serial {
                if m.kind == ERROR {
                    let why = m.body.first().and_then(Value::as_str).unwrap_or("");
                    return Err(io::Error::other(format!("{}: {why}", m.error)));
                }
                return Ok(m);
            }
            self.held.push_back(m);
        }
    }

    /// Answers `to`, unless it asked for no answer.
    pub fn reply(&mut self, to: &Message, body: Vec<Value>) -> io::Result<()> {
        self.answer(to, METHOD_RETURN, String::new(), body)
    }

    pub fn fail(&mut self, to: &Message, error: &str, why: &str) -> io::Result<()> {
        self.answer(to, ERROR, error.into(), vec![Value::Str(why.into())])
    }

    fn answer(
        &mut self,
        to: &Message,
        kind: u8,
        error: String,
        body: Vec<Value>,
    ) -> io::Result<()> {
        if to.flags & NO_REPLY_EXPECTED != 0 {
            return Ok(());
        }
        let message = Message {
            kind,
            error,
            body,
            reply_serial: to.serial,
            destination: to.sender.clone(),
            ..Message::default()
        };
        self.send(message).map(drop)
    }

    /// The next message; an error of kind `WouldBlock` when the wait ran out.
    pub fn receive(&mut self) -> io::Result<Message> {
        match self.held.pop_front() {
            Some(m) => Ok(m),
            None => self.read(),
        }
    }

    fn read(&mut self) -> io::Result<Message> {
        let mut head = [0; 16];
        self.stream.read_exact(&mut head)?;
        let length = length(&head)?;
        let mut raw = vec![0; length];
        raw[..16].copy_from_slice(&head);
        self.stream.read_exact(&mut raw[16..])?;
        decode(&raw)
    }
}

fn socket(entry: &[u8]) -> io::Result<UnixStream> {
    let rest = entry.strip_prefix(b"unix:").ok_or_else(|| bad("not a unix address"))?;
    for pair in rest.split(|&b| b == b',') {
        let Some(at) = pair.iter().position(|&b| b == b'=') else { continue };
        let value = unescape(&pair[at + 1..]);
        match &pair[..at] {
            b"path" => return UnixStream::connect(std::ffi::OsString::from_vec(value)),
            b"abstract" => {
                return UnixStream::connect_addr(&SocketAddr::from_abstract_name(value)?);
            }
            _ => {}
        }
    }
    Err(bad("an address without a path"))
}

fn unescape(value: &[u8]) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::new();
    let mut i = 0;
    while i < value.len() {
        if let [b'%', h, l, ..] = value[i..]
            && let (Some(h), Some(l)) = (digit(h), digit(l))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(value[i]);
            i += 1;
        }
    }
    out
}

/// The whole length of the message that starts with `head`.
fn length(head: &[u8; 16]) -> io::Result<usize> {
    if head[0] != b'l' {
        return Err(bad("a big-endian message"));
    }
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()) as usize;
    let (body, fields) = (word(4), word(12));
    if body > LONGEST || fields > LONGEST {
        return Err(bad("a message too long"));
    }
    Ok((16 + fields).next_multiple_of(8) + body)
}

/// The length of the first whole type in `signature`.
fn one_type(signature: &[u8], depth: u8) -> io::Result<usize> {
    if depth > 32 {
        return Err(bad("types nested too deep"));
    }
    match signature.first() {
        Some(b'a') => Ok(1 + one_type(&signature[1..], depth + 1)?),
        Some(&open @ (b'(' | b'{')) => {
            let close = if open == b'(' { b')' } else { b'}' };
            // one with nothing in it would take no room, and a list of them never end
            if signature.get(1) == Some(&close) {
                return Err(bad("an empty struct"));
            }
            let mut at = 1;
            while signature.get(at) != Some(&close) {
                at += one_type(signature.get(at..).unwrap_or_default(), depth + 1)?;
            }
            Ok(at + 1)
        }
        Some(b) if b"ybnqiuxtdsogvh".contains(b) => Ok(1),
        _ => Err(bad("an unknown type")),
    }
}

fn alignment(first: u8) -> usize {
    match first {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn pad(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    fn number(&mut self, bytes: &[u8]) {
        self.pad(bytes.len());
        self.0.extend_from_slice(bytes);
    }

    fn text(&mut self, s: &str) {
        self.number(&(s.len() as u32).to_le_bytes());
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
    }

    fn signature(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
    }

    /// An array's length is patched in once its elements are written.
    fn array(&mut self, element: u8, elements: impl FnOnce(&mut Writer)) {
        self.number(&0u32.to_le_bytes());
        let at = self.0.len() - 4;
        self.pad(alignment(element));
        let start = self.0.len();
        elements(self);
        let length = (self.0.len() - start) as u32;
        self.0[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Byte(v) => self.0.push(*v),
            Value::Bool(v) => self.number(&u32::from(*v).to_le_bytes()),
            Value::I16(v) => self.number(&v.to_le_bytes()),
            Value::U16(v) => self.number(&v.to_le_bytes()),
            Value::I32(v) => self.number(&v.to_le_bytes()),
            Value::U32(v) => self.number(&v.to_le_bytes()),
            Value::I64(v) => self.number(&v.to_le_bytes()),
            Value::U64(v) => self.number(&v.to_le_bytes()),
            Value::Double(v) => self.number(&v.to_le_bytes()),
            Value::Str(s) | Value::ObjectPath(s) => self.text(s),
            Value::Signature(s) => self.signature(s),
            Value::Bytes(b) => self.array(b'y', |w| w.0.extend_from_slice(b)),
            Value::Array(of, list) => self
                .array(of.as_bytes().first().copied().unwrap_or(b'y'), |w| {
                    list.iter().for_each(|v| w.value(v))
                }),
            Value::Struct(fields) => {
                self.pad(8);
                fields.iter().for_each(|v| self.value(v));
            }
            Value::Entry(k, v) => {
                self.pad(8);
                self.value(k);
                self.value(v);
            }
            Value::Variant(v) => {
                self.signature(&v.signature());
                self.value(v);
            }
        }
    }
}

struct Reader<'a> {
    raw: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.raw.len());
        let end = end.ok_or_else(|| bad("a message cut short"))?;
        let out = &self.raw[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn pad(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn number<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        self.pad(N);
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.number()?))
    }

    fn text(&mut self, length: usize) -> io::Result<String> {
        let bytes = self.take(length)?;
        self.take(1)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| bad("a string that is not UTF-8"))
    }

    /// The value of the whole type `signature`.
    fn value(&mut self, signature: &[u8], depth: u8) -> io::Result<Value> {
        if depth > 32 {
            return Err(bad("values nested too deep"));
        }
        Ok(match signature[0] {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => Value::Bool(self.u32()? != 0),
            b'n' => Value::I16(i16::from_le_bytes(self.number()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.number()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.number()?)),
            b'u' | b'h' => Value::U32(self.u32()?),
            b'x' => Value::I64(i64::from_le_bytes(self.number()?)),
            b't' => Value::U64(u64::from_le_bytes(self.number()?)),
            b'd' => Value::Double(f64::from_le_bytes(self.number()?)),
            kind @ (b's' | b'o') => {
                let length = self.u32()? as usize;
                let text = self.text(length)?;
                if kind == b's' { Value::Str(text) } else { Value::ObjectPath(text) }
            }
            b'g' => {
                let length = self.take(1)?[0].into();
                Value::Signature(self.text(length)?)
            }
            b'v' => {
                let length = self.take(1)?[0].into();
                let inner = self.text(length)?;
                if one_type(inner.as_bytes(), 0)? != inner.len() {
                    return Err(bad("a variant of several values"));
                }
                Value::Variant(Box::new(self.value(inner.as_bytes(), depth + 1)?))
            }
            b'a' => {
                let element = &signature[1..];
                let length = self.u32()? as usize;
                self.pad(alignment(element[0]));
                if element == b"y" {
                    return Ok(Value::Bytes(self.take(length)?.to_vec()));
                }
                let end = self.at + length;
                let mut list = Vec::new();
                while self.at < end {
                    list.push(self.value(element, depth + 1)?);
                }
                Value::Array(String::from_utf8_lossy(element).into_owned(), list)
            }
            b'(' | b'{' => {
                self.pad(8);
                let mut inside = &signature[1..signature.len() - 1];
                let mut fields = Vec::new();
                while !inside.is_empty() {
                    let n = one_type(inside, depth)?;
                    fields.push(self.value(&inside[..n], depth + 1)?);
                    inside = &inside[n..];
                }
                if signature[0] == b'(' {
                    Value::Struct(fields)
                } else {
                    let mut fields = fields.into_iter();
                    match (fields.next(), fields.next(), fields.next()) {
                        (Some(k), Some(v), None) => Value::Entry(Box::new(k), Box::new(v)),
                        _ => return Err(bad("an entry that is not a pair")),
                    }
                }
            }
            _ => return Err(bad("an unknown type")),
        })
    }
}

fn encode(message: &Message) -> Vec<u8> {
    let mut body = Writer(Vec::new());
    message.body.iter().for_each(|v| body.value(v));
    let mut w = Writer(vec![b'l', message.kind, message.flags, 1]);
    w.number(&(body.0.len() as u32).to_le_bytes());
    w.number(&message.serial.to_le_bytes());
    let text = |s: &str| (!s.is_empty()).then(|| Value::Str(s.into()));
    let signature = message.signature();
    let fields = [
        (1, (!message.path.is_empty()).then(|| Value::ObjectPath(message.path.clone()))),
        (2, text(&message.interface)),
        (3, text(&message.member)),
        (4, text(&message.error)),
        (5, (message.reply_serial != 0).then_some(Value::U32(message.reply_serial))),
        (6, text(&message.destination)),
        (7, text(&message.sender)),
        (8, (!signature.is_empty()).then_some(Value::Signature(signature))),
    ];
    w.array(b'(', |w| {
        for (code, value) in fields {
            if let Some(value) = value {
                w.pad(8);
                w.0.push(code);
                w.value(&Value::Variant(Box::new(value)));
            }
        }
    });
    w.pad(8);
    w.0.append(&mut body.0);
    w.0
}

/// A whole message, as long as [`length`] says.
fn decode(raw: &[u8]) -> io::Result<Message> {
    let mut r = Reader { raw, at: 12 };
    let mut m = Message {
        kind: raw[1],
        flags: raw[2],
        serial: u32::from_le_bytes(raw[8..12].try_into().unwrap()),
        ..Message::default()
    };
    let Value::Array(_, fields) = r.value(b"a(yv)", 0)? else {
        return Err(bad("no header fields"));
    };
    let mut signature = String::new();
    for field in fields {
        let Value::Struct(pair) = field else { continue };
        let [Value::Byte(code), Value::Variant(value)] = &pair[..] else { continue };
        let text = || value.as_str().unwrap_or("").to_string();
        match code {
            1 => m.path = text(),
            2 => m.interface = text(),
            3 => m.member = text(),
            4 => m.error = text(),
            5 => {
                if let Value::U32(n) = **value {
                    m.reply_serial = n;
                }
            }
            6 => m.destination = text(),
            7 => m.sender = text(),
            8 => signature = text(),
            _ => {}
        }
    }
    r.pad(8);
    let mut rest = signature.as_bytes();
    while !rest.is_empty() {
        let n = one_type(rest, 0)?;
        m.body.push(r.value(&rest[..n], 0)?);
        rest = &rest[n..];
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_comes_back_as_it_was_written() {
        let mut m = Message::call("a.b", "/a/b", "a.b.C", "D");
        m.serial = 7;
        m.sender = ":1.2".into();
        m.body = vec![
            Value::Byte(1),
            Value::strings(["x", "å"]),
            Value::options([
                ("multiple", Value::Bool(true)),
                ("current_folder", Value::Bytes(b"/tmp\0".to_vec())),
                (
                    "filters",
                    Value::Array(
                        "(sa(us))".into(),
                        vec![Value::Struct(vec![
                            Value::Str("Text".into()),
                            Value::Array(
                                "(us)".into(),
                                vec![Value::Struct(vec![
                                    Value::U32(0),
                                    Value::Str("*.txt".into()),
                                ])],
                            ),
                        ])],
                    ),
                ),
            ]),
            Value::Array("x".into(), vec![]),
            Value::I64(-3),
            Value::Double(0.5),
        ];
        assert_eq!(m.signature(), "yasa{sv}axxd");
        let raw = encode(&m);
        assert_eq!(length(raw[..16].try_into().unwrap()).unwrap(), raw.len());
        let back = decode(&raw).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.body[2].option("multiple"), Some(&Value::Bool(true)));
    }

    #[test]
    fn a_broken_message_is_an_error() {
        let mut m = Message::call("a.b", "/a", "a.b", "C");
        m.body = vec![Value::strings(["long enough to be cut"])];
        let raw = encode(&m);
        for end in 16..raw.len() {
            assert!(decode(&raw[..end]).is_err(), "cut at {end}");
        }
        assert_eq!(one_type(b"a{s(ii)}x", 0).unwrap(), 8);
        assert!(one_type(b"(i", 0).is_err());
        assert!(one_type(b"a()", 0).is_err());
        assert!(one_type(&[b'a'; 200], 0).is_err());
    }
}
