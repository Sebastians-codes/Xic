//! Reading values. Nothing is trusted: a size that leaves its container, or
//! a type other than the one asked for, is malformed.

use super::kind;
use crate::Malformed;

/// Values one after another.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

/// One value: its type and body, without the padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value<'a> {
    pub kind: u32,
    pub body: &'a [u8],
}

/// An object's head and its properties, still to be read.
#[derive(Clone, Debug)]
pub struct Object<'a> {
    pub of: u32,
    pub id: u32,
    properties: &'a [u8],
}

fn word(bytes: &[u8], at: usize) -> Result<u32, Malformed> {
    let end = at.checked_add(4).ok_or(Malformed("a size past counting"))?;
    let found = bytes.get(at..end).and_then(|b| b.try_into().ok());
    found.map(u32::from_ne_bytes).ok_or(Malformed("cut short"))
}

fn long(bytes: &[u8]) -> Result<i64, Malformed> {
    let found = bytes.get(..8).and_then(|b| b.try_into().ok());
    found.map(i64::from_ne_bytes).ok_or(Malformed("cut short"))
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The next value, of whatever type.
    pub fn value(&mut self) -> Result<Value<'a>, Malformed> {
        let size = word(self.bytes, 0)? as usize;
        let kind = word(self.bytes, 4)?;
        let rest = &self.bytes[8..];
        let body = rest.get(..size).ok_or(Malformed("a value past its end"))?;
        // The last value of a message may come without its padding.
        self.bytes = rest.get(super::padded(size)..).unwrap_or(&[]);
        Ok(Value { kind, body })
    }

    fn of(&mut self, kind: u32) -> Result<&'a [u8], Malformed> {
        let value = self.value()?;
        match value.kind == kind {
            true => Ok(value.body),
            false => Err(Malformed("a value of another type")),
        }
    }

    pub fn boolean(&mut self) -> Result<bool, Malformed> {
        Ok(word(self.of(kind::BOOL)?, 0)? != 0)
    }

    pub fn id(&mut self) -> Result<u32, Malformed> {
        word(self.of(kind::ID)?, 0)
    }

    pub fn int(&mut self) -> Result<i32, Malformed> {
        Ok(word(self.of(kind::INT)?, 0)? as i32)
    }

    /// An int that counts what follows it, each at least a value long.
    pub fn count(&mut self) -> Result<usize, Malformed> {
        let count = usize::try_from(self.int()?).map_err(|_| Malformed("a negative count"))?;
        match count <= self.bytes.len() / 8 {
            true => Ok(count),
            false => Err(Malformed("a count of more than there is")),
        }
    }

    pub fn long(&mut self) -> Result<i64, Malformed> {
        long(self.of(kind::LONG)?)
    }

    /// Text; `None` where the sender had none to give.
    pub fn string(&mut self) -> Result<Option<&'a str>, Malformed> {
        let value = self.value()?;
        if value.kind == kind::NONE {
            return Ok(None);
        }
        if value.kind != kind::STRING {
            return Err(Malformed("a value of another type"));
        }
        let text = value.body.strip_suffix(&[0]);
        let text = text.ok_or(Malformed("text without its end"))?;
        let text = std::str::from_utf8(text).map_err(|_| Malformed("text that is no UTF-8"))?;
        Ok(Some(text))
    }

    /// The index of a descriptor sent with the message; `None` for none.
    pub fn descriptor(&mut self) -> Result<Option<usize>, Malformed> {
        Ok(usize::try_from(long(self.of(kind::FD)?)?).ok())
    }

    pub fn structure(&mut self) -> Result<Reader<'a>, Malformed> {
        self.of(kind::STRUCT).map(Reader::new)
    }
}

impl<'a> Value<'a> {
    pub fn object(self) -> Result<Object<'a>, Malformed> {
        if self.kind != kind::OBJECT {
            return Err(Malformed("a value of another type"));
        }
        Ok(Object {
            of: word(self.body, 0)?,
            id: word(self.body, 4)?,
            properties: &self.body[8..],
        })
    }

    /// The value, or the default of a choice.
    fn settled(self, kind: u32) -> Result<&'a [u8], Malformed> {
        if self.kind == kind {
            return Ok(self.body);
        }
        if self.kind != kind::CHOICE || word(self.body, 12)? != kind {
            return Err(Malformed("a value of another type"));
        }
        Ok(&self.body[16..])
    }

    /// An id, an int or the first of a choice of either.
    pub fn number(self) -> Result<u32, Malformed> {
        let id = self.settled(kind::ID);
        word(id.or_else(|_| self.settled(kind::INT))?, 0)
    }

    pub fn long(self) -> Result<i64, Malformed> {
        long(self.settled(kind::LONG)?)
    }

    /// Every long of a choice, the default first; one alone is itself.
    pub fn longs(self) -> Result<Vec<i64>, Malformed> {
        let (values, _) = self.settled(kind::LONG)?.as_chunks::<8>();
        Ok(values.iter().map(|&v| i64::from_ne_bytes(v)).collect())
    }

    /// The two numbers of a rectangle or a fraction, or of a choice's first.
    pub fn pair(self) -> Result<(u32, u32), Malformed> {
        let rectangle = self.settled(kind::RECTANGLE);
        let body = rectangle.or_else(|_| self.settled(kind::FRACTION))?;
        Ok((word(body, 0)?, word(body, 4)?))
    }
}

impl<'a> Object<'a> {
    /// All of them, as they came.
    pub(super) fn properties(&self) -> &'a [u8] {
        self.properties
    }

    /// The value of property `key` and its flags, if it is there.
    pub fn property(&self, key: u32) -> Result<Option<(u32, Value<'a>)>, Malformed> {
        let mut left = Reader::new(self.properties);
        while !left.is_empty() {
            let (named, flags) = (word(left.bytes, 0)?, word(left.bytes, 4)?);
            left.bytes = &left.bytes[8..];
            let value = left.value()?;
            if named == key {
                return Ok(Some((flags, value)));
            }
        }
        Ok(None)
    }
}
