//! niri config files (a KDL subset): lossless parse, typed views, and the
//! managed writes the settings GUI needs.
//!
//! Two layers:
//! * A **lossless document** ([`Doc`]) keeps the source text and the byte span
//!   of every node. Serializing an untouched document returns the source
//!   byte-for-byte, so comments, formatting and nodes we don't understand are
//!   never dropped. Edits are text surgery on spans ([`Doc::edited`]); only the
//!   spans we replace change.
//! * **Typed views** ([`OutputCfg`], [`Bind`], [`Spawn`], [`Section`]) read the
//!   nodes the GUI cares about (`output`, `binds`, `spawn-at-startup`, `input`,
//!   `blur`, `window-rule`, `layout`, `include`). Everything else stays raw.
//!
//! Writes follow the repo's existing conventions:
//! * `settings.kdl` is a managed include (header "Written by xiq — don't edit"),
//!   written write-if-changed + atomic rename, like `app/picker.rs`'s theme file.
//! * `host.kdl` is a symlink shared with `output-pin.py` / `ws-pin.py`: edits go
//!   through [`edit_host`], which canonicalizes the target, takes the same
//!   `~/.cache/niri-host-config.lock` flock for the whole read-modify-write, and
//!   refuses to overwrite an empty (torn) read.
//!
//! The KDL subset covers what niri configs use: bare/quoted node names, string
//! / number / `true` / `false` / `null` arguments, `key=value` properties,
//! `{ … }` children, `;` terminators, `//` and `/* … */` comments. Constructs
//! outside the subset (e.g. `/-` slashdash) are a parse error — refused, never
//! silently dropped.

// Service layer for the niri settings pages (T3–T6). Built ahead of its
// consumers, so its public API is not yet called from the app.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ values --

/// A KDL argument or property value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// Canonical KDL text for a value we are writing (not used for lossless
    /// round-trips, which keep the original source).
    pub fn to_kdl(&self) -> String {
        match self {
            Value::Str(s) => quote(s),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_float(*f),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".to_string(),
        }
    }
}

/// Quote a string as a KDL double-quoted literal.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Other control chars: knuffel rejects them raw, so escape.
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Render a float keeping a decimal point (niri wants `proportion 1.0`, not
/// `proportion 1`, which it parses as an integer and rejects).
fn format_float(f: f64) -> String {
    let s = format!("{f}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

// ------------------------------------------------------------------- spans --

/// A byte range into a document's source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

/// A parse failure at a byte offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub pos: usize,
    pub msg: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KDL parse error at byte {}: {}", self.pos, self.msg)
    }
}
impl std::error::Error for ParseError {}

// ------------------------------------------------------------------- nodes --

/// One argument (positional value) of a node.
#[derive(Clone, Debug)]
pub struct Arg {
    pub value: Value,
    pub span: Span,
}

/// One `key=value` property of a node.
#[derive(Clone, Debug)]
pub struct Prop {
    pub key: String,
    pub value: Value,
    pub span: Span,
}

/// A KDL node: name, arguments, properties and optional `{ … }` children.
/// `span` covers the whole node (name through `;` or the closing `}`);
/// `block` covers just the `{ … }` including braces, when present.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub args: Vec<Arg>,
    pub props: Vec<Prop>,
    pub children: Vec<Node>,
    pub span: Span,
    pub block: Option<Span>,
}

impl Node {
    pub fn raw<'a>(&self, src: &'a str) -> &'a str {
        self.span.text(src)
    }
    /// First direct child with this name.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|p| p.key == key).map(|p| &p.value)
    }
    /// The `i`-th argument as a string.
    pub fn arg_str(&self, i: usize) -> Option<&str> {
        self.args.get(i).and_then(|a| a.value.as_str())
    }
    /// A single string argument's value (e.g. `mode "…"`, `scale`'s number).
    pub fn arg(&self, i: usize) -> Option<&Value> {
        self.args.get(i).map(|a| &a.value)
    }
}

/// A parsed KDL file. Untouched, it serializes back to its exact source.
#[derive(Clone, Debug)]
pub struct Doc {
    pub src: String,
    pub nodes: Vec<Node>,
}

impl Doc {
    pub fn parse(src: &str) -> Result<Doc, ParseError> {
        let mut p = Parser { src: src.as_bytes(), pos: 0 };
        let nodes = p.nodes(false)?;
        p.trivia()?;
        if p.pos != p.src.len() {
            return Err(p.err("trailing input"));
        }
        Ok(Doc { src: src.to_string(), nodes })
    }

    /// The source text, byte-for-byte (no edits applied).
    pub fn serialize(&self) -> String {
        self.src.clone()
    }

    /// First top-level node with this name.
    pub fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name == name)
    }
    /// All top-level nodes with this name, in source order.
    pub fn nodes_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes.iter().filter(move |n| n.name == name)
    }

    /// Apply non-overlapping text edits and return the new source. An edit
    /// with `start == end` is an insertion at that offset. Edits are applied
    /// from the end backwards so earlier spans stay valid; several insertions
    /// at the same offset land in the order they were given.
    pub fn edited(&self, edits: &[(Span, String)]) -> String {
        let mut es: Vec<(usize, &(Span, String))> = edits.iter().enumerate().collect();
        // Descending by span so earlier offsets stay valid. The index tie-break
        // (descending) reverses same-offset insertions during application, so
        // they end up in push order rather than reversed.
        es.sort_by(|a, b| b.1 .0.start.cmp(&a.1 .0.start).then(b.1 .0.end.cmp(&a.1 .0.end)).then(b.0.cmp(&a.0)));
        let mut out = self.src.clone();
        for (_, (span, text)) in es {
            out.replace_range(span.start..span.end, text);
        }
        out
    }
}

// ------------------------------------------------------------------ parser --

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, msg: &str) -> ParseError {
        ParseError { pos: self.pos, msg: msg.to_string() }
    }
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn at(&self, i: usize) -> Option<u8> {
        self.src.get(i).copied()
    }
    fn eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    /// Skip whitespace and `//` / `/* … */` comments. `/-` (slashdash) is
    /// outside the subset and refused.
    fn trivia(&mut self) -> Result<(), ParseError> {
        loop {
            match self.peek() {
                Some(b) if b.is_ascii_whitespace() => self.pos += 1,
                Some(b'/') if self.at(self.pos + 1) == Some(b'/') => {
                    while let Some(b) = self.peek() {
                        self.pos += 1;
                        if b == b'\n' {
                            break;
                        }
                    }
                }
                Some(b'/') if self.at(self.pos + 1) == Some(b'*') => {
                    self.pos += 2;
                    let mut depth = 1;
                    while depth > 0 {
                        match self.peek() {
                            None => return Err(self.err("unterminated block comment")),
                            Some(b'/') if self.at(self.pos + 1) == Some(b'*') => {
                                depth += 1;
                                self.pos += 2;
                            }
                            Some(b'*') if self.at(self.pos + 1) == Some(b'/') => {
                                depth -= 1;
                                self.pos += 2;
                            }
                            _ => self.pos += 1,
                        }
                    }
                }
                Some(b'/') if self.at(self.pos + 1) == Some(b'-') => {
                    return Err(self.err("slashdash (/-) is outside the supported KDL subset"));
                }
                _ => return Ok(()),
            }
        }
    }

    /// Skip spaces/tabs only (a newline ends a node).
    fn inline_ws(&mut self) {
        while matches!(self.peek(), Some(b' ') | Some(b'\t') | Some(b'\r')) {
            self.pos += 1;
        }
    }

    fn nodes(&mut self, stop_brace: bool) -> Result<Vec<Node>, ParseError> {
        let mut out = Vec::new();
        loop {
            self.trivia()?;
            if self.eof() || (stop_brace && self.peek() == Some(b'}')) {
                break;
            }
            out.push(self.node()?);
        }
        Ok(out)
    }

    fn node(&mut self) -> Result<Node, ParseError> {
        let start = self.pos;
        let name = self.name()?;
        let mut args = Vec::new();
        let mut props = Vec::new();
        let mut block = None;
        loop {
            self.inline_ws();
            match self.peek() {
                None | Some(b'\n') | Some(b';') | Some(b'}') => break,
                Some(b'/') => break, // trailing comment: node ends, comment is trivia
                Some(b'{') => {
                    let bstart = self.pos;
                    self.pos += 1;
                    let children = self.nodes(true)?;
                    if self.peek() != Some(b'}') {
                        return Err(self.err("expected '}'"));
                    }
                    self.pos += 1;
                    block = Some(Span::new(bstart, self.pos));
                    let n = Node { name, args, props, children, span: Span::new(start, self.pos), block };
                    // optional trailing ';'
                    self.inline_ws();
                    let mut n = n;
                    if self.peek() == Some(b';') {
                        self.pos += 1;
                        n.span.end = self.pos;
                    }
                    return Ok(n);
                }
                _ => {
                    let (a, p) = self.arg_or_prop()?;
                    if let Some(a) = a {
                        args.push(a);
                    }
                    if let Some(p) = p {
                        props.push(p);
                    }
                }
            }
        }
        // No children block.
        self.inline_ws();
        let mut end = self.pos;
        if self.peek() == Some(b';') {
            self.pos += 1;
            end = self.pos;
        }
        Ok(Node { name, args, props, children: Vec::new(), span: Span::new(start, end), block })
    }

    fn name(&mut self) -> Result<String, ParseError> {
        match self.peek() {
            Some(b'"') => match self.string()? {
                Value::Str(s) => Ok(s),
                _ => Err(self.err("node name must be a string or identifier")),
            },
            Some(b) if ident_start(b) => Ok(self.ident()),
            _ => Err(self.err("expected a node name")),
        }
    }

    /// Parse one argument or `key=value` property.
    fn arg_or_prop(&mut self) -> Result<(Option<Arg>, Option<Prop>), ParseError> {
        let start = self.pos;
        // A bare identifier followed by '=' is a property key.
        if matches!(self.peek(), Some(b) if ident_start(b)) && !self.looks_numeric() {
            let key = self.ident();
            self.inline_ws();
            if self.peek() == Some(b'=') {
                self.pos += 1;
                self.inline_ws();
                let value = self.value()?;
                let span = Span::new(start, self.pos);
                return Ok((None, Some(Prop { key, value, span })));
            }
            // Bare identifier used as a positional value: a keyword or a string.
            let value = match key.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "null" => Value::Null,
                _ => Value::Str(key),
            };
            let span = Span::new(start, self.pos);
            return Ok((Some(Arg { value, span }), None));
        }
        let value = self.value()?;
        let span = Span::new(start, self.pos);
        Ok((Some(Arg { value, span }), None))
    }

    fn looks_numeric(&self) -> bool {
        match self.peek() {
            Some(b) if b.is_ascii_digit() => true,
            Some(b'-') | Some(b'+') => matches!(self.at(self.pos + 1), Some(d) if d.is_ascii_digit()),
            _ => false,
        }
    }

    fn value(&mut self) -> Result<Value, ParseError> {
        match self.peek() {
            Some(b'"') => self.string(),
            Some(b'#') => self.hash_value(),
            Some(b) if b.is_ascii_digit() || ((b == b'-' || b == b'+') && matches!(self.at(self.pos + 1), Some(d) if d.is_ascii_digit())) => self.number(),
            Some(b) if ident_start(b) => {
                let id = self.ident();
                match id.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(Value::Null),
                    _ => Ok(Value::Str(id)),
                }
            }
            _ => Err(self.err("expected a value")),
        }
    }

    fn hash_value(&mut self) -> Result<Value, ParseError> {
        // #true / #false / #null, or a raw string #"…"# (##"…"## …).
        let mut hashes = 0;
        while self.at(self.pos + hashes) == Some(b'#') {
            hashes += 1;
        }
        if self.at(self.pos + hashes) == Some(b'"') {
            self.pos += hashes + 1;
            let start = self.pos;
            let close = format!("\"{}", "#".repeat(hashes));
            while self.pos < self.src.len() {
                if self.src[self.pos..].starts_with(close.as_bytes()) {
                    let s = std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| self.err("invalid UTF-8"))?.to_string();
                    self.pos += close.len();
                    return Ok(Value::Str(s));
                }
                self.pos += 1;
            }
            return Err(self.err("unterminated raw string"));
        }
        self.pos += hashes;
        let id = self.ident();
        match id.as_str() {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            _ => Err(self.err("expected #true, #false, #null or a raw string")),
        }
    }

    fn string(&mut self) -> Result<Value, ParseError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(self.err("unterminated string")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(Value::Str(out));
                }
                Some(b'\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        Some(b'/') => out.push('/'),
                        Some(b'n') => out.push('\n'),
                        Some(b'r') => out.push('\r'),
                        Some(b't') => out.push('\t'),
                        Some(b'b') => out.push('\u{8}'),
                        Some(b'f') => out.push('\u{c}'),
                        Some(b'u') => {
                            self.pos += 1;
                            if self.peek() != Some(b'{') {
                                return Err(self.err("expected '{' in \\u escape"));
                            }
                            self.pos += 1;
                            let start = self.pos;
                            while matches!(self.peek(), Some(b) if b.is_ascii_hexdigit()) {
                                self.pos += 1;
                            }
                            let hex = std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| self.err("invalid UTF-8"))?;
                            let cp = u32::from_str_radix(hex, 16).map_err(|_| self.err("bad \\u escape"))?;
                            out.push(char::from_u32(cp).ok_or_else(|| self.err("bad codepoint"))?);
                            if self.peek() != Some(b'}') {
                                return Err(self.err("expected '}' in \\u escape"));
                            }
                        }
                        _ => return Err(self.err("bad string escape")),
                    }
                    self.pos += 1;
                }
                Some(_) => {
                    // Consume one UTF-8 char.
                    let start = self.pos;
                    self.pos += 1;
                    while self.pos < self.src.len() && (self.src[self.pos] & 0xC0) == 0x80 {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| self.err("invalid UTF-8"))?);
                }
            }
        }
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.pos;
        if matches!(self.peek(), Some(b'-') | Some(b'+')) {
            self.pos += 1;
        }
        // Radix prefixes.
        if self.peek() == Some(b'0') && matches!(self.at(self.pos + 1), Some(b'x') | Some(b'X') | Some(b'o') | Some(b'O') | Some(b'b') | Some(b'B')) {
            let radix = match self.at(self.pos + 1) {
                Some(b'x') | Some(b'X') => 16,
                Some(b'o') | Some(b'O') => 8,
                _ => 2,
            };
            self.pos += 2;
            let ds = self.pos;
            while matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric() || b == b'_') {
                self.pos += 1;
            }
            let digits: String = std::str::from_utf8(&self.src[ds..self.pos]).map_err(|_| self.err("invalid UTF-8"))?.replace('_', "");
            let neg = self.src[start] == b'-';
            let v = i64::from_str_radix(&digits, radix).map_err(|_| self.err("bad integer"))?;
            return Ok(Value::Int(if neg { -v } else { v }));
        }
        let mut is_float = false;
        while matches!(self.peek(), Some(b) if b.is_ascii_digit() || b == b'_') {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(b) if b.is_ascii_digit() || b == b'_') {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'-') | Some(b'+')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b) if b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| self.err("invalid UTF-8"))?.replace('_', "");
        if is_float {
            text.parse::<f64>().map(Value::Float).map_err(|_| self.err("bad float"))
        } else {
            text.parse::<i64>().map(Value::Int).map_err(|_| self.err("bad integer"))
        }
    }

    fn ident(&mut self) -> String {
        let start = self.pos;
        while matches!(self.peek(), Some(b) if ident_char(b)) {
            self.pos += 1;
        }
        String::from_utf8_lossy(&self.src[start..self.pos]).into_owned()
    }
}

fn ident_start(b: u8) -> bool {
    ident_char(b) && !b.is_ascii_digit()
}
fn ident_char(b: u8) -> bool {
    // Bare identifiers: anything but whitespace, structural punctuation,
    // quotes, comment markers and controls. (Digits allowed inside, not first.)
    b > 0x20
        && !matches!(b, b'{' | b'}' | b'(' | b')' | b'[' | b']' | b';' | b'=' | b'"' | b',' | b'/' | b'\\' | b'#')
        && b != 0x7f
}

// ------------------------------------------------------------- typed views --

/// An output mode: `WxH@Hz` (refresh optional) or automatic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModeSetting {
    Auto,
    Mode(Mode),
}

/// A specific output mode. `refresh` is in Hz (config text uses 3 decimals).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub width: u16,
    pub height: u16,
    pub refresh: Option<f64>,
}

impl Mode {
    /// Parse a config mode string: `2560x1600@165.040`, `1920x1080`, `auto`.
    pub fn parse(s: &str) -> Option<ModeSetting> {
        if s.eq_ignore_ascii_case("auto") {
            return Some(ModeSetting::Auto);
        }
        let (size, refresh) = match s.split_once('@') {
            Some((a, b)) => (a, Some(b)),
            None => (s, None),
        };
        let (w, h) = size.split_once('x')?;
        let width = w.parse().ok()?;
        let height = h.parse().ok()?;
        let refresh = match refresh {
            Some(r) => Some(r.parse::<f64>().ok()?),
            None => None,
        };
        Some(ModeSetting::Mode(Mode { width, height, refresh }))
    }
    /// The config string for a specific mode (refresh at 3 decimals).
    pub fn to_config(&self) -> String {
        match self.refresh {
            Some(r) => format!("{}x{}@{:.3}", self.width, self.height, r),
            None => format!("{}x{}", self.width, self.height),
        }
    }
}

impl ModeSetting {
    pub fn to_config(&self) -> String {
        match self {
            ModeSetting::Auto => "auto".to_string(),
            ModeSetting::Mode(m) => m.to_config(),
        }
    }
}

/// Output transform, counter-clockwise (niri config / IPC spellings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    Normal,
    Rot90,
    Rot180,
    Rot270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl Transform {
    /// From the config string (`normal`, `90`, `flipped-90`, …).
    pub fn from_config(s: &str) -> Option<Transform> {
        Some(match s {
            "normal" => Transform::Normal,
            "90" => Transform::Rot90,
            "180" => Transform::Rot180,
            "270" => Transform::Rot270,
            "flipped" => Transform::Flipped,
            "flipped-90" => Transform::Flipped90,
            "flipped-180" => Transform::Flipped180,
            "flipped-270" => Transform::Flipped270,
            _ => return None,
        })
    }
    pub fn to_config(self) -> &'static str {
        match self {
            Transform::Normal => "normal",
            Transform::Rot90 => "90",
            Transform::Rot180 => "180",
            Transform::Rot270 => "270",
            Transform::Flipped => "flipped",
            Transform::Flipped90 => "flipped-90",
            Transform::Flipped180 => "flipped-180",
            Transform::Flipped270 => "flipped-270",
        }
    }
    /// From the IPC JSON spelling (`Normal`, `90`, `Flipped90`, …).
    pub fn from_json(s: &str) -> Option<Transform> {
        Some(match s {
            "Normal" => Transform::Normal,
            "90" => Transform::Rot90,
            "180" => Transform::Rot180,
            "270" => Transform::Rot270,
            "Flipped" => Transform::Flipped,
            "Flipped90" => Transform::Flipped90,
            "Flipped180" => Transform::Flipped180,
            "Flipped270" => Transform::Flipped270,
            _ => return None,
        })
    }
    pub fn to_json(self) -> &'static str {
        match self {
            Transform::Normal => "Normal",
            Transform::Rot90 => "90",
            Transform::Rot180 => "180",
            Transform::Rot270 => "270",
            Transform::Flipped => "Flipped",
            Transform::Flipped90 => "Flipped90",
            Transform::Flipped180 => "Flipped180",
            Transform::Flipped270 => "Flipped270",
        }
    }
}

/// Variable-refresh-rate setting for an output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vrr {
    pub on: bool,
    pub on_demand: bool,
}

/// The typed view of an `output` node (keyed by make/model/serial or connector).
#[derive(Clone, Debug, PartialEq)]
pub struct OutputCfg {
    pub key: String,
    pub mode: Option<ModeSetting>,
    pub position: Option<(i32, i32)>,
    pub scale: Option<f64>,
    pub transform: Option<Transform>,
    pub off: bool,
    pub vrr: Option<Vrr>,
    pub span: Span,
}

/// Read an `output` node into its typed view.
pub fn output_cfg(node: &Node) -> Option<OutputCfg> {
    if node.name != "output" {
        return None;
    }
    let key = node.arg_str(0)?.to_string();
    let mut cfg = OutputCfg {
        key,
        mode: None,
        position: None,
        scale: None,
        transform: None,
        off: false,
        vrr: None,
        span: node.span,
    };
    for c in &node.children {
        match c.name.as_str() {
            "mode" => cfg.mode = c.arg_str(0).and_then(Mode::parse),
            "position" => {
                let x = c.prop("x").and_then(Value::as_i64);
                let y = c.prop("y").and_then(Value::as_i64);
                if let (Some(x), Some(y)) = (x, y) {
                    cfg.position = Some((x as i32, y as i32));
                }
            }
            "scale" => cfg.scale = c.arg(0).and_then(Value::as_f64),
            "transform" => cfg.transform = c.arg_str(0).and_then(Transform::from_config),
            "off" => cfg.off = true,
            "variable-refresh-rate" => {
                // Presence enables VRR; `on-demand` restricts it to matching windows.
                let on_demand = c.prop("on-demand").and_then(Value::as_bool).unwrap_or(false);
                cfg.vrr = Some(Vrr { on: true, on_demand });
            }
            _ => {}
        }
    }
    Some(cfg)
}

/// One key bind: its key combo, options, and the actions it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    pub key: String,
    pub props: Vec<(String, Value)>,
    pub actions: Vec<BindAction>,
}

/// An action inside a bind (`spawn "sh" "-c" "…"`, `close-window`, …).
#[derive(Clone, Debug, PartialEq)]
pub struct BindAction {
    pub name: String,
    pub args: Vec<Value>,
}

/// Read the binds from a `binds` block.
pub fn binds(node: &Node) -> Vec<Bind> {
    if node.name != "binds" {
        return Vec::new();
    }
    node.children
        .iter()
        .map(|c| Bind {
            key: c.name.clone(),
            props: c.props.iter().map(|p| (p.key.clone(), p.value.clone())).collect(),
            actions: c
                .children
                .iter()
                .map(|a| BindAction { name: a.name.clone(), args: a.args.iter().map(|x| x.value.clone()).collect() })
                .collect(),
        })
        .collect()
}

/// A `spawn-at-startup` entry (command + args).
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub command: Vec<String>,
}

/// All `spawn-at-startup` entries in a document.
pub fn spawns(doc: &Doc) -> Vec<Spawn> {
    doc.nodes_named("spawn-at-startup")
        .map(|n| Spawn { command: n.args.iter().filter_map(|a| a.value.as_str().map(str::to_string)).collect() })
        .collect()
}

/// A generic property-bag view of a section node (`input`, `blur`, `layout`,
/// `window-rule`, …): its arguments, properties and nested children.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub args: Vec<Value>,
    pub props: Vec<(String, Value)>,
    pub children: Vec<Section>,
}

impl Section {
    pub fn child(&self, name: &str) -> Option<&Section> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

/// Read any node as a generic [`Section`].
pub fn section(node: &Node) -> Section {
    Section {
        name: node.name.clone(),
        args: node.args.iter().map(|a| a.value.clone()).collect(),
        props: node.props.iter().map(|p| (p.key.clone(), p.value.clone())).collect(),
        children: node.children.iter().map(section).collect(),
    }
}

/// An `include` directive.
#[derive(Clone, Debug, PartialEq)]
pub struct Include {
    pub path: String,
    pub optional: bool,
}

/// All `include` directives in a document, in source order.
pub fn includes(doc: &Doc) -> Vec<Include> {
    doc.nodes_named("include")
        .filter_map(|n| {
            Some(Include {
                path: n.arg_str(0)?.to_string(),
                optional: n.prop("optional").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

// --------------------------------------------------------------- includes --

/// One config file in the include chain, with its parsed document.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub doc: Doc,
}

/// Read `config` and follow its `include` directives (relative to the including
/// file's directory), depth-first in source order. `optional=true` includes
/// that are missing are skipped; cycles are ignored. This returns the files for
/// provenance/display; it is **not** the merge order — for niri's positional
/// merge (an include's nodes take effect at the include's position) use
/// [`flatten_includes`].
pub fn load_sources(config: &Path) -> io::Result<Vec<Source>> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    fn walk(path: &Path, out: &mut Vec<Source>, seen: &mut Vec<PathBuf>) -> io::Result<()> {
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if seen.contains(&canon) {
            return Ok(());
        }
        seen.push(canon);
        let text = std::fs::read_to_string(path)?;
        let doc = Doc::parse(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?;
        let incs = includes(&doc);
        out.push(Source { path: path.to_path_buf(), doc });
        let dir = path.parent().unwrap_or(Path::new("."));
        for inc in incs {
            let p = dir.join(&inc.path);
            if inc.optional && !p.exists() {
                continue;
            }
            walk(&p, out, seen)?;
        }
        Ok(())
    }
    walk(config, &mut out, &mut seen)?;
    Ok(out)
}

/// A top-level config node with the file it came from, in niri's positional
/// include order (see [`flatten_includes`]).
#[derive(Clone, Debug)]
pub struct FlatNode {
    pub source: PathBuf,
    pub node: Node,
}

/// The effective top-level nodes of `config` and its includes, in the order
/// niri processes them: each `include` is expanded **at its position**, so a
/// file included before the root's `binds` block contributes its binds first
/// and the root's later binds override them. `include` nodes themselves are not
/// emitted. `optional=true` missing includes are skipped; cycles are ignored.
pub fn flatten_includes(config: &Path) -> io::Result<Vec<FlatNode>> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    fn walk(path: &Path, out: &mut Vec<FlatNode>, seen: &mut Vec<PathBuf>) -> io::Result<()> {
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if seen.contains(&canon) {
            return Ok(());
        }
        seen.push(canon);
        let text = std::fs::read_to_string(path)?;
        let doc = Doc::parse(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        for node in &doc.nodes {
            if node.name == "include" {
                let Some(rel) = node.arg_str(0) else { continue };
                let optional = node.prop("optional").and_then(Value::as_bool).unwrap_or(false);
                let p = dir.join(rel);
                if optional && !p.exists() {
                    continue;
                }
                walk(&p, out, seen)?;
            } else {
                out.push(FlatNode { source: path.to_path_buf(), node: node.clone() });
            }
        }
        Ok(())
    }
    walk(config, &mut out, &mut seen)?;
    Ok(out)
}

/// A bind with the file it came from (after merging includes, later wins).
#[derive(Clone, Debug)]
pub struct MergedBind {
    pub bind: Bind,
    pub source: PathBuf,
}

/// Merge binds over positionally-ordered nodes ([`flatten_includes`]): a later
/// `binds` block overrides an earlier bind with the same key (niri ≥ 25.11).
/// First-appearance order is kept; the value and source are the last ones seen.
pub fn merged_binds(nodes: &[FlatNode]) -> Vec<MergedBind> {
    let mut order: Vec<String> = Vec::new();
    let mut map: BTreeMap<String, MergedBind> = BTreeMap::new();
    for f in nodes {
        if f.node.name != "binds" {
            continue;
        }
        for b in binds(&f.node) {
            if !map.contains_key(&b.key) {
                order.push(b.key.clone());
            }
            map.insert(b.key.clone(), MergedBind { bind: b, source: f.source.clone() });
        }
    }
    order.into_iter().filter_map(|k| map.remove(&k)).collect()
}

// ----------------------------------------------------------- host.kdl edit --

/// A per-field change for an output upsert.
#[derive(Clone, Debug, PartialEq)]
pub enum Change<T> {
    /// Leave whatever is there.
    Keep,
    /// Set to this value (insert the child if absent).
    Set(T),
    /// Remove the child if present.
    Clear,
}

impl<T> Change<T> {
    pub fn set(v: T) -> Self {
        Change::Set(v)
    }
}

/// What to change on one output node.
#[derive(Clone, Debug, Default)]
pub struct OutputUpdate {
    pub mode: Option<Change<ModeSetting>>,
    pub position: Option<Change<(i32, i32)>>,
    pub scale: Option<Change<f64>>,
    pub transform: Option<Change<Transform>>,
    /// `Set(true)` ensures `off`; `Set(false)`/`Clear` removes it.
    pub off: Option<Change<bool>>,
    pub vrr: Option<Change<Vrr>>,
}

/// Render the child node text for one output field.
fn field_text(name: &str, u: &OutputUpdate) -> Option<String> {
    match name {
        "mode" => match &u.mode {
            Some(Change::Set(m)) => Some(format!("mode {}", quote(&m.to_config()))),
            _ => None,
        },
        "position" => match &u.position {
            Some(Change::Set((x, y))) => Some(format!("position x={x} y={y}")),
            _ => None,
        },
        "scale" => match &u.scale {
            Some(Change::Set(s)) => Some(format!("scale {}", format_float(*s))),
            _ => None,
        },
        "transform" => match &u.transform {
            Some(Change::Set(t)) => Some(format!("transform {}", quote(t.to_config()))),
            _ => None,
        },
        "off" => match &u.off {
            Some(Change::Set(true)) => Some("off".to_string()),
            _ => None,
        },
        "variable-refresh-rate" => match &u.vrr {
            // VRR is enabled by the node's presence; `on-demand` is a property.
            Some(Change::Set(v)) if v.on => {
                let mut s = "variable-refresh-rate".to_string();
                if v.on_demand {
                    s.push_str(" on-demand=true");
                }
                Some(s)
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_clear(name: &str, u: &OutputUpdate) -> bool {
    match name {
        "mode" => matches!(u.mode, Some(Change::Clear)),
        "position" => matches!(u.position, Some(Change::Clear)),
        "scale" => matches!(u.scale, Some(Change::Clear)),
        "transform" => matches!(u.transform, Some(Change::Clear)),
        "off" => matches!(u.off, Some(Change::Clear) | Some(Change::Set(false))),
        "variable-refresh-rate" => matches!(u.vrr, Some(Change::Clear) | Some(Change::Set(Vrr { on: false, .. }))),
        _ => false,
    }
}

const FIELDS: [&str; 6] = ["mode", "position", "scale", "transform", "off", "variable-refresh-rate"];

/// Pure: return the new `host.kdl` source with one output node upserted.
/// Everything else — other outputs, workspace pins, comments, formatting — is
/// preserved byte-for-byte. The output is keyed by its first string argument
/// (make/model/serial, or a connector name). A missing output is inserted
/// before the workspace pins (or appended).
pub fn upsert_output(doc: &Doc, key: &str, u: &OutputUpdate) -> String {
    let mut edits: Vec<(Span, String)> = Vec::new();
    if let Some(node) = doc.nodes_named("output").find(|n| n.arg_str(0) == Some(key)) {
        let block = match node.block {
            Some(b) => b,
            // `output "x";` with no block: give it one.
            None => {
                let body = render_fields(u);
                let text = format!("output {} {{\n{body}}}", quote(key));
                edits.push((node.span, text));
                return doc.edited(&edits);
            }
        };
        for f in FIELDS {
            let existing = node.child(f);
            if is_clear(f, u) {
                if let Some(c) = existing {
                    edits.push((remove_line_span(&doc.src, c.span), String::new()));
                }
            } else if let Some(text) = field_text(f, u) {
                match existing {
                    Some(c) => edits.push((c.span, text)),
                    None => {
                        let p = block.end - 1; // index of '}'
                        // Start a fresh line unless one already precedes '}',
                        // so the new field can't be absorbed into the previous
                        // child's arguments (e.g. an inline `{ scale 1 }`).
                        let nl = p == 0 || doc.src.as_bytes()[p - 1] != b'\n';
                        let ins = if nl { format!("\n    {text}\n") } else { format!("    {text}\n") };
                        edits.push((Span::new(p, p), ins));
                    }
                }
            }
        }
        doc.edited(&edits)
    } else {
        // New output node.
        let body = render_fields(u);
        let text = format!("output {} {{\n{body}}}\n", quote(key));
        let at = new_output_point(&doc.src);
        edits.push((Span::new(at, at), text));
        doc.edited(&edits)
    }
}

/// The managed child lines for a fresh output node (only `Set` fields).
fn render_fields(u: &OutputUpdate) -> String {
    let mut s = String::new();
    for f in FIELDS {
        if let Some(t) = field_text(f, u) {
            s.push_str(&format!("    {t}\n"));
        }
    }
    s
}

/// Expand a removal to the whole line when the rest of the line is blank, so
/// deleting a child doesn't leave a stray indented empty line. Never eats a
/// trailing comment.
fn remove_line_span(src: &str, span: Span) -> Span {
    let bytes = src.as_bytes();
    let mut start = span.start;
    while start > 0 && bytes[start - 1] != b'\n' {
        if !matches!(bytes[start - 1], b' ' | b'\t' | b'\r') {
            start = span.start; // something else on the line before: keep tight
            break;
        }
        start -= 1;
    }
    let mut end = span.end;
    let mut only_ws = true;
    while end < bytes.len() && bytes[end] != b'\n' {
        if !matches!(bytes[end], b' ' | b'\t' | b'\r') {
            only_ws = false;
            break;
        }
        end += 1;
    }
    if only_ws && end < bytes.len() {
        end += 1; // consume the newline
        Span::new(start, end)
    } else {
        span
    }
}

/// Insert a new output before the workspace-pin comment if present (matching
/// output-pin.py), else before the first `workspace` node, else at the end.
fn new_output_point(src: &str) -> usize {
    // Only match the marker as a whole-line comment, not inside a string.
    for (i, _) in src.match_indices("// Fixed workspaces") {
        let line_start = src[..i].rfind('\n').map(|p| p + 1).unwrap_or(0);
        if src[line_start..i].trim().is_empty() {
            return i;
        }
    }
    if let Ok(doc) = Doc::parse(src) {
        if let Some(w) = doc.node("workspace") {
            return w.span.start;
        }
    }
    src.len()
}

// -------------------------------------------------------------- settings.kdl --

/// The managed `settings.kdl` model. `sections` are property-bag nodes
/// (`input`, `blur`, `layout`, `window-rule`, …) rendered in the order given.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub binds: Vec<Bind>,
    pub spawns: Vec<Spawn>,
    pub sections: Vec<Section>,
}

/// The header every managed settings.kdl carries.
pub const SETTINGS_HEADER: &str = "// Written by xiq (niri settings) — don't edit; config.kdl includes it.\n";

/// Deterministic text for a managed settings.kdl from the model.
pub fn render_settings(s: &Settings) -> String {
    let mut out = String::from(SETTINGS_HEADER);
    for sec in &s.sections {
        out.push('\n');
        out.push_str(&render_section(sec, 0));
    }
    if !s.spawns.is_empty() {
        out.push('\n');
        for sp in &s.spawns {
            out.push_str("spawn-at-startup");
            for a in &sp.command {
                out.push(' ');
                out.push_str(&quote(a));
            }
            out.push_str(";\n");
        }
    }
    if !s.binds.is_empty() {
        out.push_str("\nbinds {\n");
        for b in &s.binds {
            out.push_str(&render_bind(b));
        }
        out.push_str("}\n");
    }
    out
}

fn indent(n: usize) -> String {
    "    ".repeat(n)
}

/// Render a [`Section`] to KDL text (public wrapper for building managed files).
pub fn render_section_text(s: &Section) -> String {
    render_section(s, 0)
}

fn render_section(sec: &Section, depth: usize) -> String {
    let mut line = indent(depth);
    line.push_str(&sec.name);
    for a in &sec.args {
        line.push(' ');
        line.push_str(&a.to_kdl());
    }
    for (k, v) in &sec.props {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(&v.to_kdl());
    }
    if sec.children.is_empty() {
        line.push_str(";\n");
        return line;
    }
    line.push_str(" {\n");
    for c in &sec.children {
        line.push_str(&render_section(c, depth + 1));
    }
    line.push_str(&indent(depth));
    line.push_str("}\n");
    line
}

fn render_bind(b: &Bind) -> String {
    let mut line = format!("    {}", b.key);
    for (k, v) in &b.props {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(&v.to_kdl());
    }
    if b.actions.is_empty() {
        line.push_str(";\n");
        return line;
    }
    line.push_str(" { ");
    for a in &b.actions {
        line.push_str(&a.name);
        for arg in &a.args {
            line.push(' ');
            line.push_str(&arg.to_kdl());
        }
        line.push_str("; ");
    }
    line.push_str("}\n");
    line
}

/// Top-level node names xiq regenerates in settings.kdl. Anything else found
/// in an existing settings.kdl (including `include`s) is preserved verbatim.
const MANAGED: [&str; 6] = ["binds", "spawn-at-startup", "input", "blur", "window-rule", "layout"];

/// Build the settings.kdl text from the model, preserving everything in
/// `existing` that xiq does not manage — unmanaged nodes *and* their comments /
/// formatting — verbatim. Managed top-level nodes are regenerated from the
/// model; the rest of the old file is kept byte-for-byte (never silently
/// dropped).
pub fn render_settings_preserving(s: &Settings, existing: Option<&Doc>) -> String {
    let mut cut: Vec<&str> = MANAGED.to_vec();
    for sec in &s.sections {
        cut.push(sec.name.as_str());
    }
    let body = render_settings(s).strip_prefix(SETTINGS_HEADER).unwrap_or("").to_string();
    compose(existing, &cut, &body)
}

/// Render just a `binds { … }` block (empty string when there are no binds).
pub fn render_binds_block(binds: &[Bind]) -> String {
    if binds.is_empty() {
        return String::new();
    }
    let mut out = String::from("binds {\n");
    for b in binds {
        out.push_str(&render_bind(b));
    }
    out.push_str("}\n");
    out
}

/// Compose a managed settings.kdl: the header, then `fragment` (the freshly
/// rendered managed content), then everything in `existing` whose top-level
/// node name is not in `cut` — kept verbatim (comments, formatting, unmanaged
/// nodes and other managed sections alike). The old header is not duplicated.
fn compose(existing: Option<&Doc>, cut: &[&str], fragment: &str) -> String {
    let mut out = String::from(SETTINGS_HEADER);
    out.push_str(fragment);
    if let Some(doc) = existing {
        let edits: Vec<(Span, String)> = doc
            .nodes
            .iter()
            .filter(|n| cut.contains(&n.name.as_str()))
            .map(|n| (n.span, String::new()))
            .collect();
        let mut preserved = doc.edited(&edits);
        if let Some(rest) = preserved.strip_prefix(SETTINGS_HEADER) {
            preserved = rest.to_string();
        }
        let preserved = preserved.trim_matches('\n');
        if !preserved.trim().is_empty() {
            out.push('\n');
            out.push_str(preserved);
            out.push('\n');
        }
    }
    out
}

// ------------------------------------------------------------------ writes --

/// Write `text` to `path` if it differs; `Ok(true)` if it wrote. Atomic:
/// write a temp file beside it, then rename (the `app/picker.rs` pattern).
/// For a regular file (settings.kdl, xiq.kdl). For the host.kdl symlink use
/// [`edit_host`].
pub fn write_if_changed(path: &Path, text: &str) -> io::Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    atomic_write(path, text)?;
    Ok(true)
}

fn atomic_write(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("xiq-tmp");
    std::fs::write(&tmp, text)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// The lock shared with output-pin.py / ws-pin.py.
fn host_lock_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".cache/niri-host-config.lock")
}

/// Read-modify-write `host.kdl` under the shared flock, like the pin scripts.
/// `path` may be a symlink: it is canonicalized so the rename replaces the
/// target, not the link. An existing-but-empty read is refused (a torn file).
/// `edit` gets the current source and returns the new source (or an error).
/// Returns `Ok(true)` if the file changed.
pub fn edit_host<E: Into<Box<dyn std::error::Error + Send + Sync>>>(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<String, E>,
) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let lock = host_lock_path();
    if let Some(parent) = lock.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lf = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&lock)?;
    // Exclusive flock for the whole read-modify-write.
    if unsafe { libc::flock(lf.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        let exists = target.exists();
        let src = if exists { std::fs::read_to_string(&target)? } else { String::new() };
        if exists && src.trim().is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} reads empty; refusing to overwrite", target.display())));
        }
        let new = edit(&src).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if new == src {
            return Ok(false);
        }
        // Preserve the existing mode when replacing.
        let mode = std::fs::metadata(&target).ok().map(|m| m.permissions());
        atomic_write(&target, &new)?;
        if let Some(p) = mode {
            let _ = std::fs::set_permissions(&target, p);
        }
        Ok(true)
    })();
    unsafe { libc::flock(lf.as_raw_fd(), libc::LOCK_UN) };
    result
}

/// Upsert one output in `host.kdl` (locked, atomic, symlink-safe). Pure logic
/// lives in [`upsert_output`]; this is the IO wrapper.
pub fn upsert_host_output(path: &Path, key: &str, u: &OutputUpdate) -> io::Result<bool> {
    edit_host(path, |src| {
        let doc = Doc::parse(src).map_err(|e| e.to_string())?;
        Ok::<_, String>(upsert_output(&doc, key, u))
    })
}

// --------------------------------------------------------------- validate --

/// Validate a config file with `niri validate -c <path>` (read-only). `Ok(())`
/// when niri accepts it; `Err` carries niri's message.
pub fn validate(path: &Path) -> Result<(), String> {
    let out = std::process::Command::new("niri").arg("validate").arg("-c").arg(path).output().map_err(|e| format!("niri validate: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if msg.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { msg };
        Err(if msg.is_empty() { format!("niri validate failed ({})", out.status) } else { msg })
    }
}

/// Write a managed settings.kdl built from `fragment` (regenerating the
/// top-level nodes named in `cut`, preserving everything else), then validate
/// the whole config; on failure restore the previous (last-good) settings.kdl
/// and return the error. niri live-reloads included files, so a successful
/// write applies by itself. Refuses to overwrite an existing settings.kdl that
/// is outside the lossless subset. `niri_dir` holds config.kdl and settings.kdl.
fn apply_managed(niri_dir: &Path, cut: &[&str], fragment: &str) -> Result<(), String> {
    let settings_path = niri_dir.join("settings.kdl");
    let config_path = niri_dir.join("config.kdl");
    let existing = std::fs::read_to_string(&settings_path).ok();
    let existing_doc = match &existing {
        Some(t) => Some(Doc::parse(t).map_err(|e| format!("existing settings.kdl won't parse ({e}); refusing to overwrite"))?),
        None => None,
    };
    let text = compose(existing_doc.as_ref(), cut, fragment);
    write_if_changed(&settings_path, &text).map_err(|e| format!("write settings.kdl: {e}"))?;
    if let Err(e) = validate(&config_path) {
        match &existing {
            Some(prev) => {
                let _ = atomic_write(&settings_path, prev);
            }
            None => {
                let _ = std::fs::remove_file(&settings_path);
            }
        }
        return Err(e);
    }
    Ok(())
}

/// Write the full managed settings.kdl from a [`Settings`] model (validated,
/// last-good restore). Regenerates every managed section the model carries.
pub fn apply_settings(niri_dir: &Path, s: &Settings) -> Result<(), String> {
    let mut cut: Vec<&str> = MANAGED.to_vec();
    for sec in &s.sections {
        cut.push(sec.name.as_str());
    }
    let body = render_settings(s).strip_prefix(SETTINGS_HEADER).unwrap_or("").to_string();
    apply_managed(niri_dir, &cut, &body)
}

/// Write only the `binds` overrides to settings.kdl, preserving every other
/// section (input, blur, layout, spawns, includes …) verbatim. This is what the
/// Keybinds page uses so it never disturbs the other pages' managed content.
pub fn apply_binds(niri_dir: &Path, binds: &[Bind]) -> Result<(), String> {
    apply_managed(niri_dir, &["binds"], &render_binds_block(binds))
}

/// Regenerate the top-level sections named in `cut` from `sections`, preserving
/// every other node in settings.kdl verbatim (validated, last-good restore).
/// The Effects page cuts `blur`/`window-rule`; the Layout page cuts `layout`.
/// Each page only touches its own sections, so they compose.
pub fn apply_sections(niri_dir: &Path, cut: &[&str], sections: &[Section]) -> Result<(), String> {
    let fragment: String = sections.iter().map(|s| render_section(s, 0)).collect();
    apply_managed(niri_dir, cut, &fragment)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = include_str!("../../../dotfiles/niri/config.kdl");
    /// The live host file: only round-tripped, never asserted on, so editing
    /// monitors can't break tests.
    const HOME_LIVE: &str = include_str!("../../../dotfiles/niri/hosts/home.kdl");
    /// A frozen copy of a host file for the typed-value tests.
    const HOME: &str = include_str!("fixtures/home.kdl");
    const CENTUNTU: &str = include_str!("../../../dotfiles/niri/hosts/centuntu.kdl");

    /// A unique temp dir under the build/scratch area (never /tmp, which is RAM
    /// on this machine). Honours CARGO_TARGET_DIR when set.
    fn test_dir(tag: &str) -> PathBuf {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let d = base.join("test-tmp").join(format!("{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_real_files_byte_identical() {
        for (name, src) in [("config", CONFIG), ("home", HOME_LIVE), ("home fixture", HOME), ("centuntu", CENTUNTU)] {
            let doc = Doc::parse(src).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(doc.serialize(), src, "{name} must round-trip byte-for-byte");
        }
    }

    #[test]
    fn parses_the_real_config_structure() {
        let doc = Doc::parse(CONFIG).unwrap();
        // Top-level nodes we care about are present.
        assert!(doc.node("input").is_some());
        assert!(doc.node("layout").is_some());
        assert!(doc.node("blur").is_some());
        assert!(doc.node("binds").is_some());
        assert_eq!(doc.nodes_named("spawn-at-startup").count(), 3);
        // The rules every window goes by; more may follow, as for games.
        assert!(doc.nodes_named("window-rule").count() >= 4);
        let incs = includes(&doc);
        assert_eq!(incs.len(), 3);
        assert_eq!(incs[0].path, "host.kdl");
        assert!(incs[0].optional);
        assert_eq!(incs[1].path, "xiq.kdl");
        assert_eq!(incs[2].path, "settings.kdl");
        assert!(incs[2].optional);
    }

    #[test]
    fn values_and_props() {
        let doc = Doc::parse(CONFIG).unwrap();
        let input = doc.node("input").unwrap();
        let mouse = input.child("mouse").unwrap();
        assert_eq!(mouse.child("accel-profile").unwrap().arg(0).unwrap().as_str(), Some("flat"));
        assert_eq!(mouse.child("accel-speed").unwrap().arg(0).unwrap().as_f64(), Some(0.0));
        let ffm = input.child("focus-follows-mouse").unwrap();
        assert_eq!(ffm.prop("max-scroll-amount").unwrap().as_str(), Some("0%"));
        let blur = doc.node("blur").unwrap();
        assert_eq!(blur.child("passes").unwrap().arg(0).unwrap().as_i64(), Some(3));
        assert_eq!(blur.child("noise").unwrap().arg(0).unwrap().as_f64(), Some(0.03));
        assert_eq!(blur.child("saturation").unwrap().arg(0).unwrap().as_f64(), Some(1.2));
        // A bind with properties and a spawn action.
        let binds_node = doc.node("binds").unwrap();
        let bs = binds(binds_node);
        let vol = bs.iter().find(|b| b.key == "XF86AudioRaiseVolume").unwrap();
        assert_eq!(vol.props.iter().find(|(k, _)| k == "allow-when-locked").unwrap().1.as_bool(), Some(true));
        assert_eq!(vol.actions[0].name, "spawn-sh");
        assert_eq!(vol.actions[0].args[0].as_str(), Some("$HOME/.local/bin/xiq volume up"));
        let wheel = bs.iter().find(|b| b.key == "Mod+WheelScrollDown").unwrap();
        assert_eq!(wheel.props.iter().find(|(k, _)| k == "cooldown-ms").unwrap().1.as_i64(), Some(150));
    }

    #[test]
    fn string_escapes_round_trip_through_value() {
        let doc = Doc::parse(CONFIG).unwrap();
        let wr = doc.nodes_named("window-rule").nth(2).unwrap();
        let excl = wr.child("exclude").unwrap();
        let pat = excl.prop("app-id").unwrap().as_str().unwrap();
        assert_eq!(pat, "^com\\.mitchellh\\.ghostty$");
        assert_eq!(quote(pat), "\"^com\\\\.mitchellh\\\\.ghostty$\"");
    }

    #[test]
    fn host_outputs_typed() {
        let doc = Doc::parse(HOME).unwrap();
        let outs: Vec<OutputCfg> = doc.nodes_named("output").filter_map(output_cfg).collect();
        assert_eq!(outs.len(), 2);
        let edp = outs.iter().find(|o| o.key == "AU Optronics 0xC1A5 0x0000C1A5").unwrap();
        assert_eq!(edp.mode, Some(ModeSetting::Mode(Mode { width: 2560, height: 1600, refresh: Some(165.040) })));
        assert_eq!(edp.position, Some((1706, -1100)));
        assert_eq!(edp.scale, Some(1.0));
        assert!(!edp.off);
        let asus = outs.iter().find(|o| o.key.starts_with("Ancor")).unwrap();
        assert_eq!(asus.position, Some((-214, -1100)));
        assert_eq!(asus.mode, None);
        // Workspace pins are present and untouched by the view.
        assert_eq!(doc.nodes_named("workspace").count(), 10);
    }

    #[test]
    fn mode_parse_and_format() {
        assert_eq!(Mode::parse("2560x1600@165.040"), Some(ModeSetting::Mode(Mode { width: 2560, height: 1600, refresh: Some(165.040) })));
        assert_eq!(Mode::parse("1920x1080"), Some(ModeSetting::Mode(Mode { width: 1920, height: 1080, refresh: None })));
        assert_eq!(Mode::parse("auto"), Some(ModeSetting::Auto));
        assert_eq!(Mode::parse("garbage"), None);
        let m = Mode { width: 2560, height: 1600, refresh: Some(165.04) };
        assert_eq!(m.to_config(), "2560x1600@165.040");
        assert_eq!(Mode { width: 1920, height: 1080, refresh: None }.to_config(), "1920x1080");
    }

    #[test]
    fn transform_spellings() {
        for (cfg, json, t) in [
            ("normal", "Normal", Transform::Normal),
            ("90", "90", Transform::Rot90),
            ("flipped-90", "Flipped90", Transform::Flipped90),
            ("flipped-180", "Flipped180", Transform::Flipped180),
        ] {
            assert_eq!(Transform::from_config(cfg), Some(t));
            assert_eq!(t.to_config(), cfg);
            assert_eq!(Transform::from_json(json), Some(t));
            assert_eq!(t.to_json(), json);
        }
    }

    #[test]
    fn upsert_position_preserves_pins_and_comments() {
        let doc = Doc::parse(HOME).unwrap();
        let u = OutputUpdate { position: Some(Change::Set((100, -200))), ..Default::default() };
        let new = upsert_output(&doc, "Ancor Communications Inc ASUS VG278HV F9LMTF146155", &u);
        // The edited output's position changed.
        let nd = Doc::parse(&new).unwrap();
        let asus = nd.nodes_named("output").filter_map(output_cfg).find(|o| o.key.starts_with("Ancor")).unwrap();
        assert_eq!(asus.position, Some((100, -200)));
        // Everything else is byte-identical: the other output, all 10 pins, comments.
        assert_eq!(nd.nodes_named("workspace").count(), 10);
        assert!(new.contains("// Fixed workspaces 1-10 pinned to monitors"));
        assert!(new.contains("// scale 1 is deliberate"));
        // The eDP output block is unchanged.
        let old_edp = doc.nodes_named("output").find(|n| n.arg_str(0).unwrap().starts_with("AU")).unwrap().raw(&doc.src);
        let new_edp = nd.nodes_named("output").find(|n| n.arg_str(0).unwrap().starts_with("AU")).unwrap().raw(&nd.src);
        assert_eq!(old_edp, new_edp);
        // Only the position line differs.
        assert!(new.contains("position x=100 y=-200"));
        assert!(!new.contains("position x=-214 y=-1100"));
    }

    #[test]
    fn upsert_sets_mode_scale_transform_and_off() {
        let doc = Doc::parse(HOME).unwrap();
        let key = "AU Optronics 0xC1A5 0x0000C1A5";
        let u = OutputUpdate {
            mode: Some(Change::Set(ModeSetting::Mode(Mode { width: 1920, height: 1080, refresh: Some(60.0) }))),
            scale: Some(Change::Set(1.5)),
            transform: Some(Change::Set(Transform::Rot90)),
            off: Some(Change::Set(true)),
            ..Default::default()
        };
        let new = upsert_output(&doc, key, &u);
        let nd = Doc::parse(&new).unwrap();
        let o = nd.nodes_named("output").filter_map(output_cfg).find(|o| o.key == key).unwrap();
        assert_eq!(o.mode, Some(ModeSetting::Mode(Mode { width: 1920, height: 1080, refresh: Some(60.0) })));
        assert_eq!(o.scale, Some(1.5));
        assert_eq!(o.transform, Some(Transform::Rot90));
        assert!(o.off);
        // The hand-written comment inside the file header survives.
        assert!(new.contains("// scale 1 is deliberate"));
        // Pins intact.
        assert_eq!(nd.nodes_named("workspace").count(), 10);
    }

    #[test]
    fn upsert_clear_removes_a_child_cleanly() {
        let doc = Doc::parse(HOME).unwrap();
        let key = "AU Optronics 0xC1A5 0x0000C1A5";
        let u = OutputUpdate { scale: Some(Change::Clear), mode: Some(Change::Clear), ..Default::default() };
        let new = upsert_output(&doc, key, &u);
        let nd = Doc::parse(&new).unwrap();
        let o = nd.nodes_named("output").filter_map(output_cfg).find(|o| o.key == key).unwrap();
        assert_eq!(o.scale, None);
        assert_eq!(o.mode, None);
        assert_eq!(o.position, Some((1706, -1100)), "position kept");
        assert!(!new.contains("scale 1\n"));
        assert_eq!(nd.nodes_named("workspace").count(), 10);
    }

    #[test]
    fn upsert_inserts_a_missing_output_before_pins() {
        let doc = Doc::parse(HOME).unwrap();
        let key = "Dell Inc. DELL U2412M TEST";
        let u = OutputUpdate { position: Some(Change::Set((0, 0))), scale: Some(Change::Set(1.0)), ..Default::default() };
        let new = upsert_output(&doc, key, &u);
        let nd = Doc::parse(&new).unwrap();
        assert_eq!(nd.nodes_named("output").count(), 3);
        let o = nd.nodes_named("output").filter_map(output_cfg).find(|o| o.key == key).unwrap();
        assert_eq!(o.position, Some((0, 0)));
        // New output sits before the workspace pins.
        let out_pos = new.find(key).unwrap();
        let pin_pos = new.find("// Fixed workspaces").unwrap();
        assert!(out_pos < pin_pos);
        assert_eq!(nd.nodes_named("workspace").count(), 10);
    }

    #[test]
    fn upsert_is_idempotent() {
        let doc = Doc::parse(CENTUNTU).unwrap();
        let key = "AU Optronics 0xC1A5 0x0000C1A5";
        let u = OutputUpdate { position: Some(Change::Set((0, 0))), scale: Some(Change::Set(1.5)), ..Default::default() };
        let once = upsert_output(&doc, key, &u);
        let twice = upsert_output(&Doc::parse(&once).unwrap(), key, &u);
        assert_eq!(once, twice, "setting the same values again must not change the file");
    }

    #[test]
    fn upsert_vrr_renders_valid_niri_config() {
        let doc = Doc::parse(HOME).unwrap();
        let key = "AU Optronics 0xC1A5 0x0000C1A5";
        let u = OutputUpdate {
            vrr: Some(Change::Set(Vrr { on: true, on_demand: true })),
            transform: Some(Change::Set(Transform::Flipped90)),
            ..Default::default()
        };
        let new = upsert_output(&doc, key, &u);
        let nd = Doc::parse(&new).unwrap();
        let o = nd.nodes_named("output").filter_map(output_cfg).find(|o| o.key == key).unwrap();
        assert_eq!(o.vrr, Some(Vrr { on: true, on_demand: true }));
        assert_eq!(o.transform, Some(Transform::Flipped90));
        assert!(new.contains("variable-refresh-rate on-demand=true"));
        // Real niri accepts the rendered file (read-only validate).
        let dir = test_dir("vrr");
        let p = dir.join("host.kdl");
        std::fs::write(&p, &new).unwrap();
        assert!(validate(&p).is_ok(), "rendered output block must be valid niri config");
        // Turning VRR off removes the node entirely.
        let off = upsert_output(&nd, key, &OutputUpdate { vrr: Some(Change::Set(Vrr { on: false, on_demand: false })), ..Default::default() });
        assert!(!off.contains("variable-refresh-rate"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merged_binds_later_wins() {
        let root = Doc::parse("binds {\n    Mod+Q { close-window; }\n    Mod+Return { spawn \"a\"; }\n}\n").unwrap();
        let over = Doc::parse("binds {\n    Mod+Q { spawn \"b\"; }\n}\n").unwrap();
        let nodes = vec![
            FlatNode { source: PathBuf::from("config.kdl"), node: root.node("binds").unwrap().clone() },
            FlatNode { source: PathBuf::from("settings.kdl"), node: over.node("binds").unwrap().clone() },
        ];
        let merged = merged_binds(&nodes);
        assert_eq!(merged.len(), 2);
        let q = merged.iter().find(|m| m.bind.key == "Mod+Q").unwrap();
        assert_eq!(q.bind.actions[0].name, "spawn");
        assert_eq!(q.source, PathBuf::from("settings.kdl"));
        // First-appearance order kept: Mod+Q before Mod+Return.
        assert_eq!(merged[0].bind.key, "Mod+Q");
    }

    #[test]
    fn include_merge_is_positional_not_root_first() {
        // Bug D: an include before the root's binds must contribute first, so
        // the root's later binds win (niri positional merge).
        let dir = test_dir("include-order");
        std::fs::write(dir.join("early.kdl"), "binds {\n    Mod+Q { spawn \"early\"; }\n}\n").unwrap();
        let root = dir.join("config.kdl");
        std::fs::write(&root, "include optional=true \"early.kdl\"\nbinds {\n    Mod+Q { close-window; }\n}\n").unwrap();
        let flat = flatten_includes(&root).unwrap();
        // early's binds node comes first (spliced at the include position).
        assert_eq!(flat[0].source, dir.join("early.kdl"));
        assert_eq!(flat[1].source, root);
        let merged = merged_binds(&flat);
        let q = merged.iter().find(|m| m.bind.key == "Mod+Q").unwrap();
        assert_eq!(q.bind.actions[0].name, "close-window", "root's later bind wins");
        assert_eq!(q.source, root);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unicode_escape_does_not_leak_the_brace() {
        // Bug A: \u{41} is 'A', with no trailing '}'.
        let doc = Doc::parse("node \"\\u{41}\"").unwrap();
        assert_eq!(doc.node("node").unwrap().arg(0).unwrap().as_str(), Some("A"));
        let doc2 = Doc::parse("node \"\\u{41}\\u{42}x\"").unwrap();
        assert_eq!(doc2.node("node").unwrap().arg(0).unwrap().as_str(), Some("ABx"));
    }

    #[test]
    fn upsert_into_inline_block_keeps_children_separate_and_ordered() {
        // Bug B + tester quirk: inserting several fields into a one-line block
        // must put each on its own line, in FIELDS order, not absorbed as args.
        let doc = Doc::parse("output \"X\" { scale 1; }\n").unwrap();
        let u = OutputUpdate {
            mode: Some(Change::Set(ModeSetting::Mode(Mode { width: 1920, height: 1080, refresh: Some(60.0) }))),
            position: Some(Change::Set((1, 2))),
            transform: Some(Change::Set(Transform::Rot90)),
            ..Default::default()
        };
        let new = upsert_output(&doc, "X", &u);
        let nd = Doc::parse(&new).unwrap();
        let o = nd.node("output").unwrap();
        // scale stays a single-arg child; the new fields are separate children.
        assert_eq!(o.child("scale").unwrap().args.len(), 1);
        assert!(o.child("mode").is_some());
        assert!(o.child("position").is_some());
        assert!(o.child("transform").is_some());
        let cfg = output_cfg(o).unwrap();
        assert_eq!(cfg.position, Some((1, 2)));
        assert_eq!(cfg.transform, Some(Transform::Rot90));
        // FIELDS order: mode before position before transform.
        let names: Vec<&str> = o.children.iter().map(|c| c.name.as_str()).collect();
        let pos = |n: &str| names.iter().position(|x| *x == n).unwrap();
        assert!(pos("mode") < pos("position") && pos("position") < pos("transform"));
        // An empty block also works.
        let empty = Doc::parse("output \"Y\" {}\n").unwrap();
        let new2 = upsert_output(&empty, "Y", &u);
        let nd2 = Doc::parse(&new2).unwrap();
        let o2 = nd2.node("output").unwrap();
        assert!(o2.child("mode").is_some() && o2.child("position").is_some() && o2.child("transform").is_some());
    }

    #[test]
    fn apply_settings_refuses_an_unparseable_existing_file() {
        // Bug C: existing settings.kdl outside the subset (slashdash is valid
        // niri but refused by our parser) must not be silently regenerated.
        let dir = test_dir("apply-refuse");
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        let settings = dir.join("settings.kdl");
        let hand = "/- cursor {\n    xcursor-size 32\n}\n";
        std::fs::write(&settings, hand).unwrap();
        let s = Settings { binds: vec![Bind { key: "Mod+X".into(), props: vec![], actions: vec![BindAction { name: "screenshot".into(), args: vec![] }] }], ..Default::default() };
        let res = apply_settings(&dir, &s);
        assert!(res.is_err(), "must refuse, not regenerate");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), hand, "hand content left intact");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_render_is_deterministic_and_parses() {
        let s = Settings {
            binds: vec![Bind {
                key: "Mod+Q".into(),
                props: vec![("allow-when-locked".into(), Value::Bool(true))],
                actions: vec![BindAction { name: "close-window".into(), args: vec![] }],
            }],
            spawns: vec![Spawn { command: vec!["sh".into(), "-c".into(), "echo hi".into()] }],
            sections: vec![Section {
                name: "blur".into(),
                args: vec![],
                props: vec![],
                children: vec![
                    Section { name: "passes".into(), args: vec![Value::Int(3)], props: vec![], children: vec![] },
                    Section { name: "noise".into(), args: vec![Value::Float(0.03)], props: vec![], children: vec![] },
                ],
            }],
        };
        let text = render_settings(&s);
        assert_eq!(text, render_settings(&s));
        assert!(text.starts_with(SETTINGS_HEADER));
        let doc = Doc::parse(&text).unwrap();
        assert!(doc.node("binds").is_some());
        assert!(doc.node("blur").is_some());
        assert_eq!(spawns(&doc).len(), 1);
        let bs = binds(doc.node("binds").unwrap());
        assert_eq!(bs[0].key, "Mod+Q");
        assert_eq!(bs[0].actions[0].name, "close-window");
    }

    #[test]
    fn settings_preserve_unmanaged_nodes() {
        let existing = Doc::parse("// a hand note\ncursor {\n    xcursor-size 32\n}\n").unwrap();
        let s = Settings { binds: vec![Bind { key: "Mod+X".into(), props: vec![], actions: vec![BindAction { name: "screenshot".into(), args: vec![] }] }], ..Default::default() };
        let text = render_settings_preserving(&s, Some(&existing));
        assert!(text.contains("cursor {"));
        assert!(text.contains("xcursor-size 32"));
        assert!(text.contains("// a hand note"));
        assert!(text.contains("Mod+X"));
        Doc::parse(&text).unwrap();
    }

    #[test]
    fn settings_preserve_includes_and_regenerate_named_sections() {
        let existing = Doc::parse("include optional=true \"extra.kdl\"\ninput {\n    keyboard {\n        xkb {\n            layout \"us\"\n        }\n    }\n}\n").unwrap();
        let s = Settings {
            sections: vec![Section {
                name: "input".into(),
                args: vec![],
                props: vec![],
                children: vec![Section { name: "mouse".into(), args: vec![], props: vec![("accel-profile".into(), Value::Str("flat".into()))], children: vec![] }],
            }],
            ..Default::default()
        };
        let text = render_settings_preserving(&s, Some(&existing));
        assert!(text.contains("include optional=true \"extra.kdl\""), "include preserved");
        assert!(text.contains("accel-profile=\"flat\""), "new input rendered");
        assert!(!text.contains("layout \"us\""), "old input regenerated, not duplicated");
        let doc = Doc::parse(&text).unwrap();
        assert_eq!(doc.nodes_named("input").count(), 1, "exactly one input node");
        assert_eq!(doc.nodes_named("include").count(), 1);
    }

    #[test]
    fn parse_refuses_slashdash() {
        assert!(Doc::parse("/- node 1\n").is_err());
    }

    #[test]
    fn parse_comments_and_numbers() {
        let src = "// line\n/* block /* nested */ end */\nnode 0x1F 0o17 0b101 1_000 -3 1.5e2 \"s\" #true #null;\n";
        let doc = Doc::parse(src).unwrap();
        assert_eq!(doc.serialize(), src);
        let n = doc.node("node").unwrap();
        assert_eq!(n.args[0].value, Value::Int(31));
        assert_eq!(n.args[1].value, Value::Int(15));
        assert_eq!(n.args[2].value, Value::Int(5));
        assert_eq!(n.args[3].value, Value::Int(1000));
        assert_eq!(n.args[4].value, Value::Int(-3));
        assert_eq!(n.args[5].value, Value::Float(150.0));
        assert_eq!(n.args[6].value, Value::Str("s".into()));
        assert_eq!(n.args[7].value, Value::Bool(true));
        assert_eq!(n.args[8].value, Value::Null);
    }

    #[test]
    fn validate_accepts_good_and_rejects_bad() {
        // Uses the real `niri validate` (read-only) on temp candidate files.
        let dir = test_dir("validate");
        let good = dir.join("good.kdl");
        let bad = dir.join("bad.kdl");
        std::fs::write(&good, "binds {\n    Mod+Q { close-window; }\n}\n").unwrap();
        std::fs::write(&bad, "binds {\n    Mod+Q { close-window;\n").unwrap(); // unbalanced
        assert!(validate(&good).is_ok(), "good config should validate");
        assert!(validate(&bad).is_err(), "bad config should fail");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_if_changed_is_atomic_and_idempotent() {
        let dir = test_dir("write");
        let p = dir.join("settings.kdl");
        assert!(write_if_changed(&p, "a\n").unwrap());
        assert!(!write_if_changed(&p, "a\n").unwrap(), "same content: no write");
        assert!(write_if_changed(&p, "b\n").unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "b\n");
        assert!(!p.with_extension("xiq-tmp").exists(), "temp file cleaned up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_host_writes_the_symlink_target_and_keeps_pins() {
        let dir = test_dir("host");
        let target = dir.join("home.kdl");
        std::fs::write(&target, HOME).unwrap();
        let link = dir.join("host.kdl");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let key = "Ancor Communications Inc ASUS VG278HV F9LMTF146155";
        let u = OutputUpdate { position: Some(Change::Set((5, 6))), ..Default::default() };
        assert!(upsert_host_output(&link, key, &u).unwrap(), "first write changes");
        // The symlink itself is untouched; the target got the edit.
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let text = std::fs::read_to_string(&target).unwrap();
        assert!(text.contains("position x=5 y=6"));
        assert_eq!(Doc::parse(&text).unwrap().nodes_named("workspace").count(), 10);
        assert!(text.contains("// Fixed workspaces"));
        // Idempotent: same values again -> no write.
        assert!(!upsert_host_output(&link, key, &u).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_host_refuses_an_empty_read() {
        let dir = test_dir("host-empty");
        let target = dir.join("host.kdl");
        std::fs::write(&target, "").unwrap(); // exists but torn/empty
        let res = edit_host(&target, |src| Ok::<_, String>(format!("{src}output \"x\" {{}}\n")));
        assert!(res.is_err(), "must refuse to overwrite an empty existing file");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "", "left untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_settings_restores_last_good_on_validation_failure() {
        let dir = test_dir("apply");
        // A config that includes settings.kdl but is itself invalid, so niri
        // validate always fails -> apply_settings must restore the prior file.
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\nthis is {{{ not valid\n").unwrap();
        let settings = dir.join("settings.kdl");
        let last_good = "// Written by xiq (niri settings) — don't edit; config.kdl includes it.\n\nbinds {\n    Mod+Q { close-window; }\n}\n";
        std::fs::write(&settings, last_good).unwrap();
        let s = Settings { binds: vec![Bind { key: "Mod+X".into(), props: vec![], actions: vec![BindAction { name: "screenshot".into(), args: vec![] }] }], ..Default::default() };
        let res = apply_settings(&dir, &s);
        assert!(res.is_err(), "validation of the broken config must fail");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), last_good, "last-good content restored");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_settings_writes_and_validates_a_good_config() {
        let dir = test_dir("apply-good");
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        let s = Settings {
            binds: vec![Bind { key: "Mod+Q".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] }],
            sections: vec![Section { name: "blur".into(), args: vec![], props: vec![], children: vec![Section { name: "passes".into(), args: vec![Value::Int(2)], props: vec![], children: vec![] }] }],
            ..Default::default()
        };
        apply_settings(&dir, &s).expect("a valid managed config should apply");
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("Mod+Q"));
        assert!(text.contains("passes 2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_binds_preserves_other_managed_sections() {
        let dir = test_dir("apply-binds");
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        // Existing settings.kdl carries a blur section and a hand note.
        let before = "// Written by xiq (niri settings) — don't edit; config.kdl includes it.\n\nblur {\n    passes 3\n}\n// hand note\ncursor {\n    xcursor-size 32\n}\n";
        std::fs::write(dir.join("settings.kdl"), before).unwrap();
        let binds = vec![Bind { key: "Mod+Q".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] }];
        apply_binds(&dir, &binds).expect("binds write should validate");
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("Mod+Q"), "new bind written");
        assert!(text.contains("passes 3"), "blur section preserved");
        assert!(text.contains("// hand note"), "comment preserved");
        assert!(text.contains("xcursor-size 32"), "unmanaged node preserved");
        let doc = Doc::parse(&text).unwrap();
        assert_eq!(doc.nodes_named("binds").count(), 1);
        assert_eq!(doc.nodes_named("blur").count(), 1);
        // Writing the same binds again is a no-op.
        let again = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        apply_binds(&dir, &binds).unwrap();
        assert_eq!(again, std::fs::read_to_string(dir.join("settings.kdl")).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
