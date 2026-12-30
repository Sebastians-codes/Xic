//! What is remembered, as text: a line for each thing, its words parted by
//! spaces, what is not plain ASCII as `%` and two hex digits. The last line
//! says it is whole. Reading takes nothing for granted: the file may be cut,
//! damaged or of another version, and is then not used at all.

use std::fmt::{Display, Write};
use std::str::SplitAsciiWhitespace;

use layout::{Fill, Horizontal, Lying, MonitorId, Point, Size, Stand, Width};

use super::{MOST_WINDOWS, Session, Window, remembers};

/// The first kind was written without anyone having asked for it.
const FIRST: &str = "xic-reopen 2";
const LAST: &str = "end";
/// What is said of a float: what of the screen it takes, and whose it is.
const FILLS: [(&str, Fill); 3] = [
    ("full", Fill::All),
    ("left", Fill::Half(Horizontal::Left)),
    ("right", Fill::Half(Horizontal::Right)),
];
const SCRATCHED: &str = "scratchpad";

/// The longest text looked at.
pub const MOST_TEXT: usize = 1 << 20;

/// Not what we wrote: the number of the line, from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damaged(pub usize);

impl Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {} is not understood", self.0)
    }
}

/// Bytes as one word. An empty one is a lone `%`.
struct Word<'a>(&'a [u8]);

impl Display for Word<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_empty() {
            return f.write_char('%');
        }
        for &byte in self.0 {
            match byte {
                b'%' => f.write_str("%25")?,
                b'!'..=b'~' => f.write_char(char::from(byte))?,
                _ => write!(f, "%{byte:02X}")?,
            }
        }
        Ok(())
    }
}

fn word(text: &str) -> Word<'_> {
    Word(text.as_bytes())
}

fn monitor(id: &MonitorId) -> impl Display {
    let (make, model, serial) = (word(&id.make), word(&id.model), word(&id.serial));
    format!("{make} {model} {serial}")
}

/// Writes all of `session` after what `out` holds, but for its programs and
/// the last line, which [`program`] and [`end`] add: programs are looked up
/// off the loop.
pub fn write(session: &Session, out: &mut String) {
    let _ = writeln!(out, "{FIRST}");
    for (id, shows) in &session.shown {
        let _ = writeln!(out, "monitor {} {}", monitor(id), word(shows));
    }
    for (name, on) in &session.homes {
        let _ = writeln!(out, "workspace {} {}", word(name), monitor(on));
    }
    if let Some(focus) = &session.focus {
        let _ = writeln!(out, "focus {}", word(focus));
    }
    for window in &session.windows {
        write_window(window, out);
    }
}

/// A line for the program of process `number`.
pub fn program(number: u32, path: &[u8], out: &mut String) {
    let _ = writeln!(out, "program {number} {}", Word(path));
}

/// The line that says the text is whole.
pub fn end(out: &mut String) {
    let _ = writeln!(out, "{LAST}");
}

fn write_window(window: &Window, out: &mut String) {
    let (app, on) = (word(&window.app), word(&window.workspace));
    let flags = match (window.fullscreen, window.focused) {
        (false, false) => "-",
        (true, false) => "fullscreen",
        (false, true) => "focused",
        (true, true) => "fullscreen,focused",
    };
    let _ = write!(out, "window {app} {} {on} {flags} ", window.process);
    let _ = match window.stand {
        Stand::Tiled {
            column,
            row,
            width,
            pinned,
            share,
        } => {
            let or_auto = |n: Option<f64>| n.map_or("auto".to_owned(), |n| n.to_string());
            let width = or_auto(match width {
                Width::Auto => None,
                Width::User(share) => Some(share),
            });
            let (pinned, share) = (if pinned { "pinned" } else { "-" }, or_auto(share));
            writeln!(out, "tiled {column} {row} {width} {pinned} {share}")
        }
        Stand::Floating {
            rank,
            lying,
            fill,
            scratched,
        } => {
            let of = standing(fill, scratched);
            writeln!(out, "floating {rank} {} {of}", place(lying))
        }
        Stand::Scratchpad { rank, lying } => writeln!(out, "hidden {rank} {}", place(lying)),
    };
}

/// What else there is to say of a float: `-` for nothing.
fn standing(fill: Option<Fill>, scratched: bool) -> String {
    let fill = fill.and_then(|fill| FILLS.iter().find(|f| f.1 == fill));
    let words = fill.map(|f| f.0).into_iter();
    let words: Vec<_> = words.chain(scratched.then_some(SCRATCHED)).collect();
    match words.is_empty() {
        true => "-".into(),
        false => words.join(","),
    }
}

/// Reads that: each word at most once.
fn read_standing(words: &mut SplitAsciiWhitespace<'_>) -> Option<(Option<Fill>, bool)> {
    let (mut fill, mut scratched) = (None, false);
    let word = words.next()?;
    for word in word.split(',').filter(|_| word != "-") {
        match FILLS.iter().find(|f| f.0 == word) {
            Some(&(_, found)) if fill.is_none() => fill = Some(found),
            None if word == SCRATCHED && !scratched => scratched = true,
            _ => return None,
        }
    }
    Some((fill, scratched))
}

fn place(Lying { at, size, area }: Lying) -> String {
    let (Point { x, y }, Size { w, h }) = (at, size);
    format!("{x} {y} {w} {h} {} {}", area.w, area.h)
}

/// Reads what was written; anything else than a whole text of ours is an
/// error.
pub fn parse(text: &str) -> Result<Session, Damaged> {
    if text.len() > MOST_TEXT {
        return Err(Damaged(1));
    }
    let mut lines = text.lines().zip(1..);
    if lines.next().is_none_or(|(first, _)| first != FIRST) {
        return Err(Damaged(1));
    }
    let (mut session, mut last) = (Session::default(), 1);
    while let Some((line, number)) = lines.next() {
        if line == LAST {
            let more = lines.next().map(|(_, number)| Damaged(number));
            return more.map_or(Ok(session), Err);
        }
        last = number;
        read_line(line, &mut session).ok_or(Damaged(number))?;
    }
    // Cut short.
    Err(Damaged(last + 1))
}

fn read_line(line: &str, session: &mut Session) -> Option<()> {
    let mut words = line.split_ascii_whitespace();
    let words = &mut words;
    match words.next()? {
        "monitor" => {
            let id = read_monitor(words)?;
            session.shown.push((id, text(words)?));
        }
        "workspace" => {
            let name = text(words)?;
            session.homes.push((name, read_monitor(words)?));
        }
        "focus" => session.focus = Some(text(words)?),
        "window" if session.windows.len() < MOST_WINDOWS => {
            session.windows.push(read_window(words)?);
        }
        "program" => {
            let number = words.next()?.parse().ok()?;
            session.programs.push((number, bytes(words.next()?)?));
        }
        _ => return None,
    }
    words.next().is_none().then_some(())
}

fn read_window(words: &mut SplitAsciiWhitespace<'_>) -> Option<Window> {
    let app = text(words).filter(|app| remembers(app))?;
    let process = number(words)?;
    let workspace = text(words)?;
    let (fullscreen, focused) = match words.next()? {
        "-" => (false, false),
        "fullscreen" => (true, false),
        "focused" => (false, true),
        "fullscreen,focused" => (true, true),
        _ => return None,
    };
    let stand = match words.next()? {
        "tiled" => Stand::Tiled {
            column: number(words)?,
            row: number(words)?,
            width: share(words)?.map_or(Width::Auto, Width::User),
            pinned: flag(words, "pinned")?,
            share: share(words)?,
        },
        "floating" => {
            let (rank, lying) = (number(words)?, lying(words)?);
            let (fill, scratched) = read_standing(words)?;
            Stand::Floating {
                rank,
                lying,
                fill,
                scratched,
            }
        }
        "hidden" => Stand::Scratchpad {
            rank: number(words)?,
            lying: lying(words)?,
        },
        _ => return None,
    };
    Some(Window {
        app,
        process,
        workspace,
        stand,
        fullscreen,
        focused,
    })
}

fn read_monitor(words: &mut SplitAsciiWhitespace<'_>) -> Option<MonitorId> {
    Some(MonitorId {
        make: text(words)?,
        model: text(words)?,
        serial: text(words)?,
    })
}

fn lying(words: &mut SplitAsciiWhitespace<'_>) -> Option<Lying> {
    let mut next = || number(words);
    Some(Lying {
        at: Point {
            x: next()?,
            y: next()?,
        },
        size: Size {
            w: next()?,
            h: next()?,
        },
        area: Size {
            w: next()?,
            h: next()?,
        },
    })
}

fn number<T: std::str::FromStr>(words: &mut SplitAsciiWhitespace<'_>) -> Option<T> {
    words.next()?.parse().ok()
}

/// `auto` is `Some(None)`.
fn share(words: &mut SplitAsciiWhitespace<'_>) -> Option<Option<f64>> {
    match words.next()? {
        "auto" => Some(None),
        share => share.parse().ok().filter(|s: &f64| s.is_finite()).map(Some),
    }
}

fn flag(words: &mut SplitAsciiWhitespace<'_>, name: &str) -> Option<bool> {
    match words.next()? {
        "-" => Some(false),
        word => (word == name).then_some(true),
    }
}

fn text(words: &mut SplitAsciiWhitespace<'_>) -> Option<String> {
    String::from_utf8(bytes(words.next()?)?).ok()
}

fn bytes(word: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(word.len());
    if word == "%" {
        return Some(out);
    }
    let mut left = word.bytes();
    while let Some(byte) = left.next() {
        out.push(match byte {
            b'%' => hex(left.next()?)? << 4 | hex(left.next()?)?,
            byte => byte,
        });
    }
    Some(out)
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit).to_digit(16).map(|d| d as u8)
}
