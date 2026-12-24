//! Protocol tracing (`XIC_DEBUG=protocol`): one readable line per message,
//! decoded from its bytes. It formats only; the caller knows which interface
//! an object has and where the line goes.

use std::collections::VecDeque;
use std::fmt;

use crate::codec::{Args, Error};
use crate::desc::Kind;
use crate::proto::Iface;

/// Whether the value of `XIC_DEBUG`, a comma-separated list, asks for tracing.
pub fn requested(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.split(',').any(|word| word.trim() == "protocol"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Request,
    Event,
}

/// A message as a trace line: `-> wl_surface@5.attach(@9, 0, 0)`, with `->`
/// for events (we send them). Formatting allocates nothing, and any bytes
/// give a line.
#[derive(Debug)]
pub struct Message<'a> {
    pub direction: Direction,
    pub iface: Iface,
    pub object: u32,
    pub opcode: u16,
    pub body: &'a [u8],
}

impl fmt::Display for Message<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (arrow, table) = match self.direction {
            Direction::Request => ("", self.iface.requests()),
            Direction::Event => ("-> ", self.iface.events()),
        };
        write!(f, "{arrow}{}@{}.", self.iface.name(), self.object)?;
        let Some(signature) = table.get(usize::from(self.opcode)) else {
            return write!(f, "<unknown opcode {}>", self.opcode);
        };
        write!(f, "{}(", signature.name)?;
        // Descriptors are not in the bytes, so none are claimed.
        let mut fds = VecDeque::new();
        let mut args = Args::new(self.body, &mut fds);
        for (index, &kind) in signature.args.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            if secret(self.iface, self.direction, signature.name, index) {
                if let Err(error) = args.uint() {
                    return write!(f, "<{error:?}>)");
                }
                f.write_str("_")?;
                continue;
            }
            if let Err(error) = argument(f, kind, &mut args)? {
                return write!(f, "<{error:?}>)");
            }
        }
        match args.finish() {
            Ok(()) => f.write_str(")"),
            Err(error) => write!(f, " <{error:?}>)"),
        }
    }
}

/// Which key was pressed: what is typed, passwords too, must not be read in a
/// log. That one was, and when, still shows.
fn secret(iface: Iface, direction: Direction, name: &str, argument: usize) -> bool {
    iface == Iface::WlKeyboard && direction == Direction::Event && name == "key" && argument == 2
}

/// Writes one argument; the inner result is the decoding's.
fn argument(
    f: &mut fmt::Formatter<'_>,
    kind: Kind,
    args: &mut Args<'_, '_>,
) -> Result<Result<(), Error>, fmt::Error> {
    macro_rules! read {
        ($method:ident) => {
            match args.$method() {
                Ok(value) => value,
                Err(error) => return Ok(Err(error)),
            }
        };
    }
    match kind {
        Kind::Int => write!(f, "{}", read!(int))?,
        Kind::Uint => write!(f, "{}", read!(uint))?,
        Kind::Fixed => write!(f, "{}", f64::from(read!(fixed).0) / 256.0)?,
        Kind::String => match read!(string_opt) {
            Some(text) => write!(f, "{text:?}")?,
            None => f.write_str("nil")?,
        },
        Kind::Object => match read!(object_opt) {
            Some(id) => write!(f, "@{id}")?,
            None => f.write_str("nil")?,
        },
        Kind::NewId => write!(f, "new @{}", read!(new_id))?,
        Kind::AnyNewId => {
            let new = read!(any_new_id);
            // The name comes from the peer: it must not leave the line.
            let name = new.interface.escape_debug();
            write!(f, "new {name} v{} @{}", new.version, new.id)?;
        }
        Kind::Array => write!(f, "array[{}]", read!(array).len())?,
        Kind::Fd => f.write_str("fd")?,
    }
    Ok(Ok(()))
}

#[cfg(test)]
mod tests;
