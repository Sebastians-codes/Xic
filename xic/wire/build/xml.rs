//! Our minimal XML parser for the vendored protocol specs: elements and
//! attributes. Declarations, comments, CDATA and text are skipped. It does not
//! know what a protocol is (see `model.rs`), and it supports no DTDs.

use std::fmt;

/// Nesting limit, so hostile input cannot overflow the stack on drop.
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub message: &'static str,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Parses a document and returns its root element.
pub fn parse(source: &str) -> Result<Element, Error> {
    let mut parser = Parser { source, at: 0 };
    let mut open: Vec<Element> = Vec::new();
    let mut root = None;
    loop {
        parser.text(open.is_empty())?;
        if parser.rest().is_empty() {
            break;
        }
        if parser.skip_markup()? {
            continue;
        }
        if parser.eat("</") {
            let element = parser.end_tag(&mut open)?;
            close(element, &mut open, &mut root);
            continue;
        }
        if open.is_empty() && root.is_some() {
            return Err(parser.error("a second root element"));
        }
        let (element, empty) = parser.start_tag()?;
        if empty {
            close(element, &mut open, &mut root);
        } else if open.len() == MAX_DEPTH {
            return Err(parser.error("elements nested too deeply"));
        } else {
            open.push(element);
        }
    }
    if !open.is_empty() {
        return Err(parser.error("unclosed element"));
    }
    root.ok_or_else(|| parser.error("no root element"))
}

fn close(element: Element, open: &mut [Element], root: &mut Option<Element>) {
    match open.last_mut() {
        Some(parent) => parent.children.push(element),
        None => *root = Some(element),
    }
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn error(&self, message: &'static str) -> Error {
        let before = &self.source.as_bytes()[..self.at];
        let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
        Error { line, message }
    }

    fn eat(&mut self, token: &str) -> bool {
        let found = self.rest().starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn skip_space(&mut self) -> bool {
        let trimmed = self.rest().trim_ascii_start();
        let skipped = self.rest().len() - trimmed.len();
        self.at += skipped;
        skipped > 0
    }

    /// Skips text up to the next `<`. Outside the root only space is text.
    fn text(&mut self, outside: bool) -> Result<(), Error> {
        let length = self.rest().find('<').unwrap_or(self.rest().len());
        if outside && !self.rest()[..length].trim_ascii().is_empty() {
            return Err(self.error("text outside the root element"));
        }
        self.at += length;
        Ok(())
    }

    /// Skips a declaration, comment or CDATA section if one starts here.
    fn skip_markup(&mut self) -> Result<bool, Error> {
        for (start, end, unterminated) in [
            ("<?", "?>", "unterminated <?"),
            ("<!--", "-->", "unterminated comment"),
            ("<![CDATA[", "]]>", "unterminated CDATA"),
        ] {
            if self.eat(start) {
                let found = self.rest().find(end);
                let length = found.ok_or_else(|| self.error(unterminated))?;
                self.at += length + end.len();
                return Ok(true);
            }
        }
        if self.rest().starts_with("<!") {
            return Err(self.error("unsupported <! markup"));
        }
        Ok(false)
    }

    fn name(&mut self) -> Result<&'a str, Error> {
        let rest = self.rest();
        let is_name = |c: char| c.is_ascii_alphanumeric() || "_-.:".contains(c);
        let length = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
        if length == 0 {
            return Err(self.error("expected a name"));
        }
        self.at += length;
        Ok(&rest[..length])
    }

    /// Parses `name attr="v" ... >` or `... />` after a `<`.
    fn start_tag(&mut self) -> Result<(Element, bool), Error> {
        if !self.eat("<") {
            return Err(self.error("expected <"));
        }
        let mut element = Element {
            name: self.name()?.to_owned(),
            attributes: Vec::new(),
            children: Vec::new(),
        };
        loop {
            let spaced = self.skip_space();
            if self.eat("/>") {
                return Ok((element, true));
            }
            if self.eat(">") {
                return Ok((element, false));
            }
            if !spaced {
                return Err(self.error("malformed tag"));
            }
            let (name, value) = self.attribute()?;
            if element.attribute(name).is_some() {
                return Err(self.error("duplicate attribute"));
            }
            element.attributes.push((name.to_owned(), value));
        }
    }

    fn attribute(&mut self) -> Result<(&'a str, String), Error> {
        let name = self.name()?;
        self.skip_space();
        if !self.eat("=") {
            return Err(self.error("attribute without ="));
        }
        self.skip_space();
        let quote = if self.eat("\"") {
            '"'
        } else if self.eat("'") {
            '\''
        } else {
            return Err(self.error("attribute value without quotes"));
        };
        let found = self.rest().find(quote);
        let length = found.ok_or_else(|| self.error("unterminated attribute value"))?;
        let raw = &self.rest()[..length];
        if raw.contains('<') {
            return Err(self.error("< in an attribute value"));
        }
        let value = unescape(raw).ok_or_else(|| self.error("unknown entity"))?;
        self.at += length + 1;
        Ok((name, value))
    }

    /// Parses `name >` after a `</` and pops the element it closes.
    fn end_tag(&mut self, open: &mut Vec<Element>) -> Result<Element, Error> {
        let name = self.name()?;
        self.skip_space();
        if !self.eat(">") {
            return Err(self.error("malformed end tag"));
        }
        match open.pop() {
            Some(element) if element.name == name => Ok(element),
            _ => Err(self.error("mismatched end tag")),
        }
    }
}

/// Replaces the five predefined entities; `None` for any other `&`.
fn unescape(raw: &str) -> Option<String> {
    const ENTITIES: [(&str, char); 5] = [
        ("lt;", '<'),
        ("gt;", '>'),
        ("amp;", '&'),
        ("quot;", '"'),
        ("apos;", '\''),
    ];
    let mut parts = raw.split('&');
    let mut value = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (entity, c) = ENTITIES.iter().find(|(e, _)| part.starts_with(e))?;
        value.push(*c);
        value.push_str(&part[entity.len()..]);
    }
    Some(value)
}
