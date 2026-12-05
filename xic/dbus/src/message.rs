//! A message: its fixed beginning, the header fields and the body.

use super::read::Reader;
use super::signature::first;
use super::write::Writer;
use super::{MOST_MESSAGE, Malformed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Call,
    Return,
    Error,
    Signal,
}

/// Do not answer.
pub const NO_REPLY: u8 = 1;

/// A message as it is read or to be written; fields it lacks are empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub kind: Kind,
    pub flags: u8,
    pub serial: u32,
    pub reply_serial: Option<u32>,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub destination: String,
    pub sender: String,
    /// The body's types.
    pub signature: String,
    /// How many descriptors come with it.
    pub descriptors: u32,
    pub body: Vec<u8>,
    /// The body's byte order; what we write is little-endian.
    pub big: bool,
}

/// The header fields, by the numbers the protocol gives them.
mod field {
    pub const PATH: u8 = 1;
    pub const INTERFACE: u8 = 2;
    pub const MEMBER: u8 = 3;
    pub const ERROR_NAME: u8 = 4;
    pub const REPLY_SERIAL: u8 = 5;
    pub const DESTINATION: u8 = 6;
    pub const SENDER: u8 = 7;
    pub const SIGNATURE: u8 = 8;
    pub const UNIX_FDS: u8 = 9;
}

impl Message {
    /// A method call, to be given a serial when sent.
    pub fn call(destination: &str, path: &str, interface: &str, member: &str) -> Self {
        Message {
            destination: destination.into(),
            path: path.into(),
            interface: interface.into(),
            member: member.into(),
            ..Message::default()
        }
    }

    /// Gives it a body of the types `signature`, written by `fill`.
    pub fn with(mut self, signature: &str, fill: impl FnOnce(&mut Writer)) -> Self {
        let mut body = Writer::default();
        fill(&mut body);
        self.signature = signature.into();
        self.body = body.bytes;
        self
    }

    /// Reads the body.
    pub fn arguments(&self) -> Reader<'_> {
        Reader::new(&self.body, !self.big)
    }

    /// Its bytes on the wire.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        let kind = match self.kind {
            Kind::Call => 1,
            Kind::Return => 2,
            Kind::Error => 3,
            Kind::Signal => 4,
        };
        let order = if self.big { b'B' } else { b'l' };
        out.bytes.extend_from_slice(&[order, kind, self.flags, 1]);
        out.uint(self.body.len() as u32);
        out.uint(self.serial);
        out.array(8, |out| self.fields(out));
        out.pad(8);
        out.bytes.extend_from_slice(&self.body);
        out.bytes
    }

    fn fields(&self, out: &mut Writer) {
        let mut text = |code: u8, kind: &str, value: &str| {
            if !value.is_empty() {
                out.structure(|out| {
                    out.byte(code);
                    out.variant(kind, |out| match kind {
                        "g" => out.signature(value),
                        _ => out.string(value),
                    });
                });
            }
        };
        text(field::PATH, "o", &self.path);
        text(field::DESTINATION, "s", &self.destination);
        text(field::INTERFACE, "s", &self.interface);
        text(field::MEMBER, "s", &self.member);
        text(field::ERROR_NAME, "s", &self.error);
        text(field::SENDER, "s", &self.sender);
        text(field::SIGNATURE, "g", &self.signature);
        let counted = (self.descriptors > 0).then_some(self.descriptors);
        let numbers = [
            (field::REPLY_SERIAL, self.reply_serial),
            (field::UNIX_FDS, counted),
        ];
        for (code, value) in numbers {
            if let Some(value) = value {
                out.structure(|out| {
                    out.byte(code);
                    out.variant("u", |out| out.uint(value));
                });
            }
        }
    }
}

/// How long the message beginning `bytes` is, once enough of it is there to
/// say.
pub fn length(bytes: &[u8]) -> Result<Option<usize>, Malformed> {
    let Some(start) = bytes.get(..16) else {
        return Ok(None);
    };
    let little = match start[0] {
        b'l' => true,
        b'B' => false,
        _ => return Err(Malformed("unknown byte order")),
    };
    let mut reader = Reader::new(start, little);
    reader.byte()?;
    let (_, _, version) = (reader.byte()?, reader.byte()?, reader.byte()?);
    if version != 1 {
        return Err(Malformed("unknown protocol version"));
    }
    let body = reader.uint()? as usize;
    reader.uint()?;
    let fields = reader.uint()? as usize;
    if body > MOST_MESSAGE || fields > MOST_MESSAGE {
        return Err(Malformed("message too long"));
    }
    let whole = (16 + fields).next_multiple_of(8) + body;
    match whole > MOST_MESSAGE {
        true => Err(Malformed("message too long")),
        false => Ok(Some(whole)),
    }
}

/// Reads the message `bytes` holds, which `length` measured.
pub fn parse(bytes: &[u8]) -> Result<Message, Malformed> {
    if length(bytes)? != Some(bytes.len()) {
        return Err(Malformed("not one whole message"));
    }
    let little = bytes[0] == b'l';
    let mut reader = Reader::new(bytes, little);
    reader.byte()?;
    let kind = match reader.byte()? {
        1 => Kind::Call,
        2 => Kind::Return,
        3 => Kind::Error,
        4 => Kind::Signal,
        _ => return Err(Malformed("unknown message type")),
    };
    let mut message = Message {
        kind,
        flags: reader.byte()?,
        big: !little,
        ..Message::default()
    };
    reader.byte()?;
    let body = reader.uint()? as usize;
    message.serial = reader.uint()?;
    let mut fields = reader.array(b'(')?;
    while !fields.is_empty() {
        read_field(&mut fields, &mut message)?;
    }
    reader.pad(8)?;
    let start = reader.position();
    if bytes.len() - start != body {
        return Err(Malformed("body of another length"));
    }
    message.body = bytes[start..].to_vec();
    complete(&message)?;
    Ok(message)
}

fn read_field(fields: &mut Reader<'_>, message: &mut Message) -> Result<(), Malformed> {
    fields.pad(8)?;
    let code = fields.byte()?;
    let kind = fields.variant()?;
    let expected = match code {
        field::PATH => "o",
        field::SIGNATURE => "g",
        field::REPLY_SERIAL | field::UNIX_FDS => "u",
        field::INTERFACE | field::MEMBER | field::ERROR_NAME => "s",
        field::DESTINATION | field::SENDER => "s",
        // Fields added later are passed over.
        _ => return fields.skip(kind),
    };
    if kind != expected {
        return Err(Malformed("header field of the wrong type"));
    }
    match code {
        field::PATH => message.path = fields.string()?.into(),
        field::INTERFACE => message.interface = fields.string()?.into(),
        field::MEMBER => message.member = fields.string()?.into(),
        field::ERROR_NAME => message.error = fields.string()?.into(),
        field::REPLY_SERIAL => message.reply_serial = Some(fields.uint()?),
        field::DESTINATION => message.destination = fields.string()?.into(),
        field::SENDER => message.sender = fields.string()?.into(),
        field::SIGNATURE => message.signature = fields.signature()?.into(),
        _ => message.descriptors = fields.uint()?,
    }
    Ok(())
}

/// Checks the fields its kind needs, and that the body is what the signature
/// says.
fn complete(message: &Message) -> Result<(), Malformed> {
    let missing = match message.kind {
        Kind::Call => message.path.is_empty() || message.member.is_empty(),
        Kind::Signal => {
            message.path.is_empty() || message.member.is_empty() || message.interface.is_empty()
        }
        Kind::Return => message.reply_serial.is_none(),
        Kind::Error => message.reply_serial.is_none() || message.error.is_empty(),
    };
    if missing || message.serial == 0 {
        return Err(Malformed("a field it needs is missing"));
    }
    let mut body = message.arguments();
    let mut rest = message.signature.as_str();
    while !rest.is_empty() {
        let (one, after) = first(rest)?;
        body.skip(one)?;
        rest = after;
    }
    match body.is_empty() {
        true => Ok(()),
        false => Err(Malformed("more body than its signature")),
    }
}
