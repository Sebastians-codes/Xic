//! HTML and XML taken apart into tags and text, in one pass and without a tree. Nothing is ever
//! wrong with a text: what is no tag is text, and what has no end ends at once.

use std::borrow::Cow;

use super::markup::unescape;

#[derive(Debug, PartialEq, Eq)]
pub enum Token<'a> {
    /// Text between tags, the characters it names put in.
    Text(Cow<'a, str>),
    /// `<name …>`; `empty` for `<name …/>`.
    Open {
        name: Name<'a>,
        attributes: Attributes<'a>,
        empty: bool,
    },
    Close(Name<'a>),
}

/// A tag's name in small letters, without the `svg:` before it.
pub type Name<'a> = Cow<'a, str>;

/// What stands in a tag behind its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attributes<'a>(&'a str);

pub struct Tags<'a> {
    text: &'a str,
    at: usize,
    /// What was looked for up to the end once and isn't there: nothing is to be looked for again
    /// from each of a million places.
    missing: Vec<&'static str>,
    /// The tag behind the text that was answered last.
    ahead: Option<Token<'a>>,
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\t' | b'\r' | 0x0c)
}

fn small(name: &str) -> Name<'_> {
    let name = name.rsplit_once(':').map_or(name, |(_, name)| name);
    if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        Cow::Borrowed(name)
    }
}

impl<'a> Tags<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: 0, missing: Vec::new(), ahead: None }
    }

    fn find(&mut self, from: usize, what: &'static str) -> Option<usize> {
        if self.missing.contains(&what) {
            return None;
        }
        let found = self.text[from..].find(what).map(|at| from + at);
        if found.is_none() {
            self.missing.push(what);
        }
        found
    }

    /// The text up to the end tag of `name`, as it is written, and goes on behind that tag. All
    /// there is when it never ends.
    pub fn raw(&mut self, name: &str) -> &'a str {
        let from = self.at;
        let mut at = from;
        while let Some(end) = self.find(at, "</") {
            let rest = &self.text[end + 2..];
            let ends = rest.get(..name.len()).is_some_and(|it| it.eq_ignore_ascii_case(name))
                && !rest[name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric());
            if ends {
                self.at = self.tag_end(end + 2).1;
                return &self.text[from..end];
            }
            at = end + 2;
        }
        self.at = self.text.len();
        &self.text[from..]
    }

    /// Where the tag that `from` is in ends, and where the text goes on.
    fn tag_end(&mut self, from: usize) -> (usize, usize) {
        let bytes = self.text.as_bytes();
        let mut at = from;
        while let Some(&byte) = bytes.get(at) {
            at += 1;
            match byte {
                b'>' => return (at - 1, at),
                b'=' => {
                    while bytes.get(at).is_some_and(|&byte| is_blank(byte)) {
                        at += 1;
                    }
                    let quote = match bytes.get(at) {
                        Some(b'"') => "\"",
                        Some(b'\'') => "'",
                        _ => continue,
                    };
                    // one that is never closed is a letter like others
                    at = self.find(at + 1, quote).unwrap_or(at) + 1;
                }
                _ => {}
            }
        }
        (bytes.len(), bytes.len())
    }

    /// What begins with the `<` at `at`, if it is a tag; `None` in it for what shows nothing.
    fn tag(&mut self, at: usize) -> Option<Option<Token<'a>>> {
        let rest = &self.text[at + 1..];
        let first = *rest.as_bytes().first()?;
        if first == b'!' || first == b'?' {
            let (end, len) = if rest.starts_with("!--") {
                // `<!-->` is a whole one
                (self.find((at + 2).min(self.text.len()), "-->"), 3)
            } else if rest.starts_with("![CDATA[") {
                let from = at + 9;
                let end = self.find(from, "]]>");
                let to = end.unwrap_or(self.text.len());
                self.at = end.map_or(to, |end| end + 3);
                return Some(Some(Token::Text(Cow::Borrowed(&self.text[from..to]))));
            } else {
                (None, 0)
            };
            self.at = match end {
                Some(end) => end + len,
                None => self.find(at, ">").map_or(self.text.len(), |end| end + 1),
            };
            return Some(None);
        }
        let is_close = first == b'/';
        let from = at + 1 + usize::from(is_close);
        let named = &self.text[from..];
        if !named.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let ends = |c: char| !c.is_ascii_alphanumeric() && !matches!(c, ':' | '-' | '_' | '.');
        let name = &named[..named.find(ends).unwrap_or(named.len())];
        let from = from + name.len();
        let (end, next) = self.tag_end(from);
        self.at = next;
        let name = small(name);
        if is_close {
            return Some(Some(Token::Close(name)));
        }
        let inside = &self.text[from..end];
        let (inside, empty) = inside.strip_suffix('/').map_or((inside, false), |it| (it, true));
        Some(Some(Token::Open { name, attributes: Attributes(inside), empty }))
    }
}

impl<'a> Iterator for Tags<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        if self.ahead.is_some() {
            return self.ahead.take();
        }
        let mut from = self.at;
        let mut at = from;
        while let Some(found) = self.text[at..].find('<') {
            let begin = at + found;
            let Some(tag) = self.tag(begin) else {
                at = begin + 1;
                continue;
            };
            if begin > from {
                // what stands before it comes first
                self.ahead = tag;
                return Some(Token::Text(unescape(&self.text[from..begin])));
            }
            if tag.is_some() {
                return tag;
            }
            (from, at) = (self.at, self.at);
        }
        self.at = self.text.len();
        (from < self.at).then(|| Token::Text(unescape(&self.text[from..])))
    }
}

impl<'a> Attributes<'a> {
    /// Each with its name as it is written, and its value the same way: `&amp;` and all.
    pub fn each(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
            if rest.is_empty() {
                return None;
            }
            // a name has at least one letter, whichever: so every step goes on
            let first = rest.chars().next().map_or(0, char::len_utf8);
            let ends = |c: char| c.is_ascii_whitespace() || matches!(c, '=' | '/');
            let end = rest[first..].find(ends).map_or(rest.len(), |end| first + end);
            let (name, after) = rest.split_at(end);
            let Some(value) = after.trim_ascii_start().strip_prefix('=') else {
                rest = after;
                return Some((name, ""));
            };
            let value = value.trim_ascii_start();
            let quoted = value.strip_prefix(['"', '\'']).and_then(|inside| {
                let quote = char::from(value.as_bytes()[0]);
                inside.split_once(quote)
            });
            let (value, after) = quoted.unwrap_or_else(|| {
                value.split_at(value.find(|c: char| c.is_ascii_whitespace()).unwrap_or(value.len()))
            });
            rest = after;
            Some((name, value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tags and text the short way: `<a href=x>`, `</a>`, and the text itself.
    fn short(text: &str) -> String {
        let mut out = String::new();
        for token in Tags::new(text) {
            match token {
                Token::Text(text) => out += &format!("[{text}]"),
                Token::Close(name) => out += &format!("</{name}>"),
                Token::Open { name, attributes, empty } => {
                    out += &format!("<{name}");
                    attributes.each().for_each(|(name, value)| out += &format!(" {name}={value}"));
                    out += if empty { "/>" } else { ">" };
                }
            }
        }
        out
    }

    #[test]
    fn tags_and_text_come_in_their_order() {
        for (text, expected) in [
            ("a<b>c</b>d", "[a]<b>[c]</b>[d]"),
            ("<P Class=big id='x y' hidden>", "<p Class=big id=x y hidden=>"),
            ("<img src=\"a>b.png\"/>", "<img src=a>b.png/>"),
            ("<a href=http://x.org/a/>b", "<a href=http://x.org/a/>[b]"),
            ("<svg:image xlink:href = 'x' />", "<image xlink:href=x/>"),
            ("&lt;b&gt; &amp;amp; caf&#233;", "[<b> &amp; café]"),
            ("a<!-- <b> -->c<!DOCTYPE html><?xml version='1'?>d", "[a][c][d]"),
            ("<![CDATA[a<b&amp;]]>c", "[a<b&amp;][c]"),
        ] {
            assert_eq!(short(text), expected, "{text}");
        }
    }

    #[test]
    fn what_is_broken_is_text_or_ends_at_once() {
        for (text, expected) in [
            ("1 < 2 <3 & 4", "[1 < 2 <3 & 4]"),
            ("<", "[<]"),
            ("a</", "[a</]"),
            ("a<b", "[a]<b>"),
            ("<a href=\"x>text</a> it's", "<a href=\"x>[text]</a>[ it's]"),
            ("a<!-- b > c", "[a][ c]"),
            ("a<!-- b", "[a]"),
            ("a<![CDATA[b", "[a][b]"),
            ("<a = = b>c", "<a ==b>[c]"),
            ("<!-->a", "[a]"),
        ] {
            assert_eq!(short(text), expected, "{text}");
        }
    }

    #[test]
    fn a_script_is_one_piece() {
        let mut tags = Tags::new("<script>if (a<b) '</p>'</SCRIPT >x<style>never ends</p>");
        tags.next();
        assert_eq!(tags.raw("script"), "if (a<b) '</p>'");
        assert_eq!(tags.next(), Some(Token::Text("x".into())));
        tags.next();
        assert_eq!(tags.raw("style"), "never ends</p>");
        assert_eq!(tags.next(), None);
    }

    #[test]
    fn nothing_is_looked_for_over_and_over() {
        let begun = std::time::Instant::now();
        for piece in
            ["<", "<!--", "<a b=\"", "<a b='", "<![CDATA[", "</", "<a b= ", "<?", "&", "<a/"]
        {
            let text = piece.repeat(300_000);
            assert!(Tags::new(&text).count() < 1_000_000);
        }
        assert!(begun.elapsed() < std::time::Duration::from_secs(20), "{:?}", begun.elapsed());
    }
}
