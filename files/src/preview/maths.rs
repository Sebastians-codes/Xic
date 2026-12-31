//! Formulas written as one line of text: `x² + √(a/b)`, as one would type them.

use super::tags::{Attributes, Tags, Token};

/// How deep a formula is followed; what is deeper is written one after the other.
const DEEP: usize = 48;

/// Reads a formula up to its end and answers it as text, its lines (if it has several) told apart
/// by line ends.
pub fn read(tags: &mut Tags<'_>) -> String {
    let mut open = vec![Element::new(Tag::Row)];
    // elements within the innermost of `open` that were not followed
    let mut deeper = 0;
    while let Some(token) = tags.next() {
        match token {
            Token::Text(text) => {
                let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some(last) = open.last_mut().filter(|_| !words.is_empty()) {
                    last.parts.push(Part { text: words, sort: Sort::Word });
                }
            }
            Token::Open { name, .. } if name.starts_with("annotation") => skip(tags, &name),
            Token::Open { name, attributes, empty } => {
                if open.len() == DEEP {
                    deeper += usize::from(!empty);
                    continue;
                }
                open.push(Element::of(&name, attributes));
                if empty {
                    close(&mut open);
                }
            }
            Token::Close(name) if name == "math" || is_outside(&name) => break,
            Token::Close(_) if deeper > 0 => deeper -= 1,
            Token::Close(_) if open.len() > 1 => close(&mut open),
            Token::Close(_) => {}
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    let whole = open.pop().map(|open| open.parts).unwrap_or_default();
    match &*whole {
        // equations below each other
        [one] if one.sort == Sort::Table => one.text.replace('\t', " "),
        _ => row(&whole),
    }
}

/// An end of these is not in a formula: its own is missing.
fn is_outside(name: &str) -> bool {
    matches!(name, "p" | "div" | "li" | "td" | "tr" | "table" | "section" | "body" | "html")
}

fn skip(tags: &mut Tags<'_>, name: &str) {
    for token in tags {
        if matches!(token, Token::Close(other) if other == name) {
            return;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Row,
    Name,
    Sign,
    Fraction,
    Root,
    RootOf,
    Sub,
    Sup,
    SubSup,
    Fenced,
    Table,
    TableRow,
    Space,
}

/// What a piece is to the ones beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Word,
    /// Between two others: it has blanks around it.
    Between,
    /// One like `(`, `−` in `−x`, or `√`: it belongs to what follows.
    Before,
    Behind,
    /// Several pieces with blanks in them: it needs brackets to be one.
    Long,
    /// Its rows have line ends between them, their cells tabs.
    Table,
}

#[derive(Clone, Debug)]
struct Part {
    text: String,
    sort: Sort,
}

struct Element {
    tag: Tag,
    parts: Vec<Part>,
    /// The brackets and what stands between, of one that has them.
    fence: [String; 3],
}

impl Element {
    fn new(tag: Tag) -> Self {
        Self { tag, parts: Vec::new(), fence: Default::default() }
    }

    fn of(name: &str, attributes: Attributes<'_>) -> Self {
        let tag = match name {
            "mi" | "mn" | "mtext" | "ms" => Tag::Name,
            "mo" => Tag::Sign,
            "mfrac" => Tag::Fraction,
            "msqrt" => Tag::Root,
            "mroot" => Tag::RootOf,
            "msub" | "munder" => Tag::Sub,
            "msup" | "mover" => Tag::Sup,
            "msubsup" | "munderover" => Tag::SubSup,
            "mfenced" => Tag::Fenced,
            "mtable" => Tag::Table,
            "mtr" | "mlabeledtr" => Tag::TableRow,
            "mspace" => Tag::Space,
            _ => Tag::Row,
        };
        let mut element = Self::new(tag);
        if tag == Tag::Fenced {
            element.fence = ["(", ")", ","].map(String::from);
            for (name, value) in attributes.each() {
                let at = match name {
                    "open" => 0,
                    "close" => 1,
                    "separators" => 2,
                    _ => continue,
                };
                element.fence[at] = super::markup::unescape(value).trim().chars().take(3).collect();
            }
        }
        element
    }
}

fn close(open: &mut Vec<Element>) {
    let Some(element) = open.pop() else { return };
    let part = element.written();
    if let Some(outer) = open.last_mut().filter(|_| !part.text.is_empty()) {
        outer.parts.push(part);
    }
}

fn part(text: String, sort: Sort) -> Part {
    Part { text, sort }
}

impl Element {
    fn written(mut self) -> Part {
        let one = |at: usize| self.parts.get(at).map(single).unwrap_or_default();
        let plain = |at: usize| self.parts.get(at).map_or("", |part| &*part.text);
        match self.tag {
            Tag::Name => part(plain(0).to_owned(), Sort::Word),
            Tag::Sign => sign(plain(0)),
            Tag::Space => part(String::new(), Sort::Word),
            Tag::Row if self.parts.len() == 1 => self.parts.remove(0),
            Tag::Row => {
                let text = row(&self.parts);
                let sort = if text.contains(' ') { Sort::Long } else { Sort::Word };
                part(text, sort)
            }
            Tag::Fraction => part(format!("{}/{}", one(0), one(1)), Sort::Word),
            Tag::Root => {
                let inside = part(row(&self.parts), Sort::Long);
                let is_single = inside.text.chars().count() == 1;
                let inside = if is_single { inside.text } else { format!("({})", inside.text) };
                part(format!("√{inside}"), Sort::Word)
            }
            Tag::RootOf => {
                let degree = raise(plain(1), true).unwrap_or_else(|| plain(1).to_owned());
                part(format!("{degree}√{}", one(0)), Sort::Word)
            }
            Tag::Sub => self.indexed(Some(1), None),
            Tag::Sup => self.indexed(None, Some(1)),
            Tag::SubSup => self.indexed(Some(1), Some(2)),
            Tag::Fenced => {
                let [open, close, between] = &self.fence;
                let between = between.chars().next().map(|c| format!("{c} ")).unwrap_or_default();
                let inside: Vec<_> = self.parts.iter().map(flat).collect();
                part(format!("{open}{}{close}", inside.join(&between)), Sort::Word)
            }
            Tag::TableRow => {
                let cells: Vec<_> = self.parts.iter().map(flat).collect();
                part(cells.join("\t"), Sort::Table)
            }
            Tag::Table => {
                let rows: Vec<_> = self.parts.iter().map(|row| &*row.text).collect();
                part(rows.join("\n"), Sort::Table)
            }
        }
    }

    /// Its first part with others below and above it.
    fn indexed(&self, below: Option<usize>, above: Option<usize>) -> Part {
        let Some(base) = self.parts.first() else { return part(String::new(), Sort::Word) };
        let get = |at: Option<usize>| at.and_then(|at| self.parts.get(at));
        let accent = get(above).and_then(|above| accent(&above.text));
        if let (Some(accent), 1) = (accent, base.text.chars().count()) {
            return part(format!("{}{accent}", base.text), Sort::Word);
        }
        let mut text = single(base);
        for (index, is_up) in [(get(below), false), (get(above), true)] {
            let Some(index) = index else { continue };
            match raise(&index.text, is_up) {
                Some(raised) => text += &raised,
                None => {
                    text.push(if is_up { '^' } else { '_' });
                    text += &single(index);
                }
            }
        }
        // a sum belongs to what it is of
        part(text, if base.sort == Sort::Before { Sort::Before } else { Sort::Word })
    }
}

/// What stands over a letter, as the character that puts it there.
fn accent(text: &str) -> Option<char> {
    Some(match text {
        "¯" | "‾" | "_" | "−" | "―" => '\u{304}',
        "^" | "ˆ" | "\u{302}" => '\u{302}',
        "~" | "˜" | "∼" => '\u{303}',
        "→" | "⃗" => '\u{20d7}',
        "." | "˙" => '\u{307}',
        "¨" | ".." => '\u{308}',
        _ => return None,
    })
}

fn sign(text: &str) -> Part {
    let mut chars = text.chars();
    let (Some(first), None) = (chars.next(), chars.next()) else {
        // `lim`, `max`, `:=`
        let is_word = text.chars().all(char::is_alphabetic);
        return part(text.to_owned(), if is_word { Sort::Word } else { Sort::Between });
    };
    let sort = match first {
        // these are there for the ear only
        '\u{2061}'..='\u{2064}' => return part(String::new(), Sort::Word),
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '¬' | '∀' | '∃' | '∇' | '∂' | '√' => {
            Sort::Before
        }
        '∑' | '∏' | '∫' | '∮' | '⋃' | '⋂' | '∬' => Sort::Before,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | ',' | ';' | '!' | '′' | '″' | '.' | '…' | '%' => {
            Sort::Behind
        }
        '|' | '‖' | '/' | '∣' | '⋯' | '⋮' | ':' => Sort::Word,
        _ if first.is_alphanumeric() => Sort::Word,
        _ => Sort::Between,
    };
    part(first.to_string(), sort)
}

/// A table that is one piece of a formula stands in one line.
fn flat(part: &Part) -> String {
    if part.sort == Sort::Table {
        return part.text.replace('\n', "; ").replace('\t', ", ");
    }
    part.text.clone()
}

/// A part as one thing: in brackets if it is several.
fn single(part: &Part) -> String {
    let text = flat(part);
    let is_long = matches!(part.sort, Sort::Long | Sort::Table);
    if is_long && !is_bracketed(&text) { format!("({text})") } else { text }
}

/// Whether the bracket it begins with is closed at its end.
fn is_bracketed(text: &str) -> bool {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at > 0 && at + c.len_utf8() == text.len();
        }
    }
    false
}

/// Parts beside each other, with blanks where one would type them.
fn row(parts: &[Part]) -> String {
    let mut out = String::new();
    // what a sign would stand behind
    let mut before: Option<Sort> = None;
    let mut last_is_word = false;
    for part in parts {
        let text = flat(part);
        // a minus with nothing before it is that of a number
        let stands_first = matches!(before, None | Some(Sort::Between | Sort::Before));
        let is_between = part.sort == Sort::Between && !stands_first;
        let begins = text.chars().next().unwrap_or(' ');
        let is_word =
            begins.is_alphabetic() && text.chars().nth(1).is_some_and(char::is_alphabetic);
        let ends = out.chars().next_back().unwrap_or(' ');
        let is_apart = is_between
            || ends.is_alphanumeric() && begins.is_alphanumeric() && (is_word || last_is_word)
            || matches!(ends, ',' | ';')
            || last_is_word && matches!(begins, '√' | '∑' | '∫');
        if is_apart && ends != ' ' && !out.is_empty() {
            out.push(' ');
        }
        out += &text;
        if is_between {
            out.push(' ');
        }
        last_is_word = is_word;
        before =
            Some(if part.sort == Sort::Between && stands_first { Sort::Before } else { part.sort });
    }
    out.truncate(out.trim_end().len());
    out
}

const UP: &str =
    "0⁰1¹2²3³4⁴5⁵6⁶7⁷8⁸9⁹+⁺-⁻−⁻=⁼(⁽)⁾aᵃbᵇcᶜdᵈeᵉfᶠgᵍhʰiⁱjʲkᵏlˡmᵐnⁿoᵒpᵖrʳsˢtᵗuᵘvᵛwʷxˣyʸzᶻTᵀ′′*﹡";
const DOWN: &str = "0₀1₁2₂3₃4₄5₅6₆7₇8₈9₉+₊-₋−₋=₌(₍)₎aₐeₑhₕiᵢjⱼkₖlₗmₘnₙoₒpₚrᵣsₛtₜuᵤvᵥxₓ";

/// The text in small raised (or lowered) characters, if there are ones for all of it.
pub fn raise(text: &str, is_up: bool) -> Option<String> {
    let table = if is_up { UP } else { DOWN };
    text.chars()
        .filter(|&c| c != ' ')
        .map(|c| {
            let mut pairs = table.chars();
            while let (Some(plain), Some(raised)) = (pairs.next(), pairs.next()) {
                if plain == c {
                    return Some(raised);
                }
            }
            None
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> String {
        read(&mut Tags::new(text))
    }

    #[test]
    fn formulas_are_written_as_one_would_type_them() {
        for (formula, expected) in [
            ("<mi>a</mi><mo>=</mo><mo>-</mo><mi>b</mi><mo>+</mo><mn>1</mn>", "a = -b + 1"),
            ("<msup><mi>x</mi><mn>2</mn></msup>", "x²"),
            ("<msup><mi>x</mi><mrow><mi>q</mi><mo>+</mo><mn>1</mn></mrow></msup>", "x^(q + 1)"),
            ("<msub><mi>x</mi><mrow><mi>i</mi><mo>+</mo><mn>1</mn></mrow></msub>", "xᵢ₊₁"),
            ("<msubsup><mi>x</mi><mi>B</mi><mn>2</mn></msubsup>", "x_B²"),
            (
                "<mfrac><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mi>c</mi></mfrac><mo>⁢</mo><mi>d</mi>",
                "(a + b)/cd",
            ),
            (
                "<msqrt><mi>x</mi></msqrt><msqrt><mi>x</mi><mo>−</mo><mn>1</mn></msqrt>",
                "√x√(x − 1)",
            ),
            ("<mroot><mi>x</mi><mn>3</mn></mroot>", "³√x"),
            (
                "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover><mi>i</mi>",
                "∑ᵢ₌₁ⁿi",
            ),
            ("<mover><mi>x</mi><mo>¯</mo></mover>", "x\u{304}"),
            ("<mi>log</mi><mo>&#x2061;</mo><mi>n</mi>", "log n"),
            ("<mi>f</mi><mo>(</mo><mi>x</mi><mo>,</mo><mi>y</mi><mo>)</mo>", "f(x, y)"),
            ("<mfenced open='[' separators=';'><mi>x</mi><mi>y</mi></mfenced>", "[x; y)"),
            (
                "<mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>1</mn></mtd></mtr></mtable><mo>)</mo>",
                "(1, 0; 0, 1)",
            ),
            (
                "<mtable><mtr><mtd><mi>a</mi></mtd><mtd><mo>=</mo><mi>b</mi></mtd></mtr><mtr><mtd></mtd><mtd><mo>=</mo><mi>c</mi></mtd></mtr></mtable>",
                "a =b\n=c",
            ),
            ("<semantics><mi>x</mi><annotation>\\TeX <b>x</annotation></semantics>", "x"),
        ] {
            assert_eq!(written(&format!("{formula}</math>")), expected, "{formula}");
        }
    }

    #[test]
    fn a_formula_ends_where_the_text_around_it_does() {
        let mut tags = Tags::new("<mi>x</mi></p><p>more");
        assert_eq!(read(&mut tags), "x");
        assert!(matches!(tags.next(), Some(Token::Open { name, .. }) if name == "p"));
        assert_eq!(written(""), "");
        assert_eq!(written("</mi></mi>x"), "x");
    }

    #[test]
    fn one_nested_without_end_is_read_quickly() {
        let deep = "<msup><mrow><mi>x</mi>".repeat(100_000);
        assert!(written(&deep).len() < 1_000_000);
        let deep = format!("{}{}", "<msqrt>".repeat(1000) + "x", "</msqrt>".repeat(1000));
        assert!(written(&deep).starts_with("√(√("));
    }
}
