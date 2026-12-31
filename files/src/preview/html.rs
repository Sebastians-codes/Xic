//! HTML read into what a reader sees of it: blocks of text one after the other. Nothing in it is
//! run or fetched, and where things stand on a page is left out.

use std::sync::Arc;

use qxtui::core::Cancel;
use qxtui::render::width;
use qxtui::text::markdown::Attr;
use qxtui::text::syntax::{Highlighter, TokenKind, for_written, guess};

use super::flow::{Block, Kind, Look, Picture, Table};
use super::markup::unescape;
use super::maths;
use super::tags::{Attributes, Tags, Token};

/// A text of more blocks than this is cut there, so that one of nothing but tags doesn't fill
/// the memory.
pub const MOST: usize = 300_000;
/// Named places of one page or chapter.
const NAMES: usize = 50_000;
/// No table is shown with more columns than this, and none needs to be counted further.
const WIDE: usize = 128;
/// How deep lists, quotes and tables are followed into one another.
const DEEP: usize = 64;
/// Lists and quotes that go deeper don't move further to the right.
const INDENT: i32 = 24;
/// Pictures smaller than this are part of the text, as a letter would be.
const SMALL: i32 = 48;

/// What is known about the world a page stands in.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    /// Where a link goes, from what is written in it; none for one that can't be followed.
    pub link: &'a dyn Fn(&str) -> Option<Arc<str>>,
    /// The picture meant, if it is there.
    pub picture: &'a dyn Fn(&str) -> Option<Picture>,
    /// Reading stops when this says so.
    pub cancel: &'a Cancel,
}

#[derive(Debug, Default)]
pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
    /// The names of places: each with its block, and the byte in that block's text.
    pub ids: Vec<(String, usize, u32)>,
}

pub fn read(text: &str, around: Around<'_>) -> Page {
    let head = &text.as_bytes()[..text.len().min(1000)];
    let is_xml = head.starts_with(b"<?xml") || head.windows(6).any(|bytes| bytes == b"xmlns=");
    let mut reader = Reader {
        around,
        tags: Tags::new(text),
        is_xml,
        page: Page::default(),
        settled: 0,
        line: Line::default(),
        open: Vec::new(),
        within: Within { lead: Arc::default(), under: Under::Text },
        mark: None,
        above: 1,
        bold: 0,
        italic: 0,
        strike: 0,
        code: 0,
        muted: 0,
        raised: 0,
        lowered: 0,
        link: None,
        tables: Vec::new(),
    };
    while let Some(token) = reader.tags.next() {
        match token {
            Token::Text(text) => reader.text(&text),
            Token::Open { name, attributes, empty } => {
                reader.open(&name, attributes, empty && is_xml);
                if empty && is_xml {
                    reader.close(&name);
                }
            }
            Token::Close(name) => reader.close(&name),
        }
        if around.cancel.is_cancelled() {
            break;
        }
        if reader.page.blocks.len() >= MOST {
            reader.end_block();
            reader.text("… and more, which is left out here.");
            break;
        }
    }
    reader.leave(0);
    reader.end_block();
    reader.page
}

/// The block that is being read.
#[derive(Default)]
struct Line {
    text: String,
    looks: Vec<Look>,
    links: Vec<(std::ops::Range<u32>, Arc<str>)>,
    /// A blank that shows if something follows, and how it looks.
    blank: Option<Attr>,
    /// The bytes of `text` that `column` has counted.
    counted: usize,
    column: usize,
}

impl Line {
    /// The characters of the last line so far; each is counted once.
    fn column(&mut self) -> usize {
        let new = &self.text[self.counted..];
        match new.rfind('\n') {
            Some(at) => self.column = new[at + 1..].chars().count(),
            None => self.column += new.chars().count(),
        }
        self.counted = self.text.len();
        self.column
    }
}

/// What text is in.
#[derive(Clone)]
struct Within {
    lead: Arc<str>,
    under: Under,
}

#[derive(Clone, PartialEq)]
enum Under {
    Text,
    Heading(u8),
    /// Code in this language, if one is named.
    Code(Option<String>),
}

/// The elements that change what is in them. Paragraphs and the like only end a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tag {
    List,
    Item,
    Terms,
    Term,
    Meaning,
    Quote,
    Code,
    Heading,
    Note,
    Table,
    Row,
    Cell,
    Caption,
}

struct Open {
    tag: Tag,
    /// What it was in.
    outer: Within,
    /// What was open of bold and the like, to be so again behind it.
    looks: [u32; 5],
    /// The number of a list's next item, and how they are written.
    list: Option<List>,
}

#[derive(Clone, Copy)]
struct List {
    next: i64,
    step: i64,
    style: Style,
    /// Whether nothing of it came yet.
    is_first: bool,
    /// The blocks there were when its last item began.
    from: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Bullet(char),
    Digits,
    Letters(bool),
    Roman(bool),
}

struct Frame {
    /// The first block of its cells.
    first: usize,
    /// The first name of a place in it.
    ids: usize,
    rows: Vec<Vec<CellAt>>,
    /// For how many more rows each column is taken by a cell above.
    taken: Vec<u32>,
}

struct CellAt {
    column: usize,
    blocks: std::ops::Range<usize>,
    is_head: bool,
    is_right: bool,
}

struct Reader<'a> {
    around: Around<'a>,
    tags: Tags<'a>,
    /// In XML `<a/>` is a whole element.
    is_xml: bool,
    page: Page,
    /// The names of places that need no second look when nothing came of a block.
    settled: usize,
    line: Line,
    open: Vec<Open>,
    within: Within,
    /// The bullet or number for the next block.
    mark: Option<Box<str>>,
    /// The blank rows above the next block.
    above: u8,
    bold: u32,
    italic: u32,
    strike: u32,
    code: u32,
    muted: u32,
    raised: u32,
    lowered: u32,
    link: Option<Arc<str>>,
    tables: Vec<Frame>,
}

/// What of a tag's attributes is of use.
#[derive(Default)]
struct Of<'a> {
    id: Option<&'a str>,
    href: Option<&'a str>,
    source: Option<&'a str>,
    alt: Option<&'a str>,
    class: &'a str,
    is_hidden: bool,
    is_checked: bool,
    is_right: bool,
    kind: &'a str,
    start: Option<i64>,
    is_reversed: bool,
    columns: u32,
    rows: u32,
}

impl<'a> Of<'a> {
    fn new(attributes: Attributes<'a>) -> Self {
        let mut of = Self { columns: 1, rows: 1, ..Self::default() };
        for (name, value) in attributes.each() {
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            if is("id") || is("name") && of.id.is_none() || is("xml:id") {
                of.id = Some(value).filter(|id| !id.is_empty());
            } else if is("href") || is("xlink:href") {
                of.href = Some(value);
            } else if is("src") {
                of.source = Some(value);
            } else if is("alt") {
                of.alt = Some(value);
            } else if is("class") {
                of.class = value;
            } else if is("hidden") {
                of.is_hidden = true;
            } else if is("checked") {
                of.is_checked = true;
            } else if is("reversed") {
                of.is_reversed = true;
            } else if is("type") {
                of.kind = value;
            } else if is("start") || is("value") {
                of.start = value.trim().parse().ok().filter(|n: &i64| n.abs() < 1_000_000_000);
            } else if is("colspan") {
                of.columns = value.trim().parse().unwrap_or(1).clamp(1, 1000);
            } else if is("rowspan") {
                of.rows = value.trim().parse().unwrap_or(1).clamp(1, 1000);
            } else if is("align") {
                of.is_right = value.eq_ignore_ascii_case("right");
            } else if is("style") {
                let mut style = value.to_ascii_lowercase();
                style.retain(|c| !c.is_ascii_whitespace());
                of.is_hidden |= style.contains("display:none");
                of.is_right |= style.contains("text-align:right");
            }
        }
        of
    }

    fn is_of(&self, classes: &[&str]) -> bool {
        self.class.split_ascii_whitespace().any(|class| classes.contains(&class))
    }

    /// The language its class names: `language-rust`, `sourceCode rust`.
    fn language(&self) -> Option<String> {
        let mut classes = self.class.split_ascii_whitespace();
        let named = classes.clone().find_map(|class| {
            ["language-", "lang-", "highlight-", "brush:"]
                .iter()
                .find_map(|it| class.strip_prefix(it))
        });
        let name = named.or_else(|| {
            classes.find(|class| *class == "sourceCode").and_then(|_| classes.next())
        })?;
        Some(name.to_ascii_lowercase())
    }
}

/// Tags that never have anything in them.
const VOID: [&str; 12] =
    ["img", "image", "br", "hr", "input", "meta", "link", "base", "wbr", "col", "source", "embed"];

/// The page numbers of the printed book, which stand in the middle of the text.
const PAGE_NUMBERS: [&str; 5] =
    ["pagenum", "pageno", "pagebreak", "page-number", "x-ebookmaker-pageno"];

impl Reader<'_> {
    // ---- tags ------------------------------------------------------------------------------

    fn open(&mut self, name: &str, attributes: Attributes<'_>, is_whole: bool) {
        match name {
            "script" | "style" | "textarea" | "title" => {
                let inside = if is_whole { "" } else { self.tags.raw(name) };
                if name == "title" && self.page.title.is_empty() {
                    let words: Vec<_> = inside.split_ascii_whitespace().collect();
                    self.page.title = unescape(&words.join(" ")).into_owned();
                }
                return;
            }
            "template" | "iframe" | "select" | "canvas" | "audio" | "video" | "datalist" => {
                return self.skip(name, is_whole);
            }
            _ => {}
        }
        let of = Of::new(attributes);
        if let Some(id) = of.id.filter(|_| self.page.ids.len() < NAMES) {
            let id = unescape(id).into_owned();
            self.page.ids.push((id, self.page.blocks.len(), self.line.text.len() as u32));
        }
        if of.is_hidden || of.is_of(&PAGE_NUMBERS) {
            if !VOID.contains(&name) {
                self.skip(name, is_whole);
            }
            return;
        }
        match name {
            "br" => self.new_line(),
            "hr" => {
                self.end_block();
                self.push(Kind::Rule);
            }
            "img" => self.picture(of.source.unwrap_or_default(), of.alt.unwrap_or_default()),
            "input" if matches!(of.kind, "checkbox" | "radio") => {
                self.text(if of.is_checked { "☑ " } else { "☐ " });
            }
            "svg" if !is_whole => self.drawing(),
            "math" if !is_whole => {
                let written = maths::read(&mut self.tags);
                self.text(&written);
            }
            "a" => {
                self.link = of.href.and_then(|href| (self.around.link)(&unescape(href)));
            }
            "b" | "strong" => self.bold += 1,
            "i" | "em" | "cite" | "var" | "dfn" => self.italic += 1,
            "s" | "del" | "strike" => self.strike += 1,
            "code" | "tt" | "kbd" | "samp" => {
                self.code += 1;
                if let Under::Code(language @ None) = &mut self.within.under
                    && self.line.text.is_empty()
                {
                    *language = of.language();
                }
            }
            "sup" => self.raised += 1,
            "sub" => self.lowered += 1,
            "q" => self.text("“"),
            "ul" | "ol" | "menu" | "dir" => self.list(name == "ol", &of),
            "li" => self.item(of.start),
            "dl" => self.enter(Tag::Terms, |_| {}),
            "dt" => {
                self.end_term();
                self.enter(Tag::Term, |_| {});
                self.bold += 1;
            }
            "dd" => {
                self.end_term();
                self.enter(Tag::Meaning, |within| within.lead = longer(&within.lead, "    "));
                self.above = 0;
            }
            "blockquote" => {
                self.enter(Tag::Quote, |within| within.lead = longer(&within.lead, "│ "))
            }
            "pre" | "listing" | "xmp" => {
                let language = of.language();
                self.enter(Tag::Code, |within| within.under = Under::Code(language));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.leave_to(Tag::Heading);
                let level = name.as_bytes()[1] - b'0';
                self.enter(Tag::Heading, |within| within.under = Under::Heading(level));
                self.above = self.above.max(if level <= 2 { 2 } else { 1 });
            }
            "figcaption" => {
                self.enter(Tag::Note, |_| {});
                self.muted += 1;
            }
            "table" => self.table(),
            "caption" => self.enter(Tag::Caption, |_| {}),
            "thead" | "tbody" | "tfoot" => self.end_row(),
            "tr" => self.row(),
            "td" | "th" => self.cell(name == "th", &of),
            _ if ends_block(name) => self.end_block(),
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        let tag = match name {
            "a" => return self.link = None,
            "b" | "strong" => return self.bold = self.bold.saturating_sub(1),
            "i" | "em" | "cite" | "var" | "dfn" => {
                return self.italic = self.italic.saturating_sub(1);
            }
            "s" | "del" | "strike" => return self.strike = self.strike.saturating_sub(1),
            "code" | "tt" | "kbd" | "samp" => return self.code = self.code.saturating_sub(1),
            "sup" => return self.raised = self.raised.saturating_sub(1),
            "sub" => return self.lowered = self.lowered.saturating_sub(1),
            "q" => return self.text("”"),
            "ul" | "ol" | "menu" | "dir" => Tag::List,
            "li" => Tag::Item,
            "dl" => Tag::Terms,
            "dt" => Tag::Term,
            "dd" => Tag::Meaning,
            "blockquote" => Tag::Quote,
            "pre" | "listing" | "xmp" => Tag::Code,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Tag::Heading,
            "figcaption" => Tag::Note,
            "table" => Tag::Table,
            "tr" => Tag::Row,
            "td" | "th" => Tag::Cell,
            "caption" => Tag::Caption,
            _ if ends_block(name) => return self.end_block(),
            _ => return,
        };
        self.leave_to(tag);
    }

    /// Goes past an element and all there is in it.
    fn skip(&mut self, name: &str, is_whole: bool) {
        let mut depth = usize::from(!is_whole);
        while depth > 0 {
            match self.tags.next() {
                Some(Token::Open { name: other, empty, .. })
                    if other == name && !(empty && self.is_xml) =>
                {
                    depth += 1;
                }
                Some(Token::Open { name, empty: false, .. })
                    if matches!(&*name, "script" | "style") =>
                {
                    self.tags.raw(&name);
                }
                Some(Token::Close(other)) if other == name => depth -= 1,
                None => return,
                _ => {}
            }
        }
    }

    // ---- what is in what -------------------------------------------------------------------

    fn enter(&mut self, tag: Tag, change: impl FnOnce(&mut Within)) {
        self.end_block();
        if self.open.len() == DEEP {
            return;
        }
        let looks = [self.bold, self.italic, self.strike, self.code, self.muted];
        self.open.push(Open { tag, outer: self.within.clone(), looks, list: None });
        change(&mut self.within);
    }

    /// Ends the innermost element of this kind, and all in it. One around the cell of a table
    /// isn't ended from in there.
    fn leave_to(&mut self, tag: Tag) {
        let is_table = matches!(tag, Tag::Table | Tag::Row | Tag::Cell | Tag::Caption);
        for at in (0..self.open.len()).rev() {
            let here = self.open[at].tag;
            if here == tag {
                return self.leave(at);
            }
            if here == Tag::Table || !is_table && here == Tag::Cell {
                break;
            }
        }
        self.end_block();
    }

    /// Ends the elements from this one on.
    fn leave(&mut self, from: usize) {
        while self.open.len() > from {
            self.end_block();
            let Some(open) = self.open.pop() else { return };
            self.within = open.outer;
            [self.bold, self.italic, self.strike, self.code, self.muted] = open.looks;
            match open.tag {
                Tag::Item => self.mark = None,
                Tag::Cell => self.end_cell(),
                Tag::Table => self.end_table(),
                // what stands above a table is no part of it
                Tag::Caption => {
                    if let Some(frame) =
                        self.tables.last_mut().filter(|frame| frame.rows.is_empty())
                    {
                        (frame.first, frame.ids) = (self.page.blocks.len(), self.page.ids.len());
                    }
                }
                _ => {}
            }
        }
    }

    /// The list, the cell or the quote one is in, whichever is the innermost.
    fn innermost(&self, tags: &[Tag]) -> Option<usize> {
        self.open.iter().rposition(|open| tags.contains(&open.tag))
    }

    fn list(&mut self, is_ordered: bool, of: &Of<'_>) {
        let depth = self.open.iter().filter(|open| open.tag == Tag::List).count();
        let style = if !is_ordered {
            Style::Bullet(['•', '◦', '▪'][depth.min(2)])
        } else {
            match of.kind {
                "a" => Style::Letters(false),
                "A" => Style::Letters(true),
                "i" => Style::Roman(false),
                "I" => Style::Roman(true),
                _ => Style::Digits,
            }
        };
        let is_inner = self
            .innermost(&[Tag::Item, Tag::Cell])
            .is_some_and(|at| self.open[at].tag == Tag::Item);
        self.enter(Tag::List, |_| {});
        let step = if of.is_reversed { -1 } else { 1 };
        let list = List { next: of.start.unwrap_or(1), step, style, is_first: !is_inner, from: 0 };
        if let Some(open) = self.open.last_mut().filter(|open| open.tag == Tag::List) {
            open.list = Some(list);
        }
    }

    fn item(&mut self, value: Option<i64>) {
        if let Some(at) = self.innermost(&[Tag::Item, Tag::List, Tag::Cell])
            && self.open[at].tag == Tag::Item
        {
            self.leave(at);
        }
        self.end_block();
        let blocks = self.page.blocks.len();
        let at = self.innermost(&[Tag::List, Tag::Cell]);
        let list = at.and_then(|at| self.open[at].list.as_mut());
        let (mark, is_apart) = match list {
            None => ("• ".to_owned(), false),
            Some(list) => {
                let number = value.unwrap_or(list.next);
                // items of several paragraphs stand apart, others close together
                let is_apart = list.is_first
                    || blocks > list.from + 1
                        && list.from > 0
                        && self.page.blocks[list.from + 1..]
                            .iter()
                            .any(|block| block.mark.is_none() && block.above > 0);
                (list.next, list.is_first, list.from) =
                    (number.saturating_add(list.step), false, blocks);
                let mark = match list.style {
                    Style::Bullet(c) => format!("{c} "),
                    Style::Digits => format!("{:>4}", format!("{number}. ")),
                    Style::Letters(large) => {
                        format!("{:>4}", format!("{}. ", letters(number, large)))
                    }
                    Style::Roman(large) => format!("{:>6}", format!("{}. ", roman(number, large))),
                };
                (mark, is_apart)
            }
        };
        let blanks = " ".repeat(width::of_text(&mark) as usize);
        self.enter(Tag::Item, |within| within.lead = longer(&within.lead, &blanks));
        self.above = u8::from(is_apart);
        self.mark = Some(mark.into());
    }

    fn end_term(&mut self) {
        if let Some(at) = self.innermost(&[Tag::Term, Tag::Meaning, Tag::Terms, Tag::Cell])
            && matches!(self.open[at].tag, Tag::Term | Tag::Meaning)
        {
            self.leave(at);
        }
    }

    // ---- text ------------------------------------------------------------------------------

    fn attr(&self) -> Attr {
        let mut attr = Attr::NONE;
        for (is, add) in [
            (self.bold > 0, Attr::BOLD),
            (self.italic > 0, Attr::ITALIC),
            (self.strike > 0, Attr::STRIKE),
            (self.code > 0, Attr::CODE),
            (self.muted > 0, Attr::MUTED),
            (self.link.is_some(), Attr::LINK),
        ] {
            if is {
                attr |= add;
            }
        }
        attr
    }

    fn text(&mut self, text: &str) {
        if matches!(self.within.under, Under::Code(_)) {
            // the line end right behind the tag is no part of it
            let text = if self.line.text.is_empty() {
                text.strip_prefix("\r\n").or_else(|| text.strip_prefix('\n')).unwrap_or(text)
            } else {
                text
            };
            for (at, line) in text.split('\n').enumerate() {
                if at > 0 {
                    self.line.text.push('\n');
                }
                for (at, part) in line.split('\t').enumerate() {
                    if at > 0 {
                        let column = self.line.column();
                        self.line.text.push_str(&"    "[column % 4..]);
                    }
                    self.line.text.extend(part.chars().filter(|c| !is_unseen(*c)));
                }
            }
            return;
        }
        let attr = self.attr();
        let mut words = text.split(|c: char| c.is_ascii_whitespace());
        let first = words.next().unwrap_or_default();
        self.word(first, attr);
        for word in words {
            // blanks where the look changes have only what is the same on both sides
            self.line.blank.get_or_insert(attr);
            self.word(word, attr);
        }
    }

    /// Adds text without blanks.
    fn word(&mut self, word: &str, attr: Attr) {
        if word.is_empty() {
            return;
        }
        let raised = if self.raised > 0 {
            super::maths::raise(word, true)
        } else if self.lowered > 0 {
            super::maths::raise(word, false)
        } else {
            None
        };
        let word = raised.as_deref().unwrap_or(word);
        let line = &mut self.line;
        if let Some(blank) = line.blank.take()
            && !line.text.is_empty()
            && !line.text.ends_with('\n')
        {
            line.text.push(' ');
            look(line, both(blank, attr));
        }
        let from = line.text.len() as u32;
        if word.is_ascii() && !word.bytes().any(|byte| byte.is_ascii_control()) {
            line.text.push_str(word);
        } else {
            line.text.extend(word.chars().filter(|c| !is_unseen(*c)));
        }
        look(line, attr);
        if let Some(link) = &self.link {
            let end = line.text.len() as u32;
            match line.links.last_mut() {
                // the blank between two words of a link belongs to it
                Some((range, last)) if Arc::ptr_eq(last, link) && range.end + 1 >= from => {
                    range.end = end;
                }
                _ => line.links.push((from..end, Arc::clone(link))),
            }
        }
    }

    fn new_line(&mut self) {
        self.line.blank = None;
        if !self.line.text.is_empty() {
            self.line.text.push('\n');
            let attr = self.attr();
            look(&mut self.line, attr);
        }
    }

    fn picture(&mut self, source: &str, alt: &str) {
        let alt = unescape(alt);
        let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
        let picture = (self.around.picture)(&unescape(source));
        match picture {
            Some(picture) if picture.size.w >= SMALL && picture.size.h >= SMALL => {
                self.end_block();
                self.line.text = alt;
                self.push(Kind::Picture(picture));
            }
            _ if alt.is_empty() => {}
            _ => {
                self.muted += 1;
                self.text(&format!("[{alt}]"));
                self.muted -= 1;
            }
        }
    }

    /// A drawing that is part of the page: only a picture in it is shown, as the covers of
    /// books have it.
    fn drawing(&mut self) {
        let mut depth = 1;
        while depth > 0 {
            match self.tags.next() {
                Some(Token::Open { name, attributes, empty }) => {
                    if name == "svg" && !empty {
                        depth += 1;
                    } else if name == "image" {
                        let of = Of::new(attributes);
                        self.picture(of.href.unwrap_or_default(), "");
                    }
                }
                Some(Token::Close(name)) if name == "svg" => depth -= 1,
                None => return,
                _ => {}
            }
        }
    }

    // ---- blocks ----------------------------------------------------------------------------

    /// Ends the block that is being read, if there is anything in it.
    fn end_block(&mut self) {
        self.line.blank = None;
        let kept = self.line.text.trim_end_matches([' ', '\n']).len();
        if kept == 0 && !matches!(self.within.under, Under::Code(_)) {
            self.line = Line::default();
            // names of places in what was nothing are those of what comes next
            let next = self.page.blocks.len();
            let fresh = &mut self.page.ids[self.settled..];
            for id in fresh.iter_mut().rev().take_while(|id| id.1 == next) {
                id.2 = 0;
            }
            self.settled = self.page.ids.len();
            return;
        }
        if kept == 0 {
            self.line = Line::default();
            return;
        }
        self.line.text.truncate(kept);
        let kept = kept as u32;
        self.line.looks.retain_mut(|look| {
            let begins_before = look.end <= kept;
            look.end = look.end.min(kept);
            begins_before || look.end == kept
        });
        self.line.links.retain_mut(|(range, _)| {
            range.end = range.end.min(kept);
            range.start < range.end
        });
        let kind = match &self.within.under {
            Under::Text => Kind::Words,
            Under::Heading(level) => Kind::Heading(*level),
            Under::Code(language) => {
                self.line.looks = colours(&self.line.text, language.as_deref());
                self.line.links.clear();
                Kind::Code
            }
        };
        self.push(kind);
    }

    /// Adds what was read as a block of this kind.
    fn push(&mut self, kind: Kind) {
        let mut line = std::mem::take(&mut self.line);
        line.looks.dedup_by_key(|look| look.end);
        if line.looks.iter().all(|look| look.attr == Attr::NONE && look.token == TokenKind::Text) {
            line.looks.clear();
        }
        self.page.blocks.push(Block {
            kind,
            lead: Arc::clone(&self.within.lead),
            mark: self.mark.take(),
            above: std::mem::replace(&mut self.above, 1),
            text: line.text,
            looks: line.looks,
            links: line.links,
        });
    }

    // ---- tables ----------------------------------------------------------------------------

    fn table(&mut self) {
        let depth = self.open.len();
        self.enter(Tag::Table, |_| {});
        if self.open.len() > depth {
            self.tables.push(Frame {
                first: self.page.blocks.len(),
                ids: self.page.ids.len(),
                rows: Vec::new(),
                taken: Vec::new(),
            });
        }
    }

    /// Whether the innermost table is one that is being read, and not one too deep for that.
    fn is_in_table(&self) -> bool {
        self.innermost(&[Tag::Table]).is_some()
    }

    fn end_row(&mut self) {
        if self.is_in_table() {
            self.leave_to(Tag::Row);
        }
    }

    fn row(&mut self) {
        self.end_row();
        if let Some(frame) = self.tables.last_mut() {
            frame.rows.push(Vec::new());
            frame.taken.iter_mut().for_each(|rows| *rows = rows.saturating_sub(1));
            self.enter(Tag::Row, |_| {});
        }
    }

    fn cell(&mut self, is_head: bool, of: &Of<'_>) {
        if !self.is_in_table() {
            return self.end_block();
        }
        self.leave_to(Tag::Cell);
        if self.innermost(&[Tag::Row, Tag::Table]).is_none_or(|at| self.open[at].tag == Tag::Table)
        {
            self.row();
        }
        let depth = self.open.len();
        self.enter(Tag::Cell, |_| {});
        if self.open.len() == depth {
            return;
        }
        [self.bold, self.italic, self.strike, self.code] = [u32::from(is_head), 0, 0, 0];
        self.link = None;
        let first = self.page.blocks.len();
        if let Some(frame) = self.tables.last_mut()
            && let Some(row) = frame.rows.last_mut()
        {
            let column =
                frame.taken.iter().position(|&rows| rows == 0).unwrap_or(frame.taken.len());
            let columns = (of.columns as usize).min(WIDE.saturating_sub(column));
            if frame.taken.len() < column + columns {
                frame.taken.resize(column + columns, 0);
            }
            frame.taken[column..column + columns].fill(of.rows);
            row.push(CellAt { column, blocks: first..first, is_head, is_right: of.is_right });
        }
    }

    fn end_cell(&mut self) {
        let end = self.page.blocks.len();
        let cell = self.tables.last_mut().and_then(|frame| frame.rows.last_mut()?.last_mut());
        if let Some(cell) = cell {
            cell.blocks.end = end;
        }
        self.above = 1;
    }

    /// Makes one block of a table that is one. Those that only put things beside each other are
    /// left as the blocks they hold.
    fn end_table(&mut self) {
        let Some(mut frame) = self.tables.pop() else { return };
        frame.rows.retain(|row| row.iter().any(|cell| !cell.blocks.is_empty()));
        let blocks = &self.page.blocks[frame.first..];
        let columns = frame.taken.len();
        let cells: usize = frame.rows.iter().map(Vec::len).sum();
        let held: usize = frame.rows.iter().flatten().map(|cell| cell.blocks.len()).sum();
        let is_plain =
            blocks.iter().all(|block| matches!(block.kind, Kind::Words) && block.text.len() < 2000);
        let is_table = (2..=64).contains(&columns)
            && frame.rows.len() > 1
            && columns * frame.rows.len() <= cells * 20 + 200
            && held == blocks.len()
            && held <= cells * 8
            && is_plain;
        if !is_table {
            return;
        }
        let head = frame.rows.first().is_some_and(|row| row.iter().all(|cell| cell.is_head));
        let mut table = Table { columns, cells: Vec::new(), head, right: vec![true; columns] };
        let mut line = Line::default();
        // where each block's text went
        let mut begins = vec![0; blocks.len()];
        for (number, row) in frame.rows.iter().enumerate() {
            let mut row = row.iter().peekable();
            for column in 0..columns {
                if column > 0 {
                    line.text.push('\t');
                } else if number > 0 {
                    line.text.push('\n');
                }
                look(&mut line, Attr::NONE);
                let from = line.text.len() as u32;
                if let Some(cell) = row.next_if(|cell| cell.column == column) {
                    if !(number == 0 && head) && !cell.blocks.is_empty() {
                        table.right[column] &= cell.is_right;
                    }
                    for at in cell.blocks.clone() {
                        if line.text.len() as u32 > from {
                            line.text.push('\n');
                            look(&mut line, Attr::NONE);
                        }
                        begins[at - frame.first] = line.text.len() as u32;
                        join(&mut line, &blocks[at - frame.first]);
                    }
                }
                table.cells.push(from..line.text.len() as u32);
            }
        }
        for id in &mut self.page.ids[frame.ids..] {
            let within = begins.get(id.1.saturating_sub(frame.first)).copied().unwrap_or(0);
            (id.1, id.2) = (frame.first, within + id.2);
        }
        self.page.blocks.truncate(frame.first);
        self.line = line;
        self.above = 1;
        self.push(Kind::Table(table));
    }
}

/// Puts a block's text at the end of a line, its bullet too.
fn join(line: &mut Line, block: &Block) {
    if let Some(mark) = &block.mark {
        line.text.push_str(mark.trim_start());
        look(line, Attr::MUTED);
    }
    let by = line.text.len() as u32;
    line.text.push_str(&block.text);
    if block.looks.is_empty() {
        look(line, Attr::NONE);
    }
    line.looks.extend(block.looks.iter().map(|look| Look { end: look.end + by, ..*look }));
    let links = block.links.iter();
    line.links.extend(links.map(|(at, link)| (at.start + by..at.end + by, Arc::clone(link))));
}

/// Gives this look to what was added to the line.
fn look(line: &mut Line, attr: Attr) {
    let end = line.text.len() as u32;
    match line.looks.last_mut() {
        Some(last) if last.end == end => {}
        Some(last) if last.attr == attr && last.token == TokenKind::Text => last.end = end,
        None if end == 0 => {}
        _ => line.looks.push(Look { end, attr, token: TokenKind::Text }),
    }
}

/// What two looks have in common.
fn both(a: Attr, b: Attr) -> Attr {
    [Attr::BOLD, Attr::ITALIC, Attr::STRIKE, Attr::CODE, Attr::LINK, Attr::MUTED]
        .into_iter()
        .filter(|&attr| a.has(attr) && b.has(attr))
        .fold(Attr::NONE, |all, attr| all | attr)
}

/// Characters that show nothing and only say where a word may be cut, and ones that say
/// something to a terminal.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}' | '\u{feff}' | '\u{2060}') || c.is_control()
}

fn longer(lead: &Arc<str>, by: &str) -> Arc<str> {
    if width::of_text(lead) + width::of_text(by) > INDENT {
        return Arc::clone(lead);
    }
    format!("{lead}{by}").into()
}

/// The elements that stand on lines of their own.
fn ends_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "nav"
            | "figure"
            | "address"
            | "form"
            | "fieldset"
            | "legend"
            | "details"
            | "summary"
            | "hgroup"
            | "center"
            | "body"
            | "html"
            | "option"
            | "frameset"
            | "noframes"
    )
}

fn colours(code: &str, language: Option<&str>) -> Vec<Look> {
    // books seldom name one, so an unnamed block is guessed at, chapter by chapter as it is read
    let found = match language {
        Some(written) => for_written(written),
        None => guess(code),
    };
    let Some(language) = found else { return Vec::new() };
    let mut highlighter = Highlighter::new(Some(language));
    let (mut looks, mut from) = (Vec::new(), 0);
    let mut add = |end: usize, token| {
        if looks.last().is_none_or(|last: &Look| last.end < end as u32) {
            looks.push(Look { end: end as u32, attr: Attr::NONE, token });
        }
    };
    for line in code.split('\n') {
        for token in highlighter.line(line) {
            if token.start > 0 {
                add(from + token.start, TokenKind::Text);
            }
            add(from + token.start + token.len, token.kind);
        }
        from += line.len() + 1;
        add(from.min(code.len()), TokenKind::Text);
    }
    looks
}

/// 1 is a, 26 is z, 27 is aa.
fn letters(number: i64, large: bool) -> String {
    let mut left = number;
    if left < 1 {
        return number.to_string();
    }
    let mut out = Vec::new();
    while left > 0 {
        left -= 1;
        out.push((left % 26) as u8 + if large { b'A' } else { b'a' });
        left /= 26;
    }
    out.iter().rev().map(|&byte| char::from(byte)).collect()
}

fn roman(number: i64, large: bool) -> String {
    if !(1..4000).contains(&number) {
        return number.to_string();
    }
    let mut left = number;
    let mut out = String::new();
    for (value, sign) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ] {
        while left >= value {
            left -= value;
            out += sign;
        }
    }
    if large { out.to_uppercase() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostile_page_takes_no_longer_than_its_length() {
        let cancel = Cancel::default();
        let around = Around { link: &|_| None, picture: &|_| None, cancel: &cancel };
        let cells = "<td colspan=100 rowspan=1000>x";
        let begun = std::time::Instant::now();
        for text in [
            "<p id=a></p>".repeat(200_000),
            format!("<pre>{}</pre>", "<b>\t</b>".repeat(200_000)),
            format!("<table><tr>{}</table>", cells.repeat(100_000)),
        ] {
            read(&text, around);
        }
        assert!(begun.elapsed() < std::time::Duration::from_secs(20), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_tab_in_code_goes_to_the_next_stop_of_its_line() {
        let cancel = Cancel::default();
        let around = Around { link: &|_| None, picture: &|_| None, cancel: &cancel };
        let page = read("<pre>a\tb<b>cd</b>\te<br>\tf\n12345\tg</pre>", around);
        assert_eq!(page.blocks[0].text, "a   bcd e\n    f\n12345   g");
    }

    #[test]
    fn code_is_coloured_by_its_name_or_by_what_it_is() {
        let cancel = Cancel::default();
        let around = Around { link: &|_| None, picture: &|_| None, cancel: &cancel };
        let code = "fn main() {\n    let x = 1;\n}";
        for (class, text, coloured) in [
            ("", code, true),
            ("programlisting", code, true),
            ("language-shell-session", "$ export A=1", true),
            ("language-text", code, false),
            ("", "Roses are red,\nViolets are blue.", false),
        ] {
            let page = read(&format!("<pre class=\"{class}\">{text}</pre>"), around);
            assert_eq!(!page.blocks[0].looks.is_empty(), coloured, "{class} {text}");
        }
    }
}
