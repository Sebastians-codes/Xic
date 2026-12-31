//! A book or a web page on the screen: text from top to bottom with its pictures, the list of
//! contents beside it, links, search and selection.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use qxtui::core::Picture;
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::{Theme, ThemeRole};
use qxtui::render::{Style, TextStyle, width};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::text::markdown::Attr;
use qxtui::text::syntax::TokenKind;
use qxtui::{Color, Point, Rect, Size};

use super::code::{find_in, marked};
use super::contents::{Contents, Hit};
use super::doc::{Doc, Place, Source, leads_out};
use super::find::MOST;
use super::flow::{self, BETWEEN, Block, INSET, Kind, Laid, Room, What};
use super::scroll::Rows;
use super::select::{Selection, byte_at, picked, word_at};
use super::tones::Surface;

/// Longer lines are hard to read.
const WIDEST: i32 = 80;
/// The rows of the highest picture.
const TALLEST: i32 = 32;

/// A byte of a block's text.
type Spot = (u32, u32);

enum Shown {
    Coming,
    There(Picture),
    Failed,
}

/// What is to be drawn and how large, in pixels.
pub struct Wanted {
    pub name: Arc<str>,
    pub size: Size,
}

pub struct Book {
    source: Arc<Source>,
    doc: Doc,
    contents: Option<Contents>,
    laid: Option<(Room, Laid)>,
    rows: Rows,
    /// Where the list of contents and the text are.
    list: Rect,
    page: Rect,
    /// The column the text begins at.
    left: i32,
    /// Where to be once it is laid out.
    goal: Option<Place>,
    /// Where one was before following a link.
    back: Vec<Place>,
    wanted: String,
    found: Vec<(u32, Range<u32>)>,
    at: usize,
    selection: Selection<Spot>,
    pressed: Option<Spot>,
    pictures: HashMap<Arc<str>, Shown>,
}

impl Book {
    /// `goal` is where to begin, if not at the beginning.
    pub fn new(source: Arc<Source>, doc: Doc, goal: Option<Place>) -> Self {
        let contents = Contents::new(source.contents(&doc));
        Self {
            source,
            doc,
            contents,
            laid: None,
            rows: Rows::default(),
            list: Rect::default(),
            page: Rect::default(),
            left: 0,
            goal,
            back: Vec::new(),
            wanted: String::new(),
            found: Vec::new(),
            at: 0,
            selection: Selection::default(),
            pressed: None,
            pictures: HashMap::new(),
        }
    }

    pub fn source(&self) -> &Arc<Source> {
        &self.source
    }

    pub fn is_whole(&self) -> bool {
        self.doc.is_whole
    }

    /// The same text, more of it or read again: one stays at the place one is at. `source` is
    /// the file's new one, if it was written.
    pub fn replace(&mut self, source: Option<Arc<Source>>, doc: Doc) {
        self.goal = Some(self.place());
        if let Some(source) = source {
            self.source = source;
            self.pictures.clear();
        }
        let shows = self.contents.as_ref().and_then(|contents| contents.wanted);
        self.doc = doc;
        self.contents = Contents::new(self.source.contents(&self.doc));
        if let Some(contents) = &mut self.contents {
            contents.wanted = shows;
        }
        self.laid = None;
        self.selection.clear();
        self.look();
    }

    /// The place at the top of what is shown.
    pub fn place(&self) -> Place {
        if let Some(goal) = self.goal {
            return goal;
        }
        let row =
            self.laid.as_ref().and_then(|(_, laid)| laid.rows.get(self.rows.first() as usize));
        let Some(row) = row else { return Place::default() };
        let byte = match &row.what {
            What::Words(range) => range.start,
            _ => 0,
        };
        self.doc.place_of(row.block as usize, byte)
    }

    /// The row a byte of a block is in.
    fn row_of(&self, block: u32, byte: u32) -> i32 {
        let Some((_, laid)) = &self.laid else { return 0 };
        let first = laid.rows.partition_point(|row| row.block < block);
        let of_block = laid.rows[first..].iter().take_while(|row| row.block == block);
        let before = of_block.take_while(|row| match &row.what {
            What::Gap => true,
            What::Words(range) => range.end < byte || range.end == byte && byte > range.start,
            _ => false,
        });
        (first + before.count()) as i32
    }

    fn go(&mut self, place: Place) {
        if self.laid.is_some() {
            let block = self.doc.block_of(place) as u32;
            // a heading is seen with what is above it
            let row = self.row_of(block, place.byte);
            self.rows.go(row);
        } else {
            self.goal = Some(place);
        }
    }

    /// Goes where a link inside the text leads.
    fn follow(&mut self, link: &str) -> bool {
        let Some((chapter, name)) = link.strip_prefix('#').and_then(|rest| rest.split_once('#'))
        else {
            return false;
        };
        let known = self.doc.ids.get(&format!("{chapter}#{name}"));
        let place = known.or_else(|| self.doc.ids.get(&format!("{chapter}#"))).copied();
        if let Some(place) = place {
            self.back.push(self.place());
            self.go(place);
        }
        true
    }

    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    // ---- finding ---------------------------------------------------------------------------

    pub fn find(&mut self, words: &str) {
        words.clone_into(&mut self.wanted);
        self.look();
        let from = self.place();
        let from = (self.doc.block_of(from) as u32, from.byte);
        let next = self.found.iter().position(|(block, range)| (*block, range.start) >= from);
        self.at = next.unwrap_or(0);
        self.show_found();
    }

    fn look(&mut self) {
        self.found.clear();
        self.at = 0;
        if self.wanted.is_empty() {
            return;
        }
        let exact = self.wanted.chars().any(char::is_uppercase);
        for (number, block) in self.doc.blocks.iter().enumerate() {
            let mut from = 0;
            while let Some(range) = find_in(&block.text[from..], &self.wanted, exact) {
                let range = from + range.start..from + range.end;
                from = range.end;
                self.found.push((number as u32, range.start as u32..range.end as u32));
                if self.found.len() == MOST {
                    return;
                }
            }
        }
    }

    pub fn found(&self) -> (usize, usize) {
        (if self.found.is_empty() { 0 } else { self.at + 1 }, self.found.len())
    }

    pub fn next_found(&mut self, by: isize) {
        if !self.found.is_empty() {
            self.at = (self.at as isize + by).rem_euclid(self.found.len() as isize) as usize;
            self.show_found();
        }
    }

    fn show_found(&mut self) {
        if let Some((block, range)) = self.found.get(self.at) {
            let row = self.row_of(*block, range.start + 1);
            self.rows.reveal(row);
        }
    }

    // ---- selection -------------------------------------------------------------------------

    pub fn selected_text(&self) -> Option<Cow<'_, str>> {
        let Range { start, end } = self.selection.range()?;
        let blocks = self.doc.blocks.get(start.0 as usize..=end.0 as usize)?;
        let mut out = String::new();
        for (number, block) in (start.0..).zip(blocks) {
            let from = if number == start.0 { start.1 as usize } else { 0 };
            let to = if number == end.0 { end.1 as usize } else { block.text.len() };
            if number > start.0 {
                out.push_str(if block.above == 0 { "\n" } else { "\n\n" });
            }
            out.push_str(block.text.get(from..to).unwrap_or_default());
        }
        Some(out.into())
    }

    pub fn select_all(&mut self) -> bool {
        let Some(last) = self.doc.blocks.len().checked_sub(1) else { return false };
        let end = (last as u32, self.doc.blocks[last].text.len() as u32);
        self.selection.set((0, 0)..end);
        true
    }

    pub fn select_word(&mut self, at: Point) {
        let Some(((block, byte), true)) = self.spot(at) else { return };
        if let Some(word) = word_at(&self.doc.blocks[block as usize].text, byte as usize) {
            self.selection.set_word((block, word.start as u32)..(block, word.end as u32));
        }
    }

    /// The place nearest to a cell of the widget, and whether it is on text.
    fn spot(&self, at: Point) -> Option<(Spot, bool)> {
        let (_, laid) = self.laid.as_ref()?;
        let number = (self.rows.first() + at.y - self.page.y).max(0) as usize;
        let Some(row) = laid.rows.get(number) else {
            let last = self.doc.blocks.len().checked_sub(1)?;
            return Some(((last as u32, self.doc.blocks[last].text.len() as u32), false));
        };
        let block = &self.doc.blocks[row.block as usize];
        let lead = width::of_text(&block.lead);
        let mut column = at.x - self.left - lead;
        let stretch = match &row.what {
            What::Words(range) => {
                if block.kind == Kind::Code {
                    column -= INSET;
                }
                range.clone()
            }
            What::Cells(first) => {
                let widths = laid.widths(row.block);
                let mut start = 0;
                let mut cell = 0;
                for (at, &wide) in widths.iter().enumerate() {
                    cell = at;
                    if column < start + wide + BETWEEN / 2 + 1 {
                        break;
                    }
                    start += wide + BETWEEN;
                }
                let stretch = laid.cells[*first as usize + cell].clone();
                column -= start + indent_right(block, &stretch, widths, cell, &block.text);
                stretch
            }
            _ => return Some(((row.block, 0), false)),
        };
        let words = &block.text[stretch.start as usize..stretch.end as usize];
        let under = byte_at(words, column.max(0));
        let byte = under.map_or(stretch.end, |byte| stretch.start + byte as u32);
        Some(((row.block, byte), under.is_some() && column >= 0))
    }

    // ---- painting --------------------------------------------------------------------------

    /// Lays it out for `area`; `cell` is a cell's pixels, none where no pictures can be shown.
    pub fn fit(&mut self, area: Rect, cell: Option<Size>) {
        let list = self.contents.as_ref().map_or(0, |contents| contents.columns(area.w));
        self.list = Rect { w: list, ..area };
        self.page = Rect { x: area.x + list, w: area.w - list, ..area };
        let page = self.page;
        let columns = (page.w - 4).clamp(4, WIDEST);
        let room = Room {
            columns,
            tallest: cell.map_or(0, |_| (page.h - 2).clamp(1, TALLEST)),
            cell: cell.unwrap_or(Size::new(8, 16)),
        };
        self.left = page.x + 1 + (page.w - 4 - columns).max(0) / 2;
        // a change of height alone lays out nothing anew
        let fits = self.laid.as_ref().is_some_and(|(had, _)| {
            (had.columns, had.cell, had.tallest > 0) == (room.columns, room.cell, room.tallest > 0)
        });
        if !fits {
            if self.laid.is_some() {
                self.goal = Some(self.place());
            }
            self.laid = Some((room, Laid::new(&self.doc.blocks, room)));
        }
        let total = self.laid.as_ref().map_or(0, |(_, laid)| laid.rows.len());
        self.rows.fit(page.h, i32::try_from(total).unwrap_or(i32::MAX));
        if let Some(goal) = self.goal.take() {
            self.go(goal);
        }
    }

    /// Paints it into `area`, on the ground `bg`.
    pub fn paint(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        surface: &Surface,
        cell: Option<Size>,
    ) {
        let bg = surface.ground;
        self.fit(area, cell);
        let (list, page) = (self.list.w, self.page);
        self.paint_rows(canvas, bg);
        self.rows.draw(canvas, page.right() - 1, page.y);
        if list > 0 {
            let at = self.place().target();
            if let Some(contents) = &mut self.contents {
                contents.paint(canvas, self.list, at, surface);
            }
        }
    }

    fn paint_rows(&mut self, canvas: &mut Canvas<'_>, bg: Color) {
        let Some((room, laid)) = &self.laid else { return };
        let (room, page, left) = (*room, self.page, self.left);
        canvas.scrolls(Rect { w: page.w - 1, ..page }, self.rows.first());
        let ground = canvas.theme().named("markdown.codeBlock", ThemeRole::Field);
        let selected = self.selection.range();
        let current = self.found.get(self.at);
        let first = self.rows.first() as usize;
        for (y, (number, row)) in
            (page.y..page.bottom()).zip(laid.rows.iter().enumerate().skip(first))
        {
            if row.what == What::Gap {
                continue;
            }
            let block = &self.doc.blocks[row.block as usize];
            let dim = TextStyle { fg: canvas.color(ThemeRole::Dim), bg, bold: false };
            let lead = width::of_text(&block.lead);
            canvas.text(left, y, &block.lead, dim);
            let is_first = number == 0
                || laid.rows[number - 1].block != row.block
                || laid.rows[number - 1].what == What::Gap;
            if let Some(mark) = block.mark.as_deref().filter(|_| is_first) {
                canvas.text(left + lead - width::of_text(mark), y, mark, dim);
            }
            let x = left + lead;
            let room_left = (room.columns - lead).max(1);
            let painter = Painter {
                block,
                number: row.block,
                bg,
                found: {
                    let from = self.found.partition_point(|(at, _)| *at < row.block);
                    let found = &self.found[from..];
                    &found[..found.partition_point(|(at, _)| *at == row.block)]
                },
                current,
                selected: selected.clone(),
            };
            match &row.what {
                What::Gap => {}
                What::Words(range) => {
                    if block.kind == Kind::Code {
                        let mut painter = painter;
                        if !ground.is_default() {
                            painter.bg = ground;
                            canvas.fill_rect(Rect::new(x, y, room_left, 1), ground);
                        }
                        painter.text(canvas, x + INSET, y, range.clone(), false);
                    } else {
                        painter.text(canvas, x, y, range.clone(), false);
                    }
                }
                What::Rule => {
                    let widths = laid.widths(row.block);
                    let wide = match block.kind {
                        Kind::Table(_) => {
                            widths.iter().sum::<i32>() + BETWEEN * (widths.len() as i32 - 1)
                        }
                        _ => room_left,
                    };
                    let color = canvas.color(ThemeRole::Border);
                    canvas.text(
                        x,
                        y,
                        &"─".repeat(wide.clamp(0, room_left) as usize),
                        TextStyle { fg: color, ..dim },
                    );
                }
                What::Cells(cells) => {
                    let widths = laid.widths(row.block);
                    let Kind::Table(table) = &block.kind else { continue };
                    let head_end =
                        table.cells.get(table.columns.saturating_sub(1)).map_or(0, |c| c.end);
                    let mut at = x;
                    for (column, &wide) in widths.iter().enumerate() {
                        if column > 0 {
                            let border = TextStyle { fg: canvas.color(ThemeRole::Border), ..dim };
                            canvas.text(at - 2, y, "│", border);
                        }
                        let stretch = laid.cells[*cells as usize + column].clone();
                        let right = indent_right(block, &stretch, widths, column, &block.text);
                        let is_head = table.head && stretch.start < head_end;
                        painter.text(canvas, at + right, y, stretch, is_head);
                        at += wide + BETWEEN;
                    }
                }
                What::Picture(of) => {
                    let Kind::Picture(picture) = &block.kind else { continue };
                    let size =
                        flow::shown(picture.size, Size::new(room_left, room.tallest), room.cell);
                    // painted once for all its rows that show
                    if *of == 0 || y == page.y {
                        let rect = Rect::new(x, y - i32::from(*of), size.w, size.h);
                        match self.pictures.get(&picture.source) {
                            Some(Shown::There(there)) => {
                                canvas.picture(rect, there.id(), page, bg);
                            }
                            _ => {
                                let seen = rect.intersect(page);
                                canvas.fill_rect(seen, ground);
                                let words = if block.text.is_empty() { "…" } else { &block.text };
                                let style = TextStyle { bg: ground, ..dim };
                                canvas.text_fit(seen.x, seen.y, seen.w, words, style);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The pictures on the screen and about to be that nobody draws yet.
    pub fn wants(&mut self) -> Vec<Wanted> {
        let Some((room, laid)) = &self.laid else { return Vec::new() };
        if room.tallest == 0 {
            return Vec::new();
        }
        let first = self.rows.first() as usize;
        let near = laid.rows.iter().skip(first).take(2 * self.page.h.max(0) as usize);
        let mut wanted = Vec::new();
        for row in near {
            let What::Picture(_) = row.what else { continue };
            let block = &self.doc.blocks[row.block as usize];
            let Kind::Picture(picture) = &block.kind else { continue };
            if self.pictures.contains_key(&picture.source) {
                continue;
            }
            let columns = (room.columns - width::of_text(&block.lead)).max(4);
            let cells = flow::shown(picture.size, Size::new(columns, room.tallest), room.cell);
            let size = Size::new(cells.w * room.cell.w, cells.h * room.cell.h);
            self.pictures.insert(Arc::clone(&picture.source), Shown::Coming);
            wanted.push(Wanted { name: Arc::clone(&picture.source), size });
        }
        wanted
    }

    pub fn drawn(&mut self, name: &Arc<str>, picture: Option<Picture>) {
        let shown = picture.map_or(Shown::Failed, Shown::There);
        self.pictures.insert(Arc::clone(name), shown);
    }

    // ---- keys and pointer ------------------------------------------------------------------

    pub fn key(&mut self, key: &KeyEvent, arrows: bool) -> bool {
        if key.ctrl || key.alt {
            return self.rows.key(key, arrows);
        }
        if key.key == Key::Escape && self.selection.clear() {
            return true;
        }
        if key.key == Key::Backspace
            && let Some(place) = self.back.pop()
        {
            self.go(place);
            return true;
        }
        if key.key == Key::Char {
            match key.ch {
                't' => {
                    let shows = self.list.w > 0;
                    if let Some(contents) = &mut self.contents {
                        contents.wanted = Some(!shows);
                        return true;
                    }
                }
                'n' | ']' => return self.step(true),
                'p' | '[' => return self.step(false),
                _ => {}
            }
        }
        self.rows.key(key, arrows)
    }

    fn step(&mut self, forward: bool) -> bool {
        let at = self.place().target();
        let target = self.contents.as_ref().and_then(|contents| contents.step(at, forward));
        if let Some(target) = target {
            self.go(Place::of_target(target));
        }
        self.contents.is_some()
    }

    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, cell: i32) -> bool {
        if self.list.w > 0
            && !self.selection.is_held()
            && let Some(contents) = &mut self.contents
        {
            match contents.mouse(event, origin, cell) {
                Hit::Go(target) => {
                    self.go(Place::of_target(target));
                    return true;
                }
                Hit::Used => return true,
                Hit::Nothing => {}
            }
        }
        let bar = origin.x + self.page.right() - 1;
        if !self.selection.is_held() && self.rows.mouse(event, bar, origin.y + self.page.y, cell) {
            return true;
        }
        let at = Point::new(event.x - origin.x, event.y - origin.y);
        match event.kind {
            MouseKind::Press if event.button == 0 && self.page.contains(at.x, at.y) => {
                let Some((spot, on_text)) = self.spot(at) else { return false };
                self.selection.press(spot, event.shift);
                self.pressed = on_text.then_some(spot);
                true
            }
            MouseKind::Motion if self.selection.is_held() => {
                let y = self.page.y + self.rows.follow(at.y - self.page.y);
                if let Some((to, _)) = self.spot(Point::new(at.x, y)) {
                    self.selection.drag(to);
                }
                true
            }
            MouseKind::Release if self.selection.is_held() => {
                let pressed = self.pressed.take();
                if self.selection.release() {
                    return true;
                }
                // a click: on a link, maybe
                let link = pressed.and_then(|(block, byte)| {
                    self.doc.blocks[block as usize].link_at(byte as usize).map(str::to_owned)
                });
                link.is_some_and(|link| !leads_out(&link) && self.follow(&link))
            }
            _ => false,
        }
    }

    /// Whether that looks different.
    pub fn pointer_left(&mut self) -> bool {
        self.contents.as_mut().is_some_and(Contents::pointer_left)
    }
}

/// How far a cell of a column that stands at its right edge is in.
fn indent_right(
    block: &Block,
    stretch: &Range<u32>,
    widths: &[i32],
    column: usize,
    text: &str,
) -> i32 {
    let Kind::Table(table) = &block.kind else { return 0 };
    // one written cell after the other has other columns
    let is_right = widths.len() == table.columns && table.right.get(column) == Some(&true);
    let words = text.get(stretch.start as usize..stretch.end as usize).unwrap_or_default();
    if is_right { (widths[column] - width::of_text(words)).max(0) } else { 0 }
}

/// What a row of a block's text is painted with.
struct Painter<'a> {
    block: &'a Block,
    number: u32,
    bg: Color,
    found: &'a [(u32, Range<u32>)],
    current: Option<&'a (u32, Range<u32>)>,
    selected: Option<Range<Spot>>,
}

impl Painter<'_> {
    /// One stretch of the block's text at (x, y), in pieces of one look each.
    fn text(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, stretch: Range<u32>, is_head: bool) {
        let block = self.block;
        let level = match block.kind {
            Kind::Heading(level) => level,
            _ => 0,
        };
        let (mut x, mut at) = (x, stretch.start);
        while at < stretch.end {
            let after = block.looks.partition_point(|look| look.end <= at);
            let (attr, token, mut end) = match block.looks.get(after) {
                Some(look) => (look.attr, look.token, look.end.min(stretch.end)),
                None => (Attr::NONE, TokenKind::Text, stretch.end),
            };
            let mut cut = |edge: u32| {
                if edge > at && edge < end {
                    end = edge;
                }
            };
            // only the next link's edges can end this piece
            let next = block.links.partition_point(|(range, _)| range.end <= at);
            if let Some((range, _)) = block.links.get(next) {
                cut(range.start);
                cut(range.end);
            }
            for (_, range) in self.found {
                cut(range.start);
                cut(range.end);
            }
            if let Some(selected) = &self.selected {
                for spot in [selected.start, selected.end] {
                    if spot.0 == self.number {
                        cut(spot.1);
                    }
                }
            }
            let link = block.link_at(at as usize);
            let (fg, mut bold, extra) =
                look(attr, token, level, block.kind == Kind::Code, link, canvas.theme());
            bold |= is_head;
            let mut style = TextStyle { fg, bg: self.bg, bold };
            let mut extra = extra;
            let found = self.found.iter().find(|(_, range)| range.contains(&at));
            if let Some(found) = found {
                let (with, line) = marked(canvas, style, Some(found) == self.current);
                style = with;
                extra = extra.with(line);
            }
            let spot = (self.number, at);
            if self.selected.as_ref().is_some_and(|selected| selected.contains(&spot)) {
                style = picked(canvas, style);
            }
            let words = &block.text[at as usize..end as usize];
            let wide = canvas.text(x, y, words, style);
            if extra != Style::NONE {
                canvas.style(x, y, wide, extra);
            }
            if let Some(url) = link.filter(|url| leads_out(url)) {
                canvas.link(x, y, wide, url);
            }
            x += width::of_text(words);
            at = end;
        }
    }
}

fn look(
    attr: Attr,
    token: TokenKind,
    level: u8,
    is_code_block: bool,
    link: Option<&str>,
    theme: &Theme,
) -> (Color, bool, Style) {
    let is = |wanted| attr.has(wanted);
    let fg = if is_code_block {
        theme.syntax_color(token)
    } else if is(Attr::MUTED) {
        theme.dim
    } else if link.is_some() {
        theme.syntax_color(TokenKind::Link)
    } else if is(Attr::CODE) {
        theme.named("markdown.code", ThemeRole::Accent)
    } else if level > 0 {
        if level <= 2 { theme.title } else { theme.accent }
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
    add(link.is_some() || level == 1, Style::UNDERLINE);
    if is_code_block && let Some(syntax) = &theme.syntax {
        add(true, syntax.style(token));
    }
    (fg, is(Attr::BOLD) || level > 0 || is_code_block && token.bold(), extra)
}
