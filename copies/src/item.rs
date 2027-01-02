//! What a copy is to the eye: a line of it, and what can be said beside that. Pure.

use desk::copies::{Copy, Kind};
use qxtui::Color;
use qxtui::text::syntax::guess;

use crate::file::parted;
use crate::link::Link;
use crate::words::{bytes, count};

/// Letters of a line that are kept: none is shown that is as long.
const LINE: usize = 400;

/// What kind of thing it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Text,
    Code,
    Link,
    Color(Color),
    Files,
    Picture,
}

/// The same without what is special to one: what a list can be narrowed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Text,
    Code,
    Link,
    Color,
    Files,
    Picture,
}

impl Family {
    /// In the order they are named.
    pub const ALL: [Self; 6] =
        [Self::Text, Self::Code, Self::Link, Self::Color, Self::Files, Self::Picture];

    /// What one is called, and many.
    pub fn names(self) -> [&'static str; 2] {
        match self {
            Self::Text => ["text", "texts"],
            Self::Code => ["code", "code"],
            Self::Link => ["link", "links"],
            Self::Color => ["colour", "colours"],
            Self::Files => ["files", "files"],
            Self::Picture => ["picture", "pictures"],
        }
    }
}

impl Sort {
    pub fn family(self) -> Family {
        match self {
            Self::Text => Family::Text,
            Self::Code => Family::Code,
            Self::Link => Family::Link,
            Self::Color(_) => Family::Color,
            Self::Files => Family::Files,
            Self::Picture => Family::Picture,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub copy: Copy,
    pub sort: Sort,
    /// What stands for it in the list.
    pub line: String,
    /// What goes on below that.
    pub under: String,
    /// How much there is, if that is more than is seen.
    pub more: String,
    /// What it is found by, in lower case.
    found_by: String,
    /// It has the words that are looked for.
    pub is_found: bool,
}

impl Item {
    pub fn of(copy: Copy) -> Self {
        match copy.kind {
            Kind::Text => text(copy),
            Kind::Files => files(copy),
            Kind::Picture => picture(copy),
        }
    }

    /// All of its text is known now: it can be found by that.
    pub fn is_known(&mut self, whole: &str) {
        if self.copy.kind == Kind::Text {
            self.found_by = whole.to_lowercase();
        }
    }

    /// It was copied again.
    pub fn is_again(&mut self, copy: Copy) {
        self.copy = copy;
    }

    /// Looks whether it has all the words in it, which are in lower case.
    pub fn seek(&mut self, words: &[String]) {
        self.is_found = self.has(words);
    }

    fn has(&self, words: &[String]) -> bool {
        words.iter().all(|word| self.found_by.contains(&**word))
    }
}

fn text(copy: Copy) -> Item {
    let text = &copy.begins;
    let whole = text.trim();
    let sort = match color(whole) {
        _ if copy.has_more() => written(text),
        Some(color) => Sort::Color(color),
        None if is_link(whole) => Sort::Link,
        None => written(text),
    };
    let mut full = text.lines().filter(|line| !line.trim().is_empty());
    let (first, second) = (full.next().unwrap_or_default(), full.next());
    let (line, under) = match sort {
        Sort::Link => {
            let link = Link::of(whole);
            let rest = link.rest();
            (link.host, rest)
        }
        _ => (line(first), second.map(line).unwrap_or_default()),
    };
    let more = match text.lines().count() {
        // of a long one not all lines are known here
        _ if copy.has_more() => bytes(copy.bytes),
        _ if second.is_none() => String::new(),
        lines => count(lines, "line", "lines"),
    };
    let found_by = text.to_lowercase();
    Item { copy, sort, line, under, more, found_by, is_found: true }
}

/// What nobody said it is.
fn written(text: &str) -> Sort {
    if guess(text).is_some() { Sort::Code } else { Sort::Text }
}

fn files(copy: Copy) -> Item {
    let paths = paths(&copy.begins);
    let name = |path: &String| match parted(path).1.trim_end_matches('/') {
        "" => "/".to_owned(),
        name => name.to_owned(),
    };
    let names: Vec<String> = paths.iter().map(name).collect();
    let folder = paths.first().map_or("", |path| parted(path).0);
    let is_one = paths.iter().all(|path| parted(path).0 == folder);
    let under = if is_one { folder.to_owned() } else { format!("{folder}, …") };
    let more = match paths.len() {
        0 | 1 => String::new(),
        many => count(many, "file", "files"),
    };
    let (line, found_by) = (line(&names.join(", ")), paths.join("\n").to_lowercase());
    Item { sort: Sort::Files, line, under, more, found_by, is_found: true, copy }
}

fn picture(copy: Copy) -> Item {
    let under = match copy.size {
        [0, _] | [_, 0] => String::new(),
        [w, h] => format!("{w} × {h}"),
    };
    let (line, more) = ("Picture".to_owned(), bytes(copy.bytes));
    let found_by = format!("picture {under}");
    Item { sort: Sort::Picture, line, under, more, found_by, is_found: true, copy }
}

/// A line as it can stand in a list: blanks in one, and nothing a terminal would take for more
/// than letters.
fn line(text: &str) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word.chars().map(shown));
        if line.len() > LINE {
            break;
        }
    }
    line
}

/// A letter as it is shown: of those that are none a dot.
pub fn shown(letter: char) -> char {
    // what writes from right to left or takes no room would have the rest stand elsewhere
    let odd = matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    if letter.is_control() || odd { '·' } else { letter }
}

/// The places in a list of addresses, as one would write them.
pub fn paths(list: &str) -> Vec<String> {
    let lines = list.lines().map(str::trim).filter(|line| !line.is_empty());
    lines
        .filter(|line| !line.starts_with('#'))
        .map(|line| match line.strip_prefix("file://") {
            // the name of the machine may stand before the path
            Some(rest) => decoded(&rest[rest.find('/').unwrap_or(0)..]),
            None => line.to_owned(),
        })
        .map(|path| path.chars().map(shown).collect())
        .collect()
}

/// `%20` and its like as what they stand for.
pub fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while at < bytes.len() {
        let code = bytes.get(at + 1..at + 3).and_then(|code| std::str::from_utf8(code).ok());
        let code = code.filter(|code| code.bytes().all(|b| b.is_ascii_hexdigit()));
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) if bytes[at] == b'%' => {
                out.push(byte);
                at += 3;
            }
            _ => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_link(text: &str) -> bool {
    let rest =
        ["https://", "http://", "ftp://", "mailto:"].iter().find_map(|s| text.strip_prefix(s));
    rest.is_some_and(|rest| !rest.is_empty() && !text.contains(char::is_whitespace))
}

/// A colour as the web writes it: `#fa0`, `#ffaa00`, either with its alpha, or `rgb(255, 170, 0)`.
pub fn color(text: &str) -> Option<Color> {
    let nibbles = |digits: &str| -> Option<Vec<u8>> {
        digits.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect()
    };
    if let Some(digits) = text.strip_prefix('#') {
        let n = nibbles(digits)?;
        return match n[..] {
            [r, g, b] | [r, g, b, _] => Some(Color::rgb(r * 17, g * 17, b * 17)),
            [a, b, c, d, e, f] | [a, b, c, d, e, f, _, _] => {
                Some(Color::rgb(a * 16 + b, c * 16 + d, e * 16 + f))
            }
            _ => None,
        };
    }
    let inside = text.strip_prefix("rgb")?;
    let inside = inside.strip_prefix('a').unwrap_or(inside).strip_prefix('(')?.strip_suffix(')')?;
    let mut parts = inside.split([',', ' ', '/']).filter(|part| !part.is_empty());
    let mut next = || parts.next()?.parse::<u8>().ok();
    Some(Color::rgb(next()?, next()?, next()?))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn copy(id: u64, kind: Kind, begins: &str) -> Copy {
        Copy {
            id,
            kind,
            when: 1000 + id,
            bytes: begins.len(),
            size: [0, 0],
            begins: begins.to_owned(),
        }
    }

    fn of(text: &str) -> Item {
        Item::of(copy(1, Kind::Text, text))
    }

    #[test]
    fn a_text_is_known_by_its_first_line_with_something_on_it() {
        let item = of("\n\n\tfn  main() {\n\t\tlet a\u{1b}[31m = 1;\n\n}\n");
        let said = (&*item.line, &*item.under, &*item.more);
        assert_eq!(said, ("fn main() {", "let a·[31m = 1;", "6 lines"));
        assert_eq!(of("a\u{1b}[31m\u{202e}b").line, "a·[31m·b");
        assert_eq!(of("one").more, "");
        let long = Copy { bytes: 5 << 20, ..copy(1, Kind::Text, "# the log\nof it") };
        let long = Item::of(long);
        assert_eq!((&*long.line, &*long.more), ("# the log", "5.0 MB"));
    }

    #[test]
    fn it_is_found_by_all_the_words_in_any_order() {
        let item = of("Let it Snow\nover Ålesund");
        let has =
            |words: &[&str]| item.has(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert!(has(&["snow", "it"]) && has(&["ålesund"]) && has(&[]));
        assert!(!has(&["snow", "rain"]));
        let mut long = Item::of(Copy { bytes: 9000, ..copy(1, Kind::Text, "begins") });
        long.is_known("Begins\nand ends with Rain");
        assert!(long.has(&["rain".to_owned()]));
    }

    #[test]
    fn links_and_colours_are_told_from_other_text() {
        assert_eq!(of(" https://xic.example/a?b=c \n").sort, Sort::Link);
        let link = of("https://xic.example/a/b");
        assert_eq!((&*link.line, &*link.under), ("xic.example", "/a/b"));
        assert!(link.has(&["https".to_owned()]), "it is found by all of it");
        for text in ["see https://xic.example", "https://", "https://a b"] {
            assert_eq!(of(text).sort, Sort::Text, "{text}");
        }
        assert_eq!(of("fn main() {\n    let mut a = 1;\n}\n").sort, Sort::Code);
        let orange = Color::rgb(255, 170, 0);
        for text in ["#fa0", "#FFAA00", "#ffaa00cc", "rgb(255, 170, 0)", "rgba(255 170 0 / 0.5)"] {
            assert_eq!(of(text).sort, Sort::Color(orange), "{text}");
        }
        for text in ["#12", "#ggg", "#fa0 and more", "rgb(300, 0, 0)", "rgb(1,2)", "fa0"] {
            assert_eq!(of(text).sort, Sort::Text, "{text}");
        }
    }

    #[test]
    fn files_are_known_by_their_names() {
        let list = "file:///home/me/A%20day.png\r\n# no\r\nfile://host/srv/100%25/\r\n";
        let item = Item::of(copy(1, Kind::Files, list));
        let said = (&*item.line, &*item.under, &*item.more);
        assert_eq!(said, ("A day.png, 100%", "/home/me, …", "2 files"));
        let one = Item::of(copy(1, Kind::Files, "file:///srv/a\nfile:///srv/b\n"));
        assert_eq!((&*one.under, &*one.more), ("/srv", "2 files"));
        assert_eq!(paths(list), ["/home/me/A day.png", "/srv/100%/"]);
        assert!(item.has(&["srv".to_owned(), "day".to_owned()]));
        assert_eq!(decoded("%+1%zz%4"), "%+1%zz%4");
    }

    #[test]
    fn a_picture_is_known_by_its_size() {
        let size = [1920, 1080];
        let item = Item::of(Copy { bytes: 3 << 20, size, ..copy(1, Kind::Picture, "") });
        let said = (&*item.line, &*item.under, &*item.more);
        assert_eq!(said, ("Picture", "1920 × 1080", "3.0 MB"));
        assert!(item.has(&["picture".to_owned()]));
        assert_eq!(Item::of(copy(1, Kind::Picture, "")).under, "");
    }
}
