//! Written text, laid out to be read: headings, lists, tables, code in its colours.

use std::borrow::Cow;
use std::ops::Range;

use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::theme::{Theme, ThemeRole};
use qxtui::render::{Style, TextStyle, width};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::text::markdown::{self, Attr, Document, Follows, Layout, Piece};
use qxtui::text::syntax::TokenKind;
use qxtui::{Color, Point, Rect};

use super::code::{find, marked};
use super::find::MOST;
use super::scroll::Rows;
use super::select::{Selection, byte_at, picked, word_at};
use super::text::Text;

/// Longer lines are hard to read.
const WIDEST: i32 = 92;

pub struct Prose {
    document: Document,
    layout: Option<Layout>,
    words: Words,
    rows: Rows,
    area: Rect,
    /// The column the text begins at.
    left: i32,
    /// Bytes of the words.
    selection: Selection<usize>,
    /// What is looked for.
    wanted: String,
    /// Where it stands, in the text's order; a place that goes on in the next line is several.
    places: Vec<Place>,
    /// The place one is at, and how many there are.
    at: usize,
    count: usize,
}

/// A stretch of a line that belongs to a found place.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    line: usize,
    bytes: Range<usize>,
    /// Which of the found places it is of.
    of: usize,
}

/// The text the lines show, put together again: without markers, bars and rules, and without what
/// wrapping and columns add. So it is the same at every width, but for what a table cuts off.
#[derive(Default)]
struct Words {
    all: String,
    /// In order; every line has one at least, and a table's has one for each cell.
    stretches: Vec<Stretch>,
}

/// A part of a line that is of the text.
struct Stretch {
    line: usize,
    /// Where it begins in what the line shows.
    from: usize,
    /// Where it stands in the text.
    bytes: Range<usize>,
}

impl Stretch {
    /// The bytes its line shows of a part of the text.
    fn shown(&self, part: &Range<usize>) -> Option<Range<usize>> {
        let (start, end) = (part.start.max(self.bytes.start), part.end.min(self.bytes.end));
        let place = |byte| self.from + byte - self.bytes.start;
        (start < end).then(|| place(start)..place(end))
    }
}

impl Words {
    fn of(layout: &Layout) -> Self {
        let mut words = Self::default();
        for (number, line) in layout.lines().iter().enumerate() {
            let is_bar = |piece: &Piece| piece.attr.has(Attr::RULE);
            if !line.pieces.is_empty() && line.pieces.iter().all(is_bar) {
                words.add(number, 0, "");
                continue;
            }
            match line.follows {
                Follows::Anew if number > 0 => words.all.push('\n'),
                Follows::Blank => words.all.push(' '),
                Follows::Anew | Follows::Cut => {}
            }
            let text = line.text();
            if line.code_block {
                words.add(number, line.lead, &text[line.lead..]);
                continue;
            }
            let mut cell = |from: usize, to: usize| {
                let shown = text[from..to].trim_start_matches(' ');
                words.add(number, to - shown.len(), shown.trim_end_matches(' '));
            };
            let (mut from, mut at) = (line.lead, 0);
            for piece in &line.pieces {
                if is_bar(piece) {
                    cell(from, at);
                    from = at + piece.text.len();
                }
                at += piece.text.len();
            }
            cell(from, at);
        }
        words
    }

    fn add(&mut self, line: usize, from: usize, text: &str) {
        // the next cell of the same row
        if self.stretches.last().is_some_and(|last| last.line == line) {
            self.all.push('\t');
        }
        let start = self.all.len();
        self.all.push_str(text);
        self.stretches.push(Stretch { line, from, bytes: start..self.all.len() });
    }

    fn of_line(&self, line: usize) -> &[Stretch] {
        let first = self.stretches.partition_point(|stretch| stretch.line < line);
        let rest = &self.stretches[first..];
        &rest[..rest.partition_point(|stretch| stretch.line == line)]
    }

    /// The byte that is as far in the same line of the text as `byte` is in that of `other`, the
    /// same document at another width.
    fn same_place(&self, other: &Self, byte: usize) -> usize {
        let before = &other.all[..byte];
        let into = byte - before.rfind('\n').map_or(0, |end| end + 1);
        let start = match before.matches('\n').count() {
            0 => 0,
            lines => {
                let mut ends = self.all.match_indices('\n');
                ends.nth(lines - 1).map_or(self.all.len(), |(end, _)| end + 1)
            }
        };
        let line = self.all[start..].split('\n').next().unwrap_or_default();
        start + line.floor_char_boundary(into)
    }
}

/// Reads a Markdown file's text, without the settings some have before it.
pub fn read(text: &str) -> Document {
    markdown::parse(body(text))
}

fn body(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return text;
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return &rest[at..];
        }
    }
    text
}

impl Prose {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            layout: None,
            words: Words::default(),
            rows: Rows::default(),
            area: Rect::default(),
            left: 0,
            selection: Selection::default(),
            wanted: String::new(),
            places: Vec::new(),
            at: 0,
            count: 0,
        }
    }

    /// Another text in its place, which begins as this one did: the lines shown stay, and what
    /// is selected if it is still where it was.
    pub fn replace(&mut self, document: Document) {
        self.document = document;
        self.layout = None;
    }

    /// Marks every place `words` stand at and goes to the first from here on; none for no
    /// words.
    pub fn find(&mut self, words: &str) {
        words.clone_into(&mut self.wanted);
        let from = self.places.iter().find(|place| place.of == self.at);
        let from = from.map_or((self.rows.first() as usize, 0), |p| (p.line, p.bytes.start));
        self.look();
        let next = self.places.iter().find(|place| (place.line, place.bytes.start) >= from);
        self.at = next.map_or(0, |place| place.of);
        self.show_place();
    }

    /// Which found place one is at, counted from 1, and of how many.
    pub fn found(&self) -> (usize, usize) {
        (if self.count == 0 { 0 } else { self.at + 1 }, self.count)
    }

    /// Goes to the found place `by` further on, round the end.
    pub fn next_found(&mut self, by: isize) {
        if self.count > 0 {
            self.at = (self.at as isize + by).rem_euclid(self.count as isize) as usize;
            self.show_place();
        }
    }

    fn show_place(&mut self) {
        if let Some(place) = self.places.iter().find(|place| place.of == self.at) {
            self.rows.reveal(place.line as i32);
        }
    }

    /// Finds what is wanted in the lines as they are laid out now.
    fn look(&mut self) {
        (self.places, self.count) = match &self.layout {
            Some(layout) if !self.wanted.is_empty() => places(layout, &self.words, &self.wanted),
            _ => (Vec::new(), 0),
        };
        self.at = self.at.min(self.count.saturating_sub(1));
    }

    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// Paints it into `area`, on the ground `bg`. The bar has the last column.
    pub fn paint(&mut self, canvas: &mut Canvas<'_>, area: Rect, bg: Color) {
        let columns = (area.w - 4).clamp(4, WIDEST);
        self.area = area;
        if self.layout.as_ref().is_none_or(|layout| layout.width() != columns) {
            let share = self.rows.percent().unwrap_or(0);
            let layout = self.document.layout(columns);
            let total = i32::try_from(layout.lines().len()).unwrap_or(i32::MAX);
            self.rows.fit(area.h, total);
            if self.layout.is_some() {
                // the same part of the text stays, as nearly as a share of it says
                self.rows.go((i64::from(total - area.h) * i64::from(share) / 100) as i32);
            }
            let words = Words::of(&layout);
            if self.layout.is_none() && !words.all.starts_with(&self.words.all) {
                self.selection.clear();
            }
            self.selection.carry(|byte| words.same_place(&self.words, byte));
            (self.layout, self.words) = (Some(layout), words);
            self.look();
        }
        let Some(layout) = &self.layout else { return };
        self.rows.fit(area.h, layout.lines().len() as i32);
        canvas.scrolls(Rect { w: area.w - 1, ..area }, self.rows.first());
        let x = area.x + 1 + (area.w - 4 - columns).max(0) / 2;
        self.left = x;
        let selected = self.selection.range().unwrap_or_default();
        let ground = canvas.theme().named("markdown.codeBlock", ThemeRole::Field);
        let shown = layout.lines().iter().enumerate().skip(self.rows.first() as usize);
        for (y, (number, line)) in (area.y..area.bottom()).zip(shown) {
            let mut bg = bg;
            if line.code_block && !ground.is_default() {
                bg = ground;
                canvas.fill_rect(Rect::new(x, y, columns, 1), bg);
            }
            let first = self.places.partition_point(|place| place.line < number);
            let places = &self.places[first..];
            let places = &places[..places.partition_point(|place| place.line == number)];
            let picks = self.words.of_line(number).iter().filter_map(|part| part.shown(&selected));
            let found = places.iter().map(|place| (place.bytes.clone(), Some(place.of == self.at)));
            let marks: Vec<_> = found.chain(picks.map(|bytes| (bytes, None))).collect();
            let (mut at, mut byte) = (x, 0);
            for piece in &line.pieces {
                let (fg, bold, extra) = look(piece, canvas.theme());
                let style = TextStyle { fg, bg, bold };
                let ticked = match piece.text.as_str() {
                    "☑ " => Some(true),
                    "☐ " => Some(false),
                    _ => None,
                };
                if let Some(sign) = ticked.map(Sign::Check).filter(|_| byte == 0) {
                    let mark = Part::Mark { sign, ink: fg, ground: bg };
                    canvas.part(mark, Rect::new(at, y, 1, 1), PartState::default());
                }
                canvas.text(at, y, &piece.text, style);
                let wide = width::of_text(&piece.text);
                if extra != Style::NONE {
                    canvas.style(at, y, wide, extra);
                }
                if let Some(url) = piece.url.as_deref().filter(|url| leads_out(url)) {
                    canvas.link(at, y, wide, url);
                }
                for (bytes, found) in &marks {
                    let from = bytes.start.max(byte) - byte;
                    let to = bytes.end.min(byte + piece.text.len()).saturating_sub(byte);
                    if from < to {
                        let x = at + width::of_text(&piece.text[..from]);
                        let (style, line) = match found {
                            Some(current) => marked(canvas, style, *current),
                            None => (picked(canvas, style), Style::NONE),
                        };
                        let wide = canvas.text(x, y, &piece.text[from..to], style);
                        canvas.style(x, y, wide, extra.with(line));
                    }
                }
                at += wide;
                byte += piece.text.len();
            }
        }
        self.rows.draw(canvas, area.right() - 1, area.y);
    }

    pub fn key(&mut self, key: &KeyEvent, arrows: bool) -> bool {
        (key.key == Key::Escape && self.selection.clear()) || self.rows.key(key, arrows)
    }

    /// As [`Code::mouse`](super::code::Code::mouse).
    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, cell: i32) -> bool {
        let bar = origin.x + self.area.right() - 1;
        let top = origin.y + self.area.y;
        if !self.selection.is_held() && self.rows.mouse(event, bar, top, cell) {
            return true;
        }
        let at = Point::new(event.x - origin.x, event.y - origin.y);
        match event.kind {
            MouseKind::Press if event.button == 0 && self.area.contains(at.x, at.y) => {
                let Some(byte) = self.byte_under(at) else { return false };
                self.selection.press(byte, event.shift);
            }
            MouseKind::Motion if self.selection.is_held() => {
                let y = self.area.y + self.rows.follow(at.y - self.area.y);
                if let Some(byte) = self.byte_under(Point::new(at.x, y)) {
                    self.selection.drag(byte);
                }
            }
            // a click otherwise: one of two, maybe
            MouseKind::Release if self.selection.is_held() => return self.selection.release(),
            _ => return false,
        }
        true
    }

    /// The byte of the words nearest to a cell of the widget.
    fn byte_under(&self, at: Point) -> Option<usize> {
        let number = (self.rows.first() + at.y - self.area.y).max(0) as usize;
        let Some(line) = self.layout.as_ref()?.lines().get(number) else {
            return Some(self.words.all.len());
        };
        let (text, column) = (line.text(), at.x - self.left);
        let parts = self.words.of_line(number).iter().map(|part| {
            let start = width::of_text(&text[..part.from]);
            let end = start + width::of_text(&self.words.all[part.bytes.clone()]);
            ((start - column).max(column - end).max(0), start, &part.bytes)
        });
        let (_, start, bytes) = parts.min_by_key(|&(far, ..)| far)?;
        let into = byte_at(&self.words.all[bytes.clone()], column - start);
        Some(into.map_or(bytes.end, |into| bytes.start + into))
    }

    /// Selects the word at a point of the widget, as a double click does.
    pub fn select_word(&mut self, at: Point) {
        if let Some(word) = self.byte_under(at).and_then(|byte| word_at(&self.words.all, byte)) {
            self.selection.set_word(word);
        }
    }

    pub fn select_all(&mut self) -> bool {
        self.selection.set(0..self.words.all.len());
        !self.words.all.is_empty()
    }

    pub fn selected_text(&self) -> Option<Cow<'_, str>> {
        Some(self.words.all.get(self.selection.range()?)?.into())
    }
}

/// Where `wanted` stands in the lines, and how many times. A sentence goes on from one line to
/// the next, but one of code ends with its line.
fn places(layout: &Layout, words: &Words, wanted: &str) -> (Vec<Place>, usize) {
    let mut all = String::with_capacity(words.all.len());
    for part in &words.stretches {
        let between = &words.all[all.len()..part.bytes.start];
        let end = if layout.lines()[part.line].code_block { "\0" } else { " " };
        all.push_str(&between.replace('\n', end));
        all.push_str(&words.all[part.bytes.clone()]);
    }
    let found = find(&Text::new(all), wanted, MOST, || false);
    let mut places = Vec::new();
    for (of, found) in found.iter().enumerate() {
        let first = words.stretches.partition_point(|part| part.bytes.end <= found.bytes.start);
        let parts = words.stretches[first..].iter();
        for part in parts.take_while(|part| part.bytes.start < found.bytes.end) {
            if let Some(bytes) = part.shown(&found.bytes) {
                places.push(Place { line: part.line, bytes, of });
            }
        }
    }
    (places, found.len())
}

/// Whether the terminal can open it: a link inside the text means nothing to it, and a file's
/// text is not to be trusted with other kinds.
fn leads_out(url: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme))
}

fn look(piece: &Piece, theme: &Theme) -> (Color, bool, Style) {
    let is = |attr| piece.attr.has(attr);
    let block = is(Attr::CODE_BLOCK);
    let fg = if block {
        theme.syntax_color(piece.token)
    } else if is(Attr::RULE) {
        theme.border
    } else if is(Attr::MUTED) {
        theme.dim
    } else if is(Attr::LINK) {
        theme.syntax_color(TokenKind::Link)
    } else if is(Attr::CODE) {
        theme.named("markdown.code", ThemeRole::Accent)
    } else if is(Attr::HEADING) {
        if piece.level <= 2 { theme.title } else { theme.accent }
    } else if is(Attr::QUOTE) {
        theme.dim
    } else {
        theme.text
    };
    let mut extra = Style::NONE;
    let mut add = |on: bool, style| {
        if on {
            extra = extra.with(style);
        }
    };
    add(is(Attr::ITALIC), Style::ITALIC);
    add(is(Attr::STRIKE), Style::STRIKE);
    add(is(Attr::LINK) || is(Attr::HEADING) && piece.level == 1, Style::UNDERLINE);
    if block && let Some(syntax) = &theme.syntax {
        add(true, syntax.style(piece.token));
    }
    (fg, is(Attr::BOLD | Attr::HEADING) || block && piece.token.bold(), extra)
}

#[cfg(test)]
mod tests {
    use qxtui::render::CellBuffer;

    use super::*;

    fn painted(prose: &mut Prose, w: i32, h: i32) -> Vec<String> {
        let mut buffer = CellBuffer::new(w, h);
        let whole = Rect::new(0, 0, w, h);
        let theme = Theme::NIGHT_RGB;
        let mut canvas = Canvas::new(&mut buffer, whole, whole, &theme);
        prose.paint(&mut canvas, whole, theme.panel_bg);
        let row = |y| (0..w - 2).map(|x| buffer.get(x, y).unwrap().ch()).collect::<String>();
        (0..h).map(|y| row(y).trim_end().to_owned()).collect()
    }

    #[test]
    fn settings_before_the_text_are_left_out() {
        assert_eq!(body("---\ntitle: x\n---\n# Hi"), "# Hi");
        assert_eq!(body("---\nno end"), "---\nno end");
        assert_eq!(body("# Hi\n---\n"), "# Hi\n---\n");
    }

    #[test]
    fn it_wraps_and_stays_in_the_middle_of_a_wide_room() {
        let mut prose = Prose::new(read("# Head\n\none two three"));
        assert_eq!(painted(&mut prose, 13, 5), [" Head", "", " one two", " three", ""]);
        let wide = painted(&mut prose, WIDEST + 4 + 20, 3);
        assert_eq!(wide[0], format!("{}Head", " ".repeat(11)));
    }

    #[test]
    fn words_are_found_across_a_line_end_and_stay_found_when_the_room_changes() {
        let text = "> one two three four\n\nTwo\n\n```\none\ntwo\n```";
        let mut prose = Prose::new(read(text));
        let lines = |prose: &Prose| prose.places.iter().map(|p| (p.line, p.of)).collect::<Vec<_>>();
        painted(&mut prose, 15, 12);
        prose.find("two three");
        assert_eq!((prose.found(), lines(&prose)), ((1, 1), vec![(0, 0), (1, 0)]));
        painted(&mut prose, 40, 12);
        assert_eq!((prose.found(), lines(&prose)), ((1, 1), vec![(0, 0)]));
        // small letters find large ones, and a line of code ends where it ends
        prose.find("two");
        assert_eq!(prose.found(), (1, 3));
        prose.next_found(-1);
        assert_eq!(prose.found(), (3, 3));
        prose.find("one two");
        assert_eq!(prose.found(), (1, 1));
        prose.find("");
        assert_eq!((prose.found(), prose.places.len()), ((0, 0), 0));
    }

    /// What a drag from one cell to another selects.
    fn dragged(prose: &mut Prose, from: (i32, i32), to: (i32, i32)) -> String {
        let send = |prose: &mut Prose, kind, (x, y)| {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
            prose.mouse(&event, Point::new(0, 0), 0)
        };
        assert!(send(prose, MouseKind::Press, from) && send(prose, MouseKind::Motion, to));
        assert_eq!(send(prose, MouseKind::Release, to), prose.selected_text().is_some());
        prose.selected_text().unwrap_or_default().into_owned()
    }

    const EVERYTHING: &str = "# Head\n\nSome **bold** words that go on, and \
        [a link](https://example.org).  \nThe next line.\n\n- one\n  - [x] two three\n\n\
        > quoted\n\n| Name | Age |\n|------|----:|\n| Ada  | 36  |\n\n***\n\n\
        ```\nlet a = 1;\n    a\n```\n";

    #[test]
    fn everything_is_copied_as_it_reads_whatever_the_width() {
        for w in [24, 33, 60, 120] {
            let mut prose = Prose::new(read(EVERYTHING));
            painted(&mut prose, w, 12);
            assert!(prose.select_all());
            let want = "Head\n\nSome bold words that go on, and a link.\nThe next line.\n\n\
                one\ntwo three\n\nquoted\n\nName\tAge\nAda\t36\n\n\nlet a = 1;\n    a";
            assert_eq!(prose.selected_text().as_deref(), Some(want), "{w} columns");
        }
    }

    #[test]
    fn a_drag_selects_over_lists_tables_code_and_links() {
        let mut prose = Prose::new(read(EVERYTHING));
        let rows = painted(&mut prose, 60, 30);
        let mut drag = |from: (&str, i32), to: (&str, i32)| {
            let cell = |(words, by): (&str, i32)| {
                let y = rows.iter().position(|row| row.contains(words)).unwrap();
                let x = width::of_text(&rows[y][..rows[y].find(words).unwrap()]);
                (x + by, y as i32)
            };
            dragged(&mut prose, cell(from), cell(to))
        };
        assert_eq!(drag(("bold", 0), ("link", 2)), "bold words that go on, and a li");
        // backwards, and over a line that ends in the text itself
        assert_eq!(drag(("next", 0), ("link", 0)), "link.\nThe ");
        // from the bullet on
        assert_eq!(drag(("one", -2), ("two", 3)), "one\ntwo");
        assert_eq!(drag(("quoted", -2), ("quoted", 6)), "quoted");
        assert_eq!(drag(("Name", 1), ("Ada", 2)), "ame\tAge\nAd");
        // from between two cells to past the end
        assert_eq!(drag(("36", -1), ("36", 9)), "36");
        assert_eq!(drag(("let a", 4), ("    a", 9)), "a = 1;\n    a");
        // a click selects nothing
        assert_eq!(drag(("bold", 1), ("bold", 1)), "");
    }

    #[test]
    fn what_is_selected_stands_out_and_nothing_else() {
        let mut prose = Prose::new(read("- one two\n\n```\nlet\n```"));
        painted(&mut prose, 30, 6);
        prose.select_word(Point::new(8, 0));
        assert_eq!(prose.selected_text().as_deref(), Some("two"));
        let theme = Theme::very_vague();
        let filled = |prose: &mut Prose| {
            let mut buffer = CellBuffer::new(30, 6);
            let whole = Rect::new(0, 0, 30, 6);
            let mut canvas = Canvas::new(&mut buffer, whole, whole, &theme);
            prose.paint(&mut canvas, whole, theme.panel_bg);
            let cells = (0..6).flat_map(|y| (0..30).map(move |x| (x, y)));
            let picked = cells.filter(|&(x, y)| buffer.get(x, y).unwrap().bg == theme.accent);
            picked.map(|(x, y)| buffer.get(x, y).unwrap().ch()).collect::<String>()
        };
        assert_eq!(filled(&mut prose), "two");
        prose.select_all();
        assert_eq!(filled(&mut prose), "one twolet");
        assert!(prose.key(&KeyEvent::of(Key::Escape), false));
        assert!(filled(&mut prose).is_empty() && prose.selected_text().is_none());
        assert!(!prose.key(&KeyEvent::of(Key::Escape), false));
    }

    #[test]
    fn a_selection_stays_when_the_room_or_the_end_of_the_text_changes() {
        let table = "| a very long name here | b |\n|---|---|\n| c | d |\n\n";
        let text = format!("{table}one two three four five six");
        let mut prose = Prose::new(read(&text));
        painted(&mut prose, 40, 9);
        prose.select_word(Point::new(9, 4));
        assert_eq!(prose.selected_text().as_deref(), Some("three"));
        // the table has fewer letters now
        painted(&mut prose, 15, 9);
        assert_eq!(prose.selected_text().as_deref(), Some("three"));
        prose.replace(read(&format!("{text}\n\nmore")));
        painted(&mut prose, 15, 9);
        assert_eq!(prose.selected_text().as_deref(), Some("three"));
        prose.replace(read(&format!("Before.\n\n{text}")));
        painted(&mut prose, 15, 9);
        assert_eq!(prose.selected_text(), None);
    }

    #[test]
    fn a_drag_past_an_edge_scrolls() {
        let lines: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
        let mut prose = Prose::new(read(&lines.join("  \n")));
        painted(&mut prose, 30, 5);
        let got = dragged(&mut prose, (1, 3), (7, 9));
        assert_eq!((prose.rows.first(), got.lines().count()), (5, 7));
        assert!(got.starts_with("line 3\n") && got.ends_with("\nline 9"), "{got}");
        assert!(dragged(&mut prose, (1, 0), (1, -9)).starts_with("line 0\n"));
        // an empty text has nothing to select
        let mut empty = Prose::new(read(""));
        painted(&mut empty, 30, 5);
        assert!(!empty.select_all() && empty.selected_text().is_none());
        assert_eq!(dragged(&mut empty, (3, 1), (9, 3)), "");
    }

    #[test]
    fn a_link_that_could_do_something_is_only_text() {
        assert!(leads_out("https://example.org") && leads_out("mailto:a@example.org"));
        assert!(!leads_out("file:///etc/passwd") && !leads_out("#part") && !leads_out("x:y"));
    }
}
