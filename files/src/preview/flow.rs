//! Text that is read from top to bottom, as a book's or a web page's: its blocks, and the rows
//! they take at a width. A row is a stretch of its block's text, so a place in the text stays
//! the same one at every width.

use std::ops::Range;
use std::sync::Arc;

use qxtui::Size;
use qxtui::render::{grapheme, width};
use qxtui::text::markdown::Attr;
use qxtui::text::syntax::TokenKind;

/// How a block's text looks from where the look before it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub end: u32,
    pub attr: Attr,
    pub token: TokenKind,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: Kind,
    /// What every row of it begins with: the bars of quotes, the room of lists.
    pub lead: Arc<str>,
    /// What stands at the end of that in the first row: the bullet of a list, its number.
    pub mark: Option<Box<str>>,
    /// The blank rows above it, unless it is the first.
    pub above: u8,
    /// Its text. A line that ends in it ends on purpose.
    pub text: String,
    /// None when all of it is plain.
    pub looks: Vec<Look>,
    pub links: Vec<(Range<u32>, Arc<str>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Words,
    Heading(u8),
    Code,
    Rule,
    Table(Table),
    /// Its text is its description.
    Picture(Picture),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub columns: usize,
    /// Where each cell stands in the text, row after row, as many in each as there are columns.
    pub cells: Vec<Range<u32>>,
    /// Whether the first row names the columns.
    pub head: bool,
    /// The columns whose cells stand at their right edge.
    pub right: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Where it is: a name in the book, a file's path.
    pub source: Arc<str>,
    /// Its pixels.
    pub size: Size,
}

impl Block {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            lead: Arc::default(),
            mark: None,
            above: 1,
            text: text.into(),
            looks: Vec::new(),
            links: Vec::new(),
        }
    }

    /// The link a byte of the text belongs to.
    pub fn link_at(&self, byte: usize) -> Option<&str> {
        let after = self.links.partition_point(|(range, _)| range.end as usize <= byte);
        let (range, link) = self.links.get(after)?;
        (range.start as usize <= byte).then_some(link)
    }
}

/// The room text is laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub columns: i32,
    /// The rows a picture may take; none where pictures can't be shown.
    pub tallest: i32,
    /// The pixels of a cell.
    pub cell: Size,
}

/// A row, and the block it is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub block: u32,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The blank one above the block.
    Gap,
    Words(Range<u32>),
    /// One of a table: its stretches begin with this one of [`Laid::cells`].
    Cells(u32),
    /// The line across.
    Rule,
    /// So many rows from the picture's top.
    Picture(u16),
}

/// Blocks laid out for a width.
#[derive(Debug, Default)]
pub struct Laid {
    pub rows: Vec<Row>,
    /// What of the text stands in each column of the tables' rows.
    pub cells: Vec<Range<u32>>,
    /// The blocks that are tables, in their order, and how wide their columns are.
    widths: Vec<(u32, Vec<i32>)>,
}

/// The columns between those of a table, with the line in them.
pub const BETWEEN: i32 = 3;
/// A table whose columns would have less than this is written one cell after the other.
const NARROW: i32 = 8;
/// How far code stands in from the left.
pub const INSET: i32 = 2;

impl Laid {
    pub fn new(blocks: &[Block], room: Room) -> Self {
        let mut laid = Self::default();
        for (number, block) in blocks.iter().enumerate() {
            let number = number as u32;
            if number > 0 {
                let gap = Row { block: number, what: What::Gap };
                laid.rows.extend(std::iter::repeat_n(gap, block.above.into()));
            }
            let columns = (room.columns - width::of_text(&block.lead)).max(4);
            match &block.kind {
                Kind::Rule => laid.rows.push(Row { block: number, what: What::Rule }),
                Kind::Table(table) => laid.table(number, block, table, columns),
                Kind::Picture(picture) if room.tallest > 0 => {
                    let rows = shown(picture.size, Size::new(columns, room.tallest), room.cell).h;
                    let row = |row| Row { block: number, what: What::Picture(row as u16) };
                    laid.rows.extend((0..rows).map(row));
                }
                kind => {
                    let is_code = *kind == Kind::Code;
                    let columns = if is_code { (columns - INSET).max(1) } else { columns };
                    laid.words(number, block, 0..block.text.len(), columns, is_code);
                }
            }
        }
        laid
    }

    /// How wide the columns of a table are; one that is written cell after cell has the names
    /// of its columns in the first, and what they are in the second.
    pub fn widths(&self, block: u32) -> &[i32] {
        let found = self.widths.binary_search_by_key(&block, |&(block, _)| block);
        found.map_or(&[], |at| &self.widths[at].1)
    }

    fn words(&mut self, block: u32, of: &Block, text: Range<usize>, columns: i32, is_code: bool) {
        wrap(&of.text, text, columns, is_code, |stretch| {
            self.rows.push(Row { block, what: What::Words(stretch) });
        });
    }

    fn table(&mut self, number: u32, block: &Block, table: &Table, columns: i32) {
        let rows = || table.cells.chunks_exact(table.columns.max(1));
        let text = |cell: &Range<u32>| &block.text[cell.start as usize..cell.end as usize];
        let mut widths = vec![1; table.columns];
        for row in rows() {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = widest(text(cell)).max(*width);
            }
        }
        let room = columns - BETWEEN * (table.columns as i32 - 1);
        let is_whole = widths.iter().sum::<i32>() <= room;
        if !is_whole && !share(&mut widths, room) {
            self.listed(number, block, table, columns);
            return;
        }
        for (at, row) in rows().enumerate() {
            // rows of several lines each are told apart by a blank one
            if !is_whole && at > usize::from(table.head) {
                self.cells(number, widths.len(), &[]);
            }
            let mut lines: Vec<Vec<Range<u32>>> = Vec::new();
            for (cell, &width) in row.iter().zip(&widths) {
                let mut of = Vec::new();
                let range = cell.start as usize..cell.end as usize;
                wrap(&block.text, range, width, false, |stretch| of.push(stretch));
                lines.push(of);
            }
            self.cells(number, widths.len(), &lines);
            if at == 0 && table.head {
                self.rows.push(Row { block: number, what: What::Rule });
            }
        }
        self.widths.push((number, widths));
    }

    /// The rows of a table's row, whose cells take the lines `of` each column.
    fn cells(&mut self, block: u32, columns: usize, of: &[Vec<Range<u32>>]) {
        for line in 0..of.iter().map(Vec::len).max().unwrap_or(1) {
            self.rows.push(Row { block, what: What::Cells(self.cells.len() as u32) });
            let stretch = |column: usize| of.get(column)?.get(line).cloned();
            self.cells.extend((0..columns).map(|column| stretch(column).unwrap_or(0..0)));
        }
    }

    /// A table too wide for the room: each cell below the one before, beside its column's name.
    fn listed(&mut self, number: u32, block: &Block, table: &Table, columns: i32) {
        let mut rows = table.cells.chunks_exact(table.columns);
        let names = if table.head { rows.next().unwrap_or(&[]) } else { &[] };
        let text = |cell: &Range<u32>| &block.text[cell.start as usize..cell.end as usize];
        let widest = names.iter().map(|name| widest(text(name))).max().unwrap_or(0);
        let first = widest.min((columns - BETWEEN) / 3).max(1);
        let widths = vec![first, (columns - BETWEEN - first).max(1)];
        for (at, row) in rows.enumerate() {
            if at > 0 {
                self.rows.push(Row { block: number, what: What::Gap });
            }
            for (column, cell) in row.iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
                let range = |cell: &Range<u32>| cell.start as usize..cell.end as usize;
                if table.head {
                    let mut of = [Vec::new(), Vec::new()];
                    for ((of, cell), &width) in
                        of.iter_mut().zip([&names[column], cell]).zip(&widths)
                    {
                        wrap(&block.text, range(cell), width, false, |stretch| of.push(stretch));
                    }
                    self.cells(number, 2, &of);
                } else {
                    self.words(number, block, range(cell), columns, false);
                }
            }
        }
        self.widths.push((number, widths));
    }
}

/// The cells a picture takes in the room there is, never larger than it is itself.
pub fn shown(picture: Size, room: Size, cell: Size) -> Size {
    let [w, h] = [picture.w, picture.h].map(|side| f64::from(side.max(1)));
    let cell = [cell.w, cell.h].map(|side| f64::from(side.max(1)));
    let scale = (f64::from(room.w) * cell[0] / w).min(f64::from(room.h) * cell[1] / h).min(1.0);
    let fit = |side: f64, cell: f64, room: i32| {
        ((side * scale / cell).round() as i32).clamp(1, room.max(1))
    };
    Size::new(fit(w, cell[0], room.w), fit(h, cell[1], room.h))
}

fn widest(text: &str) -> i32 {
    text.split('\n').map(width::of_text).max().unwrap_or(0)
}

/// Gives the columns of a table the `room` there is: the narrow ones stay as they are, the
/// others share the rest. False if that leaves them too little.
fn share(widths: &mut [i32], room: i32) -> bool {
    let mut order: Vec<usize> = (0..widths.len()).collect();
    order.sort_by_key(|&column| widths[column]);
    let mut left = room;
    for (at, &column) in order.iter().enumerate() {
        let part = left / (order.len() - at) as i32;
        if widths[column] > part {
            if part < NARROW {
                return false;
            }
            widths[column] = part;
        }
        left -= widths[column];
    }
    true
}

/// Marks that don't begin a row, and ones that don't end one, in writing without blanks.
const CLOSING: &str =
    "、。，．・：；？！゛゜ー」』）】〕〉》］｝々ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ";
const OPENING: &str = "「『（【〔〈《［｛";

/// Cuts `range` of the text into rows of at most so many `columns`, at blanks and behind
/// hyphens and dashes; code (`anywhere`) is cut where the row is full.
fn wrap(
    text: &str,
    range: Range<usize>,
    columns: i32,
    anywhere: bool,
    mut put: impl FnMut(Range<u32>),
) {
    let text = &text[..range.end];
    let bytes = text.as_bytes();
    let mut row = |from: usize, to: usize| put(from as u32..to as u32);
    let (mut start, mut at, mut used) = (range.start, range.start, 0);
    // where the row could end and the next one begin, and the columns used up to there
    let mut fold: Option<(usize, usize, i32)> = None;
    while let Some(&byte) = bytes.get(at) {
        let is_plain = byte < 0x80 && bytes.get(at + 1).is_none_or(|&next| next < 0x80);
        if byte == b'\n' {
            row(start, at);
            at += 1;
            (start, used, fold) = (at, 0, None);
            continue;
        }
        if byte == b' ' && !anywhere {
            if used >= columns {
                row(start, at);
                (start, used, fold) = (at + 1, 0, None);
            } else {
                used += 1;
                fold = Some((at, at + 1, used));
            }
            at += 1;
            continue;
        }
        let (len, wide) = if is_plain {
            (1, 1)
        } else {
            let len = grapheme::first(&text[at..]).max(1);
            (len, width::of_text(&text[at..at + len]))
        };
        let end = at + len;
        let c = if is_plain { char::from(byte) } else { text[at..].chars().next().unwrap_or(' ') };
        if wide == 2 && at > start && !anywhere && !CLOSING.contains(c) {
            let before = text[..at].chars().next_back().unwrap_or(' ');
            if before != ' ' && !OPENING.contains(before) {
                fold = Some((at, at, used));
            }
        }
        while used + wide > columns && at > start {
            let (last, next, before) = fold.take().unwrap_or((at, at, used));
            row(start, last);
            (start, used) = (next, used - before);
        }
        used += wide;
        let may_fold = match c {
            '-' => {
                bytes.get(end).is_some_and(|next| next.is_ascii_alphabetic() || *next >= 0x80)
                    && at > start
                    && bytes[at - 1].is_ascii_alphanumeric()
            }
            '/' => at > start && bytes.get(end).is_some_and(u8::is_ascii_alphanumeric),
            '—' => text[end..].chars().next().is_some_and(char::is_alphanumeric),
            _ => {
                wide == 2
                    && !OPENING.contains(c)
                    && text[end..].chars().next().is_some_and(|next| !CLOSING.contains(next))
            }
        };
        if may_fold && !anywhere {
            fold = Some((end, end, used));
        }
        at = end;
    }
    row(start, range.end.max(start));
}
