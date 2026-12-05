//! Unmarshalling values, from either byte order. Every read is checked: what
//! does not fit is an error, never a panic.

use super::signature::{alignment, first};
use super::{MOST_DEPTH, Malformed};

/// Reads values in the order of their signature.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    little: bool,
}

const SHORT: Malformed = Malformed("ends early");

impl<'a> Reader<'a> {
    /// `bytes` begins where alignment is counted from.
    pub fn new(bytes: &'a [u8], little: bool) -> Self {
        Reader {
            bytes,
            at: 0,
            little,
        }
    }

    pub fn position(&self) -> usize {
        self.at
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn pad(&mut self, to: usize) -> Result<(), Malformed> {
        let next = self.at.next_multiple_of(to);
        let skipped = self.bytes.get(self.at..next).ok_or(SHORT)?;
        if skipped.iter().any(|&b| b != 0) {
            return Err(Malformed("padding is not zero"));
        }
        self.at = next;
        Ok(())
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Malformed> {
        let end = self.at.checked_add(count).ok_or(SHORT)?;
        let taken = self.bytes.get(self.at..end).ok_or(SHORT)?;
        self.at = end;
        Ok(taken)
    }

    pub fn byte(&mut self) -> Result<u8, Malformed> {
        Ok(self.take(1)?[0])
    }

    pub fn uint(&mut self) -> Result<u32, Malformed> {
        self.pad(4)?;
        let word: [u8; 4] = self.take(4)?.try_into().map_err(|_| SHORT)?;
        Ok(match self.little {
            true => u32::from_le_bytes(word),
            false => u32::from_be_bytes(word),
        })
    }

    pub fn int(&mut self) -> Result<i32, Malformed> {
        Ok(self.uint()?.cast_signed())
    }

    pub fn boolean(&mut self) -> Result<bool, Malformed> {
        match self.uint()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Malformed("boolean is neither 0 nor 1")),
        }
    }

    fn text(&mut self, length: usize) -> Result<&'a str, Malformed> {
        let text = self.take(length)?;
        if self.byte()? != 0 || text.contains(&0) {
            return Err(Malformed("string not ended where it says"));
        }
        std::str::from_utf8(text).map_err(|_| Malformed("string is not UTF-8"))
    }

    /// A string or object path.
    pub fn string(&mut self) -> Result<&'a str, Malformed> {
        let length = self.uint()? as usize;
        self.text(length)
    }

    pub fn signature(&mut self) -> Result<&'a str, Malformed> {
        let length = usize::from(self.byte()?);
        self.text(length)
    }

    /// The signature of a variant's value, which follows: one complete type.
    pub fn variant(&mut self) -> Result<&'a str, Malformed> {
        let signature = self.signature()?;
        match first(signature)? {
            (_, "") => Ok(signature),
            _ => Err(Malformed("variant of more than one type")),
        }
    }

    /// The elements of an array of the element type beginning with `code`:
    /// read them until the reader returned is empty.
    pub fn array(&mut self, code: u8) -> Result<Reader<'a>, Malformed> {
        let length = self.uint()? as usize;
        self.pad(alignment(code))?;
        let start = self.at;
        self.take(length)?;
        // Alignment inside is counted from the same start.
        Ok(Reader {
            bytes: &self.bytes[..self.at],
            at: start,
            little: self.little,
        })
    }

    /// Passes over one value of the complete type `signature`.
    pub fn skip(&mut self, signature: &str) -> Result<(), Malformed> {
        self.skipped(signature, 0)
    }

    fn skipped(&mut self, signature: &str, depth: usize) -> Result<(), Malformed> {
        if depth > MOST_DEPTH {
            return Err(Malformed("nested too deep"));
        }
        let code = *signature.as_bytes().first().ok_or(SHORT)?;
        match code {
            b'y' => self.byte().map(drop),
            b'b' | b'i' | b'u' | b'h' => self.uint().map(drop),
            b'n' | b'q' => self.pad(2).and_then(|()| self.take(2).map(drop)),
            b'x' | b't' | b'd' => self.pad(8).and_then(|()| self.take(8).map(drop)),
            b's' | b'o' => self.string().map(drop),
            b'g' => self.signature().map(drop),
            b'v' => {
                let held = self.variant()?;
                self.skipped(held, depth + 1)
            }
            b'a' => {
                let element = &signature[1..];
                let code = *element.as_bytes().first().ok_or(SHORT)?;
                let mut within = self.array(code)?;
                while !within.is_empty() {
                    let before = within.at;
                    within.skipped(element, depth + 1)?;
                    if within.at == before {
                        return Err(Malformed("element of no length"));
                    }
                }
                Ok(())
            }
            b'(' | b'{' => {
                self.pad(8)?;
                let mut rest = &signature[1..signature.len().saturating_sub(1)];
                while !rest.is_empty() {
                    let (one, after) = first(rest)?;
                    self.skipped(one, depth + 1)?;
                    rest = after;
                }
                Ok(())
            }
            _ => Err(Malformed("unknown type")),
        }
    }
}
