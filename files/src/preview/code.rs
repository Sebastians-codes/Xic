//! Text to read, with its syntax in colour: scrolled, wrapped, selected and searched. It knows
//! nothing of files, and whoever holds it hands it the keys and the pointer.

use std::borrow::Cow;
use std::num::NonZero;
use std::ops::Range;
use std::sync::Arc;
use std::thread;

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::render::{Style, TextStyle, grapheme, width};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::text::syntax::{Language, SyntaxLines, Token};
use qxtui::{Color, Point, Rect};

use super::scroll::Rows;
use super::select::{Selection, picked, word_at};
use super::text::{TAB, Text};

/// How much of a text one thread wraps: with more of it, others help.
const SHARE: usize = 1 << 20;
const THREADS: usize = 8;
/// A text with a longer line, in columns, isn't wrapped: that line would be gone through for
/// every frame.
const LONGEST: i32 = 1 << 20;

/// A line and a byte in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub byte: usize,
}

/// A stretch of one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub bytes: Range<usize>,
}

pub struct Code {
    text: Arc<Text>,
    syntax: SyntaxLines,
    /// Whether the lines have their numbers beside them.
    pub numbers: bool,
    /// Lines that only part what is above from what is below, in order.
    pub partings: Vec<usize>,
    /// Whether the text is all there is; otherwise [`Code::grow`] is to come.
    pub whole: bool,
    wrap: bool,
    rows: Rows,
    /// The first column shown.
    left: i32,
    /// The first row of each line, and after the last one how many rows there are; empty while
    /// each line is one.
    starts: Vec<u32>,
    /// Where the text was painted, in the widget's cells; nowhere until it is laid out.
    area: Rect,
    /// The line to begin with once it is.
    begins: Option<usize>,
    selection: Selection<Place>,
    matches: Vec<Match>,
    match_at: usize,
}

impl Code {
    pub fn new(text: Arc<Text>, language: Option<Arc<Language>>) -> Self {
        Self {
            syntax: SyntaxLines::new(language, text.len()),
            text,
            numbers: true,
            partings: Vec::new(),
            whole: true,
            wrap: false,
            rows: Rows::default(),
            left: 0,
            starts: Vec::new(),
            area: Rect::default(),
            begins: None,
            selection: Selection::default(),
            matches: Vec::new(),
            match_at: 0,
        }
    }

    /// The text as it is by now, with more after it or changed: the lines shown stay. What is
    /// selected and found stays only when it is still where it was.
    pub fn grow(&mut self, text: Arc<Text>) {
        if !text.all().as_bytes().starts_with(self.text.all().as_bytes()) {
            self.selection.clear();
            self.matches.clear();
        }
        let language = self.syntax.language().cloned();
        self.syntax = SyntaxLines::new(language, text.len());
        self.text = text;
        self.area = Rect::default();
    }

    pub fn text(&self) -> &Arc<Text> {
        &self.text
    }

    /// Whether it is in a language that is known.
    pub fn is_code(&self) -> bool {
        self.syntax.language().is_some()
    }

    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// The first line on the screen.
    pub fn top(&self) -> usize {
        self.begins.unwrap_or_else(|| self.at_row(self.rows.first()).0)
    }

    pub fn go_to_line(&mut self, line: usize) {
        if self.area == Rect::default() {
            self.begins = Some(line);
        } else {
            self.rows.go(self.row_of(line));
        }
    }

    pub fn wraps(&self) -> bool {
        self.wrap
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        if self.wrap != wrap {
            self.wrap = wrap;
            self.area = Rect::default();
            self.left = 0;
        }
    }

    // ---- rows ------------------------------------------------------------------------------

    fn row_of(&self, line: usize) -> i32 {
        let row = if self.starts.is_empty() {
            line.min(self.text.len())
        } else {
            self.starts[line.min(self.starts.len() - 1)] as usize
        };
        i32::try_from(row).unwrap_or(i32::MAX)
    }

    /// The line a row is of, and which of that line's rows it is.
    fn at_row(&self, row: i32) -> (usize, usize) {
        let row = row.max(0) as usize;
        if self.starts.is_empty() {
            return (row, 0);
        }
        let line = self.starts.partition_point(|&start| start as usize <= row).saturating_sub(1);
        (line, row - self.starts[line] as usize)
    }

    fn lay_out(&mut self, area: Rect) {
        if area == self.area {
            return;
        }
        let top = self.top();
        self.begins = None;
        let same_wide = area.w == self.area.w;
        self.area = area;
        if !same_wide {
            self.starts.clear();
            if self.wrap && (area.w + 1..=LONGEST).contains(&self.text.widest) {
                self.starts = starts(&self.text, area.w);
            }
        }
        self.rows.fit(area.h, self.row_of(self.text.len()));
        if !same_wide {
            self.go_to_line(top);
        }
        self.slide(0);
    }

    fn slide(&mut self, by: i32) {
        let widest = if self.starts.is_empty() { self.text.widest } else { 0 };
        self.left = (self.left + by).clamp(0, (widest - self.area.w).max(0));
    }

    // ---- painting --------------------------------------------------------------------------

    /// Paints it into `area`, on the ground `bg`. The bar has the last column.
    pub fn paint(&mut self, canvas: &mut Canvas<'_>, area: Rect, bg: Color) {
        let theme = canvas.theme();
        let digits = self.text.len().max(1).ilog10() as i32 + 1;
        let gutter = if self.numbers { digits.max(3) + 2 } else { 1 };
        let words = Rect::new(area.x + gutter, area.y, (area.w - gutter - 2).max(1), area.h);
        self.lay_out(words);
        canvas.scrolls(Rect::new(area.x, area.y, area.w - 1, area.h), self.rows.first());

        let (first, _) = self.at_row(self.rows.first());
        let end = (self.at_row(self.rows.first() + area.h).0 + 1).min(self.text.len());
        let text = Arc::clone(&self.text);
        self.syntax.ensure_window(first, end, 500, |i| text.line(i));

        let (mut line, mut part) = self.at_row(self.rows.first());
        let mut y = area.y;
        while y < area.bottom() && line < self.text.len() {
            if self.numbers && part == 0 {
                let ink = canvas.raised_ink(theme.border);
                let style = TextStyle { fg: ink, bg, bold: false };
                let number = (line + 1).to_string();
                canvas.text(words.x - 2 - number.len() as i32, y, &number, style);
            }
            let whole = text.line(line);
            let parts = self.partings.binary_search(&line).is_ok();
            let ink = theme.get(if parts { ThemeRole::Dim } else { ThemeRole::Text });
            let breaks = if self.starts.is_empty() { Vec::new() } else { breaks(whole, words.w) };
            let selected = self.selected_in(line);
            let from = self.matches.partition_point(|m| m.line < line);
            let found = self.matches[from..].partition_point(|m| m.line == line);
            let marks = Marks {
                selected,
                matches: &self.matches[from..from + found],
                current: self.match_at.checked_sub(from),
            };
            let tokens = self.syntax.tokens(line, |i| text.line(i));
            while part <= breaks.len() && y < area.bottom() {
                let from = if part == 0 { 0 } else { breaks[part - 1] };
                let to = breaks.get(part).copied().unwrap_or(whole.len());
                let row = Row { line: whole, bytes: from..to, left: self.left, ink, bg };
                let hang = if part == 0 { 0 } else { hang(whole, words.w) };
                let at = (words.x + hang, y);
                row.paint(&mut canvas.clipped(words), at, words.w - hang, tokens, &marks);
                (y, part) = (y + 1, part + 1);
            }
            (line, part) = (line + 1, 0);
        }
        self.rows.draw(canvas, area.right() - 1, area.y);
    }

    // ---- keys and pointer ------------------------------------------------------------------

    /// Whether the key was one of its own. Without `arrows` those alone are not.
    pub fn key(&mut self, key: &KeyEvent, arrows: bool) -> bool {
        let slides = self.starts.is_empty() && self.text.widest > self.area.w;
        match key.key {
            Key::Left if slides && (arrows || key.shift) => self.slide(-8),
            Key::Right if slides && (arrows || key.shift) => self.slide(8),
            Key::Char if key.ch == 'w' && !key.ctrl && !key.alt => self.set_wrap(!self.wrap),
            Key::Escape if self.selection.clear() => {}
            _ => return self.rows.key(key, arrows),
        }
        true
    }

    /// A mouse event of the screen; `origin` is the widget's place there and `cell` a cell's
    /// height in pixels, 0 when unknown.
    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, cell: i32) -> bool {
        // the bar is a blank column away from the text
        let bar = origin.x + self.area.right() + 1;
        if !self.selection.is_held() && self.rows.mouse(event, bar, origin.y + self.area.y, cell) {
            return true;
        }
        let at = Point::new(event.x - origin.x - self.area.x, event.y - origin.y - self.area.y);
        match event.kind {
            MouseKind::WheelLeft => self.slide(-4),
            MouseKind::WheelRight => self.slide(4),
            MouseKind::Press if event.button == 0 && at.y >= 0 && at.y < self.area.h => {
                self.selection.press(self.place_at(at), event.shift);
            }
            MouseKind::Motion if self.selection.is_held() => {
                let y = self.rows.follow(at.y);
                self.selection.drag(self.place_at(Point::new(at.x, y)));
            }
            // a click otherwise: one of two, maybe
            MouseKind::Release if self.selection.is_held() => return self.selection.release(),
            _ => return false,
        }
        true
    }

    /// Selects the word at a point of the widget, as a double click does.
    pub fn select_word(&mut self, at: Point) {
        let place = self.place_at(Point::new(at.x - self.area.x, at.y - self.area.y));
        if let Some(word) = word_at(self.text.line(place.line), place.byte) {
            let at = |byte| Place { byte, ..place };
            self.selection.set_word(at(word.start)..at(word.end));
        }
    }

    /// The place nearest to a cell of the text's area.
    fn place_at(&self, at: Point) -> Place {
        if self.text.is_empty() {
            return Place::default();
        }
        let (line, part) = self.at_row(self.rows.first() + at.y);
        if line >= self.text.len() {
            let line = self.text.len() - 1;
            return Place { line, byte: self.text.line(line).len() };
        }
        let whole = self.text.line(line);
        let breaks = if self.starts.is_empty() { Vec::new() } else { breaks(whole, self.area.w) };
        let from = if part == 0 { 0 } else { breaks[part - 1] };
        let to = breaks.get(part).copied().unwrap_or(whole.len());
        let hang = if part == 0 { 0 } else { hang(whole, self.area.w) };
        let column = at.x + self.left - hang;
        let under = Walk::new(whole, from)
            .take_while(|cluster| cluster.from < to)
            .find(|cluster| column < cluster.column + (cluster.width + 1) / 2);
        Place { line, byte: under.map_or(to, |cluster| cluster.from) }
    }

    // ---- selection and matches -------------------------------------------------------------

    pub fn select_all(&mut self) -> bool {
        let Some(line) = self.text.len().checked_sub(1) else { return false };
        let end = Place { line, byte: self.text.line(line).len() };
        self.selection.set(Place::default()..end);
        true
    }

    /// The bytes of a line that are selected; one more than it has when its end is too.
    fn selected_in(&self, line: usize) -> Range<usize> {
        let Some(all) =
            self.selection.range().filter(|all| (all.start.line..=all.end.line).contains(&line))
        else {
            return 0..0;
        };
        let from = if all.start.line == line { all.start.byte } else { 0 };
        let to = if all.end.line == line { all.end.byte } else { self.text.line(line).len() + 1 };
        from..to
    }

    pub fn selected_text(&self) -> Option<Cow<'_, str>> {
        let Range { start, end } = self.selection.range()?;
        if start.line == end.line {
            return Some(self.text.line(start.line)[start.byte..end.byte].into());
        }
        let mut out = self.text.line(start.line)[start.byte..].to_owned();
        for line in start.line + 1..end.line {
            out.push('\n');
            out.push_str(self.text.line(line));
        }
        out.push('\n');
        out.push_str(&self.text.line(end.line)[..end.byte]);
        Some(out.into())
    }

    /// Marks what was found, in the text's order, and goes to the first from here on: from the
    /// match before, so that a word typed further doesn't jump away.
    pub fn set_matches(&mut self, matches: Vec<Match>) {
        let from = self.matches.get(self.match_at);
        let from = from.map_or((self.top(), 0), |m| (m.line, m.bytes.start));
        self.match_at = matches.partition_point(|m| (m.line, m.bytes.start) < from);
        self.matches = matches;
        if self.match_at == self.matches.len() {
            self.match_at = 0;
        }
        self.show_match();
    }

    /// Which match is the current one, counted from 1, and of how many.
    pub fn matches(&self) -> (usize, usize) {
        (if self.matches.is_empty() { 0 } else { self.match_at + 1 }, self.matches.len())
    }

    /// Goes to the match `by` further on, round the end.
    pub fn next_match(&mut self, by: isize) {
        if !self.matches.is_empty() {
            let count = self.matches.len() as isize;
            self.match_at = (self.match_at as isize + by).rem_euclid(count) as usize;
            self.show_match();
        }
    }

    fn show_match(&mut self) {
        let Some(found) = self.matches.get(self.match_at) else { return };
        let line = self.text.line(found.line);
        let mut row = self.row_of(found.line);
        if self.starts.is_empty() {
            let column = Walk::new(line, 0)
                .find(|cluster| cluster.to > found.bytes.start)
                .map_or(0, |cluster| cluster.column);
            if column < self.left || column >= self.left + self.area.w * 3 / 4 {
                self.left = 0;
                self.slide(column - self.area.w / 2);
            }
        } else {
            let breaks = breaks(line, self.area.w);
            row += breaks.partition_point(|&start| start <= found.bytes.start) as i32;
        }
        self.rows.reveal(row);
    }
}

/// What stands for a control character.
fn sign_of(control: char) -> char {
    match control {
        '\0'..=' ' => char::from_u32(0x2400 + u32::from(control)).unwrap_or('␦'),
        '\x7f' => '␡',
        // those above ASCII have no signs of their own
        _ => '␦',
    }
}

/// Every place `what` stands in `text`, at most `most`. Small letters stand for large ones too,
/// as long as all of `what` is small.
pub fn find(text: &Text, what: &str, most: usize, stop: impl Fn() -> bool) -> Vec<Match> {
    let mut out = Vec::new();
    if what.is_empty() {
        return out;
    }
    let exact = what.chars().any(char::is_uppercase);
    for line in 0..text.len() {
        if line % 4096 == 0 && stop() {
            break;
        }
        let whole = text.line(line);
        let mut from = 0;
        while let Some(bytes) = find_in(&whole[from..], what, exact) {
            let bytes = from + bytes.start..from + bytes.end;
            from = bytes.end;
            out.push(Match { line, bytes });
            if out.len() == most {
                return out;
            }
        }
    }
    out
}

pub(super) fn find_in(line: &str, what: &str, exact: bool) -> Option<Range<usize>> {
    if exact {
        return line.find(what).map(|at| at..at + what.len());
    }
    if what.is_ascii() {
        let (line, what) = (line.as_bytes(), what.as_bytes());
        let first = [what[0], what[0].to_ascii_uppercase()];
        let mut from = 0;
        while let Some(at) = line[from..].iter().position(|byte| first.contains(byte)) {
            let at = from + at;
            let here = line.get(at..at + what.len())?;
            if here.eq_ignore_ascii_case(what) {
                return Some(at..at + what.len());
            }
            from = at + 1;
        }
        return None;
    }
    line.char_indices().find_map(|(at, _)| {
        let mut rest = line[at..].char_indices();
        let mut wanted = what.chars();
        let mut end = at;
        loop {
            let Some(want) = wanted.next() else { return Some(at..end) };
            let (offset, c) = rest.next()?;
            if !c.to_lowercase().eq(want.to_lowercase()) {
                return None;
            }
            end = at + offset + c.len_utf8();
        }
    })
}

/// What stands out in a line besides its syntax.
struct Marks<'a> {
    selected: Range<usize>,
    matches: &'a [Match],
    /// Which of them is the one the user is at.
    current: Option<usize>,
}

/// How a stretch of a row looks.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    token: Option<usize>,
    selected: bool,
    /// Whether it is the current match, if it is one.
    found: Option<bool>,
    /// A control character, shown by its sign.
    control: bool,
}

/// One row on the screen: `bytes` of `line`.
struct Row<'a> {
    line: &'a str,
    bytes: Range<usize>,
    left: i32,
    /// The colour of what the syntax gives none.
    ink: Color,
    bg: Color,
}

impl Row<'_> {
    fn paint(
        &self,
        canvas: &mut Canvas<'_>,
        (x, y): (i32, i32),
        columns: i32,
        tokens: &[Token],
        marks: &Marks<'_>,
    ) {
        let right = self.left + columns;
        let mut token = tokens.partition_point(|t| t.start + t.len <= self.bytes.start);
        // what is gathered to be written at once: its look, bytes and first column
        let mut run: Option<(Look, Range<usize>, i32)> = None;
        let mut end = 0;
        for cluster in Walk::new(self.line, self.bytes.start) {
            if cluster.from >= self.bytes.end || cluster.column >= right {
                break;
            }
            end = cluster.column + cluster.width;
            if end <= self.left {
                continue;
            }
            while tokens.get(token).is_some_and(|t| t.start + t.len <= cluster.from) {
                token += 1;
            }
            let here = marks.matches.partition_point(|m| m.bytes.end <= cluster.from);
            let found = marks.matches.get(here).is_some_and(|m| m.bytes.start <= cluster.from);
            let text = &self.line[cluster.from..cluster.to];
            let look = Look {
                token: tokens.get(token).filter(|t| t.start <= cluster.from).map(|_| token),
                selected: marks.selected.contains(&cluster.from),
                found: found.then_some(marks.current == Some(here)),
                control: text != "\t" && text.starts_with(char::is_control),
            };
            let single = look.control || text == "\t";
            match &mut run {
                Some((of, bytes, _)) if !single && *of == look && bytes.end == cluster.from => {
                    bytes.end = cluster.to;
                }
                _ => {
                    self.flush(canvas, (x, y), run.take(), tokens);
                    if single {
                        let mut sign = String::new();
                        if text == "\t" {
                            sign.extend(std::iter::repeat_n(' ', cluster.width as usize));
                        } else {
                            sign.extend(text.chars().next().map(sign_of));
                        }
                        let style = self.style(canvas, look, tokens).0;
                        canvas.text(x + cluster.column - self.left, y, &sign, style);
                    } else {
                        run = Some((look, cluster.from..cluster.to, cluster.column));
                    }
                }
            }
        }
        self.flush(canvas, (x, y), run, tokens);
        // the line's end, when what is selected goes on in the next one
        if marks.selected.contains(&self.line.len()) && self.bytes.end == self.line.len() {
            let look = Look { token: None, selected: true, found: None, control: false };
            let style = self.style(canvas, look, tokens).0;
            canvas.text(x + (end - self.left).max(0), y, " ", style);
        }
    }

    fn flush(
        &self,
        canvas: &mut Canvas<'_>,
        (x, y): (i32, i32),
        run: Option<(Look, Range<usize>, i32)>,
        tokens: &[Token],
    ) {
        let Some((look, bytes, column)) = run else { return };
        let (style, extra) = self.style(canvas, look, tokens);
        let x = x + column - self.left;
        let columns = canvas.text(x, y, &self.line[bytes], style);
        if extra != Style::NONE {
            canvas.style(x, y, columns, extra);
        }
    }

    fn style(&self, canvas: &Canvas<'_>, look: Look, tokens: &[Token]) -> (TextStyle, Style) {
        let theme = canvas.theme();
        let kind = look.token.map(|at| tokens[at].kind);
        let fg = kind.map_or(self.ink, |kind| theme.syntax_color(kind));
        let extra = kind.zip(theme.syntax.as_ref()).map_or(Style::NONE, |(k, s)| s.style(k));
        let plain = TextStyle { fg, bg: self.bg, bold: kind.is_some_and(|kind| kind.bold()) };
        let style = match look {
            Look { selected: true, .. } => picked(canvas, plain),
            Look { found: Some(current), .. } => {
                let (style, line) = marked(canvas, plain, current);
                return (style, extra.with(line));
            }
            Look { control: true, .. } => TextStyle { fg: theme.get(ThemeRole::Faint), ..plain },
            _ => plain,
        };
        (style, extra)
    }
}

/// How a place that was found looks, in a text that looks like `plain` there; the `current` one
/// stands out most.
pub fn marked(canvas: &Canvas<'_>, plain: TextStyle, current: bool) -> (TextStyle, Style) {
    let mark = canvas.theme().warning;
    if current {
        (TextStyle { fg: canvas.ink_on(mark), bg: mark, ..plain }, Style::NONE)
    } else if plain.bg.is_rgb() && mark.is_rgb() {
        (TextStyle { bg: plain.bg.mix(mark, 0.3), ..plain }, Style::NONE)
    } else {
        (plain, Style::UNDERLINE)
    }
}

/// One character as it is seen, and the columns it takes.
struct Cluster {
    from: usize,
    to: usize,
    column: i32,
    width: i32,
}

/// The characters of a line from a byte on, the first one in column 0.
struct Walk<'a> {
    line: &'a str,
    at: usize,
    column: i32,
}

impl<'a> Walk<'a> {
    fn new(line: &'a str, at: usize) -> Self {
        Self { line, at, column: 0 }
    }
}

impl Iterator for Walk<'_> {
    type Item = Cluster;

    fn next(&mut self) -> Option<Cluster> {
        let bytes = self.line.as_bytes();
        let (from, column) = (self.at, self.column);
        let (to, width) = match (bytes.get(from)?, bytes.get(from + 1)) {
            (b'\t', _) => (from + 1, TAB - column % TAB),
            (0..0x20 | 0x7f, _) => (from + 1, 1),
            // plain, and nothing joins it
            (0x20..0x7f, None | Some(0..0x80)) => (from + 1, 1),
            _ => {
                let to = from + grapheme::first(&self.line[from..]).max(1);
                (to, width::of_text(&self.line[from..to]))
            }
        };
        (self.at, self.column) = (to, column.saturating_add(width));
        Some(Cluster { from, to, column, width })
    }
}

/// How far in the rows after the first stand when a line is wrapped to `columns`: under its
/// first word, or under the second where a gap makes the first the label of what follows. Not at
/// all where that would leave them little room.
fn hang(line: &str, columns: i32) -> i32 {
    let mut walk = Walk::new(line, 0).take_while(|cluster| cluster.column <= columns / 2);
    let mut words = std::iter::from_fn(|| {
        let is_blank = |cluster: &Cluster| matches!(&line[cluster.from..cluster.to], " " | "\t");
        let first = walk.by_ref().find(|cluster| !is_blank(cluster))?;
        let end = walk.by_ref().find(is_blank).map(|cluster| cluster.column);
        Some((first.column, end))
    });
    match (words.next(), words.next()) {
        (Some((_, Some(end))), Some((second, _))) if second > end + 1 => second,
        (Some((first, _)), _) => first,
        (None, _) => 0,
    }
}

/// The row each line begins at when the text is wrapped to `columns`, and the one after them all.
fn starts(text: &Text, columns: i32) -> Vec<u32> {
    let threads = (text.all().len() / SHARE + 1).min(THREADS);
    let threads = threads.min(thread::available_parallelism().map_or(1, NonZero::get));
    let mut starts = vec![0; text.len() + 1];
    let share = text.len().div_ceil(threads).max(1);
    let count = |from: usize, rows: &mut [u32]| {
        for (line, rows) in (from..).zip(rows) {
            *rows = 1 + breaks(text.line(line), columns).len() as u32;
        }
    };
    thread::scope(|scope| {
        let mut shares = starts[1..].chunks_mut(share).enumerate();
        let own = shares.next();
        for (at, rows) in shares {
            scope.spawn(move || count(at * share, rows));
        }
        if let Some((_, rows)) = own {
            count(0, rows);
        }
    });
    let mut row = 0;
    for start in &mut starts {
        row += *start;
        *start = row;
    }
    starts
}

/// Where the rows after the first begin when a line is wrapped to `columns`: after a blank, or
/// in the middle of a word that would leave much of the row empty.
fn breaks(line: &str, columns: i32) -> Vec<usize> {
    let mut out = Vec::new();
    // no character has more columns than bytes, but a tab
    if line.len() <= columns.max(1) as usize && !line.contains('\t') {
        return out;
    }
    let mut walk = Walk::new(line, 0);
    let (mut blank, mut columns) = (None, columns);
    let rest = columns - hang(line, columns);
    while let Some(cluster) = walk.next() {
        if matches!(line.as_bytes()[cluster.from], b' ' | b'\t') {
            // blanks past the edge hang there: they begin no row
            if cluster.column > columns / 2 {
                blank = Some(cluster.to);
            }
        } else if cluster.column > 0 && cluster.column + cluster.width > columns {
            let at = blank.take().unwrap_or(cluster.from);
            out.push(at);
            columns = rest;
            walk = Walk::new(line, at);
        }
    }
    out
}

#[cfg(test)]
mod tests;
