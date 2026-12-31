//! A file's bytes as lines of text.

use std::ops::Range;

/// How many bytes of a file are read as text at most.
pub const MOST: usize = 64 << 20;

/// How far a tab reaches.
pub const TAB: i32 = 4;

#[derive(Debug, Default)]
pub struct Text {
    text: String,
    lines: Vec<Range<u32>>,
    /// What it was written in, where that isn't UTF-8.
    pub encoding: Option<&'static str>,
    /// Columns no line is wider than.
    pub widest: i32,
}

impl Text {
    pub fn new(text: String) -> Self {
        let (mut lines, mut from, mut widest) = (Vec::with_capacity(text.len() / 32), 0, 0);
        let mut end = |range: Range<usize>| {
            let line = &text.as_bytes()[range.clone()];
            let kept = range.end - usize::from(line.last() == Some(&b'\r'));
            let tabs = line.iter().filter(|&&b| b == b'\t').count();
            // a character has no more columns than bytes
            widest = widest.max(line.len() + tabs * (TAB as usize - 1));
            lines.push(range.start as u32..kept as u32);
        };
        for (at, _) in text.bytes().enumerate().filter(|&(_, b)| b == b'\n') {
            end(from..at);
            from = at + 1;
        }
        if from < text.len() {
            end(from..text.len());
        }
        Self { lines, encoding: None, widest: i32::try_from(widest).unwrap_or(i32::MAX), text }
    }

    /// `bytes` is a file from its start, which may be cut off anywhere.
    pub fn read(bytes: Vec<u8>) -> Self {
        let wide = |of: fn([u8; 2]) -> u16| {
            let units = bytes[2..].as_chunks::<2>().0.iter().map(|&pair| of(pair));
            char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
        };
        let (text, encoding) = match &bytes[..] {
            [0xff, 0xfe, ..] => (wide(u16::from_le_bytes), Some("UTF-16")),
            [0xfe, 0xff, ..] => (wide(u16::from_be_bytes), Some("UTF-16")),
            _ => match String::from_utf8(bytes) {
                Ok(text) => (text, None),
                Err(error) => odd(error.into_bytes()),
            },
        };
        let text = match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        };
        Self { encoding, ..Self::new(text) }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// A line without its line break; empty when there is none of that number.
    pub fn line(&self, at: usize) -> &str {
        let range = self.lines.get(at).map_or(0..0, |r| r.start as usize..r.end as usize);
        &self.text[range]
    }

    pub fn all(&self) -> &str {
        &self.text
    }
}

/// Text with bytes that aren't UTF-8: mostly UTF-8 with a slip in it, or an old one-byte text.
fn odd(bytes: Vec<u8>) -> (String, Option<&'static str>) {
    let (mut good, mut bad) = (0, 0);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    if good >= bad {
        return (String::from_utf8_lossy(&bytes).into_owned(), None);
    }
    (bytes.iter().map(|&byte| western(byte)).collect(), Some("Windows-1252"))
}

/// Windows-1252, which has letters where Latin-1 has control characters.
fn western(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..0xa0 => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8]) -> Vec<String> {
        let text = Text::read(bytes.to_vec());
        (0..text.len()).map(|i| text.line(i).to_owned()).collect()
    }

    #[test]
    fn line_breaks_end_lines_and_belong_to_none() {
        assert_eq!(lines(b"a\r\nb\n\nc"), ["a", "b", "", "c"]);
        assert_eq!(lines(b"a\n"), ["a"]);
        assert_eq!(lines(b"\n"), [""]);
        assert!(lines(b"").is_empty());
        assert_eq!(Text::new("a".into()).line(7), "");
    }

    #[test]
    fn it_is_read_in_what_it_was_written_in() {
        assert_eq!(lines(b"\xff\xfeh\0i\0\n\0\xac\x20"), ["hi", "€"]);
        assert_eq!(lines(b"\xfe\xff\0h\0i"), ["hi"]);
        assert_eq!(lines(b"\xef\xbb\xbfhi"), ["hi"]);
        let old = Text::read(b"gr\xfcn \x80 5".to_vec());
        assert_eq!((old.line(0), old.encoding), ("grün € 5", Some("Windows-1252")));
        // cut in the middle of a character
        let cut = Text::read("grün €".as_bytes()[..8].to_vec());
        assert_eq!((cut.line(0), cut.encoding), ("grün \u{fffd}", None));
    }

    #[test]
    fn the_widest_line_is_at_most_as_wide_as_said() {
        assert_eq!(Text::new("ab\n\tab\nabcd".into()).widest, 6);
    }
}
