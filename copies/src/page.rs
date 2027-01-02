//! The chosen copy in rows, each kind in its own way: code in its colours, a link by where it leads,
//! files by their folders. What stands where and in which tone; the colours are another's. Pure.

use std::ops::Range;

use desk::sketch::{cut, has_figures};
use qxtui::render::width;
use qxtui::text::syntax::{TokenKind, guess, highlight};

use crate::file::{File, parted};
use crate::item::{Sort, paths};
use crate::link::Link;
use crate::wrap;

/// No line of a text one reads is longer: the eye would lose the next one.
const READ: i32 = 88;
/// The columns the names of what a link asks have at most.
const NAMES: i32 = 20;
/// A number, a date or a colour no longer than this is shown large.
const LARGE: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// What it is about.
    Strong,
    Dim,
    Code(TokenKind),
}

/// What stands before a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    Nothing,
    /// The number of the line that begins there.
    Line(usize),
    File(File),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub before: Before,
    pub text: String,
    /// The pieces that are not plain, in order.
    pub tones: Vec<(Range<usize>, Tone)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    /// The columns that what stands before the rows has.
    pub before: i32,
    /// What is drawn in large figures above them.
    pub large: Option<String>,
}

impl Row {
    fn of(pieces: &[(&str, Tone)]) -> Self {
        let mut row = Self { before: Before::Nothing, text: String::new(), tones: Vec::new() };
        for (piece, tone) in pieces {
            let from = row.text.len();
            row.text.push_str(piece);
            if *tone != Tone::Plain && !piece.is_empty() {
                row.tones.push((from..row.text.len(), *tone));
            }
        }
        row
    }
}

impl Page {
    pub fn of(sort: Sort, text: &str, columns: i32) -> Self {
        match sort {
            Sort::Text => read(text, columns),
            Sort::Code => code(text, columns),
            Sort::Link => link(text, columns),
            Sort::Files => files(text, columns),
            Sort::Color(_) | Sort::Picture => Self::default(),
        }
    }
}

/// A text in rows of one tone.
fn wrapped(text: &str, columns: i32, tone: Tone) -> Vec<Row> {
    let lines = wrap::lines(text);
    let rows = lines.iter().flat_map(|line| {
        wrap::rows(line, columns).into_iter().map(|row| Row::of(&[(&line[row], tone)]))
    });
    rows.collect()
}

fn read(text: &str, columns: i32) -> Page {
    let whole = text.trim();
    let is_number = whole.len() <= LARGE && whole.bytes().any(|letter| letter.is_ascii_digit());
    let large = (is_number && has_figures(whole)).then(|| whole.to_owned());
    Page { rows: wrapped(text, columns.min(READ), Tone::Plain), before: 0, large }
}

fn code(text: &str, columns: i32) -> Page {
    let lines = wrap::lines(text);
    let inks = highlight(&lines, guess(text).as_deref());
    let digits = lines.len().to_string().len() as i32;
    let before = if lines.len() > 1 { digits + 2 } else { 0 };
    let mut rows = Vec::with_capacity(lines.len());
    for (nth, (line, inks)) in lines.iter().zip(&inks).enumerate() {
        for row in wrap::rows(line, columns - before) {
            let tones = inks.iter().filter_map(|ink| {
                let from = ink.start.max(row.start);
                let to = (ink.start + ink.len).min(row.end);
                (from < to).then(|| (from - row.start..to - row.start, Tone::Code(ink.kind)))
            });
            let is_first = row.start == 0 && before > 0;
            rows.push(Row {
                before: if is_first { Before::Line(nth + 1) } else { Before::Nothing },
                tones: tones.collect(),
                text: line[row].to_owned(),
            });
        }
    }
    Page { rows, before, large: None }
}

fn link(text: &str, columns: i32) -> Page {
    let link = Link::of(text);
    let empty = || Row::of(&[]);
    let mut rows = vec![Row::of(&[(&cut(&link.host, columns), Tone::Strong)])];
    // the way there, as many steps in a row as it has room for
    let mut way: Vec<(String, Tone)> = Vec::new();
    let mut wide = 0;
    let last = link.path.len().saturating_sub(1);
    for (nth, step) in link.path.iter().enumerate() {
        let step = cut(step, columns - 3);
        let more = width::of_text(&step) + if nth < last { 3 } else { 0 };
        if wide + more > columns && !way.is_empty() {
            rows.push(together(&way));
            way.clear();
            wide = 0;
        }
        way.push((step, if nth == last { Tone::Plain } else { Tone::Dim }));
        if nth < last {
            way.push((" › ".into(), Tone::Dim));
        }
        wide += more;
    }
    if !way.is_empty() {
        rows.push(together(&way));
    }
    if !link.part.is_empty() {
        rows.push(Row::of(&[("# ", Tone::Dim), (&cut(&link.part, columns - 2), Tone::Plain)]));
    }
    let names = link.asks.iter().map(|(name, _)| width::of_text(name)).max().unwrap_or(0);
    let names = names.min(NAMES).min(columns / 2);
    if !link.asks.is_empty() {
        rows.push(empty());
    }
    for (name, is) in &link.asks {
        let name = cut(name, names);
        let blanks = " ".repeat((names - width::of_text(&name)).max(0) as usize + 2);
        let is = cut(is, columns - names - 2);
        rows.push(Row::of(&[(&name, Tone::Dim), (&blanks, Tone::Plain), (&is, Tone::Plain)]));
    }
    // as it is, for what is copied is that
    rows.push(empty());
    rows.extend(wrapped(text.trim(), columns, Tone::Dim));
    Page { rows, ..Page::default() }
}

fn together(pieces: &[(String, Tone)]) -> Row {
    let pieces: Vec<(&str, Tone)> = pieces.iter().map(|(text, tone)| (&**text, *tone)).collect();
    Row::of(&pieces)
}

fn files(text: &str, columns: i32) -> Page {
    let mut rows: Vec<Row> = Vec::new();
    let mut last = None;
    let paths = paths(text);
    for path in &paths {
        let (folder, name) = parted(path);
        // the folder is where it is, and said once
        if last != Some(folder) {
            if last.is_some() {
                rows.push(Row::of(&[]));
            }
            if !folder.is_empty() {
                rows.push(Row::of(&[(&cut(folder, columns), Tone::Dim)]));
            }
            last = Some(folder);
        }
        let name = cut(name.trim_end_matches('/'), columns - 3);
        let name = if name.is_empty() { "/" } else { &name };
        rows.push(Row { before: Before::File(File::of(path)), ..Row::of(&[(name, Tone::Plain)]) });
    }
    Page { rows, ..Page::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(page: &Page) -> Vec<&str> {
        page.rows.iter().map(|row| &*row.text).collect()
    }

    #[test]
    fn code_has_its_lines_numbered_and_its_colours_where_a_row_is_cut() {
        let page = Page::of(Sort::Code, "fn main() {\n\tlet snow = \"falls and falls\";\n}\n", 24);
        assert_eq!(said(&page), ["fn main() {", "    let snow = ", "\"falls and falls\";", "}"]);
        let before: Vec<Before> = page.rows.iter().map(|row| row.before).collect();
        use Before::{Line, Nothing};
        assert_eq!(before, [Line(1), Line(2), Nothing, Line(3)]);
        assert_eq!(page.before, 3);
        let string = (0..17, Tone::Code(TokenKind::String));
        assert!(page.rows[2].tones.contains(&string), "{:?}", page.rows[2].tones);
        assert_eq!(Page::of(Sort::Code, "let a = 1;", 24).before, 0, "one line needs no number");
    }

    #[test]
    fn a_link_is_taken_apart_and_stands_below_as_it_is() {
        let whole = "https://xic.example/the/snow?deep=yes&x=1#Top";
        let page = Page::of(Sort::Link, whole, 60);
        let rows = ["xic.example", "the › snow", "# Top", "", "deep  yes", "x     1", "", whole];
        assert_eq!(said(&page), rows);
        assert_eq!(page.rows[0].tones, [(0..11, Tone::Strong)]);
        assert_eq!(said(&Page::of(Sort::Link, whole, 9))[..3], ["xic.exam…", "the › ", "snow"]);
        assert_eq!(said(&Page::of(Sort::Link, "https://a.b", 60)), ["a.b", "", "https://a.b"]);
    }

    #[test]
    fn files_stand_below_their_folder_which_is_said_once() {
        let list = "file:///home/me/a.png\r\nfile:///home/me/b/\r\nfile:///c.rs\r\n";
        let page = Page::of(Sort::Files, list, 60);
        assert_eq!(said(&page), ["/home/me", "a.png", "b", "", "/", "c.rs"]);
        let before = [1, 2, 5].map(|row| page.rows[row].before);
        assert_eq!(before, [File::Picture, File::Folder, File::Code].map(Before::File));
        assert_eq!(said(&Page::of(Sort::Files, "file:///\r\n", 60)), ["/"]);
    }

    #[test]
    fn a_number_is_large_and_a_text_no_wider_than_one_reads() {
        let large = |text| Page::of(Sort::Text, text, 200).large;
        assert_eq!(large(" 4711-0815\n").as_deref(), Some("4711-0815"));
        for text in ["12 kg", "- -", "facade", "1\n2", "1234567890123456789012345"] {
            assert_eq!(large(text), None, "{text}");
        }
        let long = Page::of(Sort::Text, &"snow ".repeat(50), 200);
        assert!(long.rows.iter().all(|row| row.text.len() <= READ as usize));
    }
}
