//! What poppler's programs tell of a PDF, and its pages as they look.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use qxtui::Size;
use qxtui::core::Cancel;

use super::code::find_in;
use super::contents::Chapter;
use super::markup::unescape;
use super::pages::Print;
use super::tool::{self, Failed, Limits};

/// More pages than anybody walks through; a broken file may claim any number.
const PAGES: usize = 20_000;
/// How much of a file's beginning and end is looked at.
const ENDS: u64 = 1 << 20;
/// How long a program may take for a file, or for a page of it.
pub const TIME: Duration = Duration::from_secs(20);
/// The memory for drawing a page, and for reading what is written: a paper of hundreds of pages
/// is read in 6 MB, but one of a few lines can ask for any amount.
const DRAWING: u64 = 1 << 30;
const READING: u64 = 256 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paper {
    /// Each page's width and height as it is seen, in points.
    pub pages: Vec<[f32; 2]>,
    /// The pages that lie on their side in the file and are turned to be read.
    pub turned: BTreeSet<usize>,
    /// Whether it has even more pages than those.
    pub goes_on: bool,
    pub title: Option<String>,
}

/// How many pages it has, and how large they are.
pub fn read(path: &Path, cancel: &Cancel) -> Result<Paper, Failed> {
    let options = ["-f", "1", "-l", "-1"];
    let info = run("pdfinfo", path, TIME, cancel, |c| _ = c.args(options));
    match info {
        Ok(info) => {
            let paper = paper(&String::from_utf8_lossy(&info));
            paper.ok_or_else(|| Failed::Because("It has no pages".to_owned()))
        }
        Err(Failed::Because(_)) if is_locked(path) => {
            Err(Failed::Because("It is locked with a password".to_owned()))
        }
        Err(Failed::Because(_)) => Err(Failed::Because("It is damaged, or no PDF".to_owned())),
        Err(other) => Err(other),
    }
}

/// Poppler takes `-` for its standard input, and a name with a dash in front for an option.
fn run(
    program: &'static str,
    path: &Path,
    time: Duration,
    cancel: &Cancel,
    options: impl FnOnce(&mut Command),
) -> Result<Vec<u8>, Failed> {
    let path = std::path::absolute(path)?;
    let arguments = |command: &mut Command| {
        options(command);
        command.arg::<&OsStr>(path.as_ref());
        if program == "pdftotext" {
            command.arg("-");
        }
    };
    let memory = if program == "pdftoppm" { DRAWING } else { READING };
    tool::output(program, arguments, Limits { time, memory, ..Limits::default() }, cancel)
}

/// Whether it says so where that stands: at its end, or at its beginning if it was made to be
/// shown while it is still loading.
fn is_locked(path: &Path) -> bool {
    let read = |file: &mut File, from: u64| {
        let mut bytes = Vec::new();
        _ = file.seek(SeekFrom::Start(from)).and_then(|_| file.take(ENDS).read_to_end(&mut bytes));
        bytes.windows(8).any(|window| window == b"/Encrypt")
    };
    let Ok(mut file) = File::open(path) else { return false };
    let long = file.metadata().map_or(0, |about| about.len());
    read(&mut file, long.saturating_sub(ENDS)) || read(&mut file, 0)
}

fn paper(info: &str) -> Option<Paper> {
    let mut paper = Paper::default();
    for line in info.lines() {
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        let mut words = name.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("Title"), None, _) if !value.is_empty() => paper.title = Some(value.to_owned()),
            (Some("Page"), _, Some("size")) if paper.pages.len() == PAGES => {
                paper.goes_on = true;
                break;
            }
            (Some("Page"), Some(_), Some("size")) => {
                let mut sides = value.split_whitespace().filter_map(|word| word.parse().ok());
                let side = |side: Option<f32>| side.filter(|side| (1.0..1e6).contains(side));
                let sides = side(sides.next()).zip(side(sides.next()));
                // A4 stands for one whose size makes no sense
                paper.pages.push(sides.map_or([595.0, 842.0], |(w, h)| [w, h]));
            }
            (Some("Page"), Some(_), Some("rot")) if matches!(value, "90" | "270") => {
                if let Some(page) = paper.pages.last_mut() {
                    page.reverse();
                    paper.turned.insert(paper.pages.len() - 1);
                }
            }
            _ => {}
        }
    }
    (!paper.pages.is_empty()).then_some(paper)
}

/// Its table of contents, each chapter with its page counted from 0; [`Failed::Hindered`] when
/// that takes more than `time`.
pub fn contents(path: &Path, time: Duration, cancel: &Cancel) -> Result<Vec<Chapter>, Failed> {
    // it goes through all of the first page to come to them, whatever that has on it
    let options = ["-xml", "-i", "-stdout", "-q", "-f", "1", "-l", "1"];
    let xml = run("pdftohtml", path, time, cancel, |c| _ = c.args(options))?;
    Ok(outline(&String::from_utf8_lossy(&xml)))
}

fn outline(xml: &str) -> Vec<Chapter> {
    let mut chapters = Vec::new();
    let mut depth = 0usize;
    // before the first one is only what stands on the page
    let from = xml.find("<outline>").unwrap_or(xml.len());
    for tag in xml[from..].split('<').skip(1) {
        if tag.starts_with("outline>") {
            depth += 1;
        } else if tag.starts_with("/outline>") {
            depth = depth.saturating_sub(1);
        } else if let Some(item) = tag.strip_prefix("item page=\"")
            && let Some((page, title)) = item.split_once("\">")
            && let Ok(page) = page.parse::<usize>()
        {
            // it is escaped once by what reads the outline and once by what writes it
            let title = unescape(&unescape(title)).split_whitespace().collect::<Vec<_>>().join(" ");
            let target = page.saturating_sub(1);
            chapters.push(Chapter { title, depth: depth.saturating_sub(1), target });
        }
    }
    chapters
}

/// The page of `paper` with this number from 0, four bytes a pixel.
pub fn page(
    path: &Path,
    paper: &Paper,
    number: usize,
    Print { size, long }: Print,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    // poppler wants the sides as they are before it turns the page
    let (x, y) = if paper.turned.contains(&number) { (long, size.w) } else { (size.w, long) };
    let [number, x, y] = [number as i32 + 1, x, y].map(|n| n.to_string());
    let options = ["-q", "-cropbox", "-f", &number, "-l", &number, "-scale-to-x", &x];
    let ppm = run("pdftoppm", path, TIME, cancel, |command| {
        command.args(options).args(["-scale-to-y", &y]);
    })?;
    let damaged = || Failed::Because(format!("Page {number} can't be drawn"));
    pixels(&ppm, size).ok_or_else(damaged)
}

/// The picture in `ppm` as `size` pixels of four bytes: cut, or its last ones said again, where
/// it isn't quite as large.
fn pixels(ppm: &[u8], size: Size) -> Option<Vec<u8>> {
    let mut rest = ppm.strip_prefix(b"P6")?;
    let mut number = || {
        rest = rest.trim_ascii_start();
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let (number, after) = rest.split_at(digits);
        rest = after;
        str::from_utf8(number).ok()?.parse::<usize>().ok()
    };
    let (w, h, most) = (number()?, number()?, number()?);
    let rows = rest.get(1..)?;
    let (wide, high) = (usize::try_from(size.w).ok()?, usize::try_from(size.h).ok()?);
    if most != 255 || w == 0 || h == 0 || rows.len() < w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    let mut out = Vec::with_capacity(wide * high * 4);
    for row in 0..high {
        let row = &rows[row.min(h - 1) * w * 3..][..w * 3];
        let (row, _) = row.as_chunks::<3>();
        out.extend(row.iter().take(wide).flat_map(|&[r, g, b]| [r, g, b, 255]));
        for _ in w..wide {
            let &[r, g, b] = row.last()?;
            out.extend([r, g, b, 255]);
        }
    }
    Some(out)
}

/// Its text with each paragraph as one line, and the line each page begins with: for a terminal
/// that can't show the pages.
pub fn text(path: &Path, cancel: &Cancel) -> Result<(String, Vec<usize>), Failed> {
    let options = ["-q", "-layout", "-cropbox"];
    let text = run("pdftotext", path, TIME, cancel, |c| _ = c.args(options))?;
    if text.trim_ascii().is_empty() {
        return Err(Failed::Because("Its pages have no text, only pictures".to_owned()));
    }
    Ok(paged(&String::from_utf8_lossy(&text)))
}

fn paged(text: &str) -> (String, Vec<usize>) {
    let (mut all, mut starts) = (Vec::new(), Vec::new());
    // each page ends with a form feed, also the last one
    let pages: Vec<&str> = text.strip_suffix('\u{c}').unwrap_or(text).split('\u{c}').collect();
    let mut widths: Vec<usize> = pages.iter().map(|page| widest(page)).collect();
    widths.sort_unstable();
    let usual = widths[widths.len() / 2].max(50);
    for (number, page) in pages.into_iter().enumerate() {
        if number > 0 {
            all.push(String::new());
        }
        starts.push(all.len());
        all.push(format!("── {} ──", number + 1));
        flow(page, usual, &mut all);
    }
    (all.join("\n"), starts)
}

/// Lines this much shorter than the widest of their page, or of most pages where theirs has only
/// short ones, end where they do on purpose.
const FULL: f32 = 0.86;
/// How far in a paragraph may stand; one at the right edge has nothing of that at another width.
const INDENT: usize = 12;

/// What a table of contents has between a title and its page.
const DOTS: [&str; 2] = ["....", ". . . ."];

fn columns(line: &str) -> usize {
    line.chars().count()
}

/// What is before a table of contents' dots, and what behind the first of them.
fn dots(line: &str) -> Option<(&str, &str)> {
    DOTS.iter().find_map(|dots| line.split_once(dots))
}

/// Whether a line has gaps or dots in it, and so is no part of a paragraph.
fn is_table(line: &str) -> bool {
    line[under(line).0..].contains("   ") || dots(line).is_some()
}

/// The columns of a page's longest line, tables aside.
fn widest(page: &str) -> usize {
    let lines = page.lines().map(str::trim_end).filter(|line| !is_table(line));
    lines.map(columns).max().unwrap_or(0)
}

/// Puts the lines of a page together to the paragraphs they were before it was printed. Tables
/// and what else has gaps keep their lines. Most pages are `usual` columns wide.
fn flow(page: &str, usual: usize, out: &mut Vec<String>) {
    let full = (widest(page).max(usual) as f32 * FULL) as usize;
    for block in page.split("\n\n") {
        let lines: Vec<&str> =
            block.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
        let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
        let Some(least) = lines.iter().map(|line| indent(line)).min() else { continue };
        let off = least.saturating_sub(INDENT);
        out.push(String::new());
        let mut before: Option<&str> = None;
        for line in lines {
            let words = line.trim_start();
            let goes_on = before.is_some_and(|before| {
                let first = words.split(' ').next().map_or(0, columns);
                let stands = indent(line);
                let fits = stands == indent(before)
                    || stands == under(before).1
                    || (stands < indent(before) && indent(before) - stands <= 8);
                let was_full = columns(before) + 1 + first > full;
                was_full && fits && !is_table(before) && !is_table(line) && !is_item(words)
            });
            match out.last_mut().filter(|_| goes_on) {
                Some(paragraph) => {
                    let mut end = paragraph.chars().rev();
                    let is_split = end.next() == Some('-')
                        && end.next().is_some_and(char::is_alphabetic)
                        && words.starts_with(char::is_lowercase);
                    if is_split {
                        paragraph.pop();
                    } else {
                        paragraph.push(' ');
                    }
                    paragraph.push_str(words);
                }
                None => out.push(without_dots(&line[off..])),
            }
            before = Some(line);
        }
    }
}

/// A line of a table of contents with its page right behind the title: the dots only lead the eye
/// over a page's width.
fn without_dots(line: &str) -> String {
    let Some((title, rest)) = dots(line) else { return line.to_owned() };
    let page = rest.trim_start_matches(['.', ' ']);
    if page.is_empty() { line.to_owned() } else { format!("{} … {page}", title.trim_end()) }
}

/// Where the second word of a line stands, which may be what the first is the label of: its byte
/// and its column.
fn under(line: &str) -> (usize, usize) {
    let words = line.trim_start();
    let label = words.split(' ').next().unwrap_or_default();
    let rest = words[label.len()..].trim_start();
    let at = line.len() - rest.len();
    (at, line[..at].chars().count())
}

/// Whether it begins a list's next entry.
fn is_item(words: &str) -> bool {
    let label = words.split(' ').next().unwrap_or_default();
    matches!(label, "•" | "-" | "–" | "*" | "◦" | "▪")
        || label
            .strip_suffix(['.', ')'])
            .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

// ---- words ---------------------------------------------------------------------------------

/// What comes after a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Word,
    Line,
    Block,
}

/// A place on a page, in points from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Word {
    /// Its bytes in the text; one that is no letter follows them.
    from: u32,
    to: u32,
    spot: Spot,
    end: End,
}

/// All words of a paper, in the order they are read.
#[derive(Debug, Default)]
pub struct Words {
    text: String,
    words: Vec<Word>,
    /// The first word of each page, and after the last page how many words there are.
    pages: Vec<usize>,
}

/// Reads all its words.
pub fn words(path: &Path, cancel: &Cancel) -> Result<Words, Failed> {
    let options = ["-q", "-bbox-layout", "-cropbox"];
    let xml = run("pdftotext", path, TIME, cancel, |c| _ = c.args(options))?;
    Ok(Words::parse(&String::from_utf8_lossy(&xml)))
}

impl Words {
    pub(super) fn parse(xml: &str) -> Self {
        let mut all = Self::default();
        let from = xml.find("<doc>").unwrap_or(xml.len());
        for tag in xml[from..].split('<').skip(1) {
            if let Some(word) = tag.strip_prefix("word ") {
                let Some((places, word)) = word.split_once('>') else { continue };
                let mut places = places.split('"').skip(1).step_by(2).map(str::parse::<f32>);
                let mut place = || places.next()?.ok().filter(|place| place.is_finite());
                let (left, top, right, bottom) = (place(), place(), place(), place());
                let sides = left.zip(top).zip(right.zip(bottom));
                let Some(((left, top), (right, bottom))) = sides else { continue };
                let from = all.text.len();
                push_word(&mut all.text, &unescape(word));
                if from == all.text.len() {
                    continue;
                }
                let (from, to) = (from as u32, all.text.len() as u32);
                let spot = Spot { left, top, right, bottom };
                all.words.push(Word { from, to, spot, end: End::Word });
                all.text.push(' ');
            } else if tag.starts_with("/line>") {
                all.end(End::Line);
            } else if tag.starts_with("/block>") {
                all.end(End::Block);
            } else if tag.starts_with("page ") {
                all.pages.push(all.words.len());
                // nothing is found across two pages
                if all.text.pop().is_some() {
                    all.text.push('\n');
                }
            }
        }
        all.pages.push(all.words.len());
        all
    }

    fn end(&mut self, end: End) {
        if let Some(word) = self.words.last_mut() {
            word.end = end;
        }
    }

    /// Every place `what` stands at, as bytes of the text, at most `most`.
    pub fn find(&self, what: &str, most: usize) -> Vec<Range<usize>> {
        let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut found = Vec::new();
        let (exact, mut from) = (what.chars().any(char::is_uppercase), 0);
        while !what.is_empty()
            && found.len() < most
            && let Some(at) = find_in(&self.text[from..], &what, exact)
        {
            found.push(from + at.start..from + at.end);
            from += at.end;
        }
        found
    }

    /// The word a byte of the text belongs to.
    fn word_at(&self, byte: usize) -> usize {
        self.words.partition_point(|word| word.to as usize <= byte)
    }

    /// The page a byte of the text is on.
    pub fn page_of(&self, byte: usize) -> usize {
        let word = self.word_at(byte);
        self.pages.partition_point(|&first| first <= word).saturating_sub(1)
    }

    /// Where a stretch of the text stands on a page: one place for each of its lines there.
    pub fn spots(&self, bytes: &Range<usize>, page: usize) -> Vec<Spot> {
        let mut spots: Vec<Spot> = Vec::new();
        let (Some(&first), Some(&last)) = (self.pages.get(page), self.pages.get(page + 1)) else {
            return spots;
        };
        let from = self.word_at(bytes.start).max(first);
        let mut goes_on = false;
        for word in self.words[from.min(last)..last].iter() {
            let (start, end) = (word.from as usize, word.to as usize);
            if start >= bytes.end {
                break;
            }
            let mut spot = word.spot;
            let text = &self.text[start..end];
            // letters are taken to be as wide as one another
            let share = |byte: usize| {
                let before = text.char_indices().filter(|&(at, _)| start + at < byte).count();
                before as f32 / text.chars().count().max(1) as f32
            };
            let wide = spot.right - spot.left;
            spot.right = spot.left + wide * share(bytes.end.min(end));
            spot.left += wide * share(bytes.start.max(start));
            match spots.last_mut().filter(|_| goes_on) {
                Some(line) => {
                    line.left = line.left.min(spot.left);
                    line.right = line.right.max(spot.right);
                    line.top = line.top.min(spot.top);
                    line.bottom = line.bottom.max(spot.bottom);
                }
                None => spots.push(spot),
            }
            goes_on = word.end == End::Word;
        }
        spots
    }

    /// The bytes of the word nearest to a place on a page, in points.
    pub fn near(&self, page: usize, x: f32, y: f32) -> Option<Range<usize>> {
        let words = &self.words[*self.pages.get(page)?..*self.pages.get(page + 1)?];
        let off = |at: f32, from: f32, to: f32| (from - at).max(at - to).max(0.0);
        // beside a line is nearer to it than between two of them
        let far = |Spot { left, top, right, bottom }: Spot| {
            off(x, left, right) + 8.0 * off(y, top, bottom)
        };
        let near = words.iter().min_by(|a, b| far(a.spot).total_cmp(&far(b.spot)))?;
        Some(near.from as usize..near.to as usize)
    }

    /// A stretch of the text, in lines as it has on the page.
    pub fn copied(&self, bytes: &Range<usize>) -> String {
        let mut out = String::new();
        for word in &self.words[self.word_at(bytes.start)..] {
            let (from, to) = (word.from as usize, word.to as usize);
            if from >= bytes.end {
                break;
            }
            out.push_str(&self.text[from.max(bytes.start)..to.min(bytes.end)]);
            out.push_str(match word.end {
                End::Word => " ",
                End::Line => "\n",
                End::Block => "\n\n",
            });
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// Everything there is on a page, as bytes of the text.
    pub fn page(&self, page: usize) -> Range<usize> {
        let at = |page: usize| self.pages.get(page).and_then(|&word| self.words.get(word));
        let from = at(page).map_or(self.text.len(), |word| word.from as usize);
        from..at(page + 1).map_or(self.text.len(), |word| word.from as usize)
    }
}

/// Letters that are printed as one are found one by one.
fn push_word(text: &mut String, word: &str) {
    for c in word.chars() {
        match c {
            'ﬀ' => text.push_str("ff"),
            'ﬁ' => text.push_str("fi"),
            'ﬂ' => text.push_str("fl"),
            'ﬃ' => text.push_str("ffi"),
            'ﬄ' => text.push_str("ffl"),
            '\u{ad}' => text.push('-'),
            _ if c.is_whitespace() || c.is_control() => {}
            _ => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn sizes_are_those_of_the_page_as_it_is_seen() {
        let info = "Title:           A paper: with a colon\nPages:           3\n\
            Page    1 size:  595.276 x 841.89 pts (A4)\nPage    1 rot:   0\n\
            Page    2 size:  595 x 842 pts (A4)\nPage    2 rot:   90\n\
            Page    3 size:  0 x 0 pts\nPage    3 rot:   0\nFile size:       100 bytes\n";
        let paper = paper(info).unwrap();
        assert_eq!(paper.title.as_deref(), Some("A paper: with a colon"));
        assert_eq!(paper.pages, [[595.276, 841.89], [842.0, 595.0], [595.0, 842.0]]);
        assert_eq!(Vec::from_iter(paper.turned), [1]);
        assert_eq!(super::paper("Title: nothing\nPages: 0\n"), None);
    }

    #[test]
    fn a_paper_with_too_many_pages_says_that_it_goes_on() {
        let info = |pages: usize| {
            let page = |page| {
                let turn = if page > PAGES { 90 } else { 0 };
                format!("Page {page} size: 100 x 200 pts\nPage {page} rot: {turn}\n")
            };
            paper(&(1..=pages).map(page).collect::<String>()).unwrap()
        };
        let (all, more) = (info(PAGES), info(PAGES + 1));
        assert!(!all.goes_on && more.goes_on);
        assert!(more.pages == all.pages && more.turned.is_empty());
    }

    #[test]
    fn a_lock_is_looked_for_at_both_ends_of_a_file_of_any_size() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/pdf-locks");
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("large.pdf");
        // mostly a hole: it takes no room, but none could hold it
        let long = 1 << 42;
        for (at, wanted) in [(None, false), (Some(500), true), (Some(long - 40), true)] {
            let mut file = File::create(&path).unwrap();
            file.set_len(long).unwrap();
            if let Some(at) = at {
                file.seek(SeekFrom::Start(at)).unwrap();
                file.write_all(b"/Encrypt 5 0 R").unwrap();
            }
            assert_eq!(is_locked(&path), wanted, "{at:?}");
        }
        std::fs::write(&path, "/Encrypt").unwrap();
        assert!(is_locked(&path));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn chapters_have_their_depth_and_page() {
        let xml = "<text>&lt;outline></text><outline>\n<item page=\"1\">One &amp;amp; all</item>\n\
            <outline>\n<item page=\"4\">1.1  In\nit</item>\n</outline>\n\
            <item page=\"9\">Two</item>\n</outline>";
        let chapter =
            |title: &str, depth, target| Chapter { title: title.to_owned(), depth, target };
        let expected =
            [chapter("One & all", 0, 0), chapter("1.1 In it", 1, 3), chapter("Two", 0, 8)];
        assert_eq!(outline(xml), expected);
        assert!(outline("<page></page>").is_empty());
    }

    #[test]
    fn a_page_is_drawn_as_it_is_turned() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/pdf-turned");
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        // upright it is 300 by 400, with a black square in its lower left corner
        for (turn, sides, corner) in [
            (0, [300, 400], (0, 300)),
            (90, [400, 300], (0, 0)),
            (180, [300, 400], (200, 0)),
            (270, [400, 300], (300, 200)),
        ] {
            let path = folder.join(format!("{turn}.pdf"));
            let text = format!(
                "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
                 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
                 3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]/Rotate {turn}\
                 /Contents 4 0 R>>endobj\n\
                 4 0 obj<</Length 16>>stream\n0 0 100 100 re f\nendstream endobj\n\
                 trailer<</Root 1 0 R>>\n%%EOF\n"
            );
            std::fs::write(&path, text).unwrap();
            let paper = read(&path, &Cancel::default()).unwrap();
            let [w, h] = sides;
            assert_eq!(paper.pages, [[w as f32, h as f32]], "{turn}");
            // twice as large, and a little paper under it
            let print = Print { size: Size::new(2 * w, 2 * h + 6), long: 2 * h };
            let pixels = page(&path, &paper, 0, print, &Cancel::default()).unwrap();
            let is_black = |x: i32, y: i32| pixels[((y * 2 * w + x) * 4) as usize] < 128;
            let black: Vec<(i32, i32)> = (0..2 * h)
                .flat_map(|y| (0..2 * w).map(move |x| (x, y)))
                .filter(|&(x, y)| is_black(x, y))
                .collect();
            let (first, last) = (black[0], black[black.len() - 1]);
            let near = |(x, y): (i32, i32), (a, b): (i32, i32)| {
                (x - 2 * a).abs() <= 1 && (y - 2 * b).abs() <= 1
            };
            assert!(near(first, corner), "{turn}: {first:?}");
            assert!(near(last, (corner.0 + 100, corner.1 + 100)), "{turn}: {last:?}");
            assert!((39_000..41_000).contains(&black.len()), "{turn}: {}", black.len());
        }
    }

    #[test]
    fn a_page_drawn_a_little_smaller_is_filled_up() {
        let ppm = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06";
        let (one, two) = ([1, 2, 3, 255], [4, 5, 6, 255]);
        assert_eq!(pixels(ppm, Size::new(3, 2)).unwrap(), [one, two, two, one, two, two].concat());
        assert_eq!(pixels(ppm, Size::new(1, 1)).unwrap(), one);
        assert_eq!(pixels(&ppm[..14], Size::new(2, 1)), None);
        assert_eq!(pixels(b"P5\n1 1\n255\nx", Size::new(1, 1)), None);
    }

    #[test]
    fn text_says_where_its_pages_begin() {
        let (text, starts) = paged("\n\n  one\n  two\n\n\u{c}\u{c}three\n\u{c}");
        let lines: Vec<&str> = text.lines().collect();
        let expected = ["── 1 ──", "", "  one", "  two", "", "── 2 ──", "", "── 3 ──", "", "three"];
        assert_eq!(lines, expected);
        assert_eq!(starts, [0, 5, 7]);
    }

    #[test]
    fn a_table_of_contents_and_short_lines_stay_lines() {
        let full = "This page has a paragraph as wide as those of a whole book are,\nand more.";
        let short = "The first part ........... iv\nThe second . . . . . . . . 12\n\nBy somebody\n\
                     who wrote in lines of some forty-eight columns,\nand far more than one of them.\nAnd so on ....";
        let (text, starts) = paged(&format!("{full}\u{c}{short}\u{c}{full}\u{c}"));
        let lines: Vec<&str> = text.lines().skip(starts[1] + 2).take(7).collect();
        let expected = [
            "The first part … iv",
            "The second … 12",
            "",
            "By somebody",
            "who wrote in lines of some forty-eight columns,",
            "and far more than one of them.",
            "And so on ....",
        ];
        assert_eq!(lines, expected);
    }

    #[test]
    fn printed_lines_become_paragraphs_again() {
        let page = "
                                                                  A running head

2. A heading
   This first line of the paragraph goes to the right edge of it and
so does the second line, which has a word that was split at its en-
trance. The end.
-v           A label with what it means beside it, long enough to be
             broken once.
 \u{2022} One entry that is just as wide as the paragraph above it was,
 \u{2022} another.

name        size      a table's lines are as wide as any of the text
other       12        but they stay where they are, each one for its own
short lines
of a poem";
        let mut lines = Vec::new();
        flow(page, 50, &mut lines);
        let expected = [
            "",
            "            A running head",
            "",
            "2. A heading",
            "   This first line of the paragraph goes to the right edge of it and so does the \
             second line, which has a word that was split at its entrance. The end.",
            "-v           A label with what it means beside it, long enough to be broken once.",
            " \u{2022} One entry that is just as wide as the paragraph above it was,",
            " \u{2022} another.",
            "",
            "name        size      a table's lines are as wide as any of the text",
            "other       12        but they stay where they are, each one for its own",
            "short lines",
            "of a poem",
        ];
        assert_eq!(lines, expected);
    }

    fn sample() -> Words {
        let word = |x: i32, y: i32, text: &str| {
            let (right, bottom) = (x + 10 * text.chars().count() as i32, y + 10);
            format!(
                "<word xMin=\"{x}\" yMin=\"{y}\" xMax=\"{right}\" yMax=\"{bottom}\">{text}</word>"
            )
        };
        let lines = |lines: &[String]| format!("<block><line>{}</line></block>", lines.concat());
        let one = lines(&[word(0, 0, "The"), word(40, 0, "ﬁrst"), "</line><line>".to_owned()])
            .replace("</line></block>", &(word(0, 20, "page") + "</line></block>"));
        let two = lines(&[word(0, 0, "a &amp; b"), word(100, 0, "page")]);
        Words::parse(&format!(
            "<doc><page w=\"1\">{one}</page><page w=\"1\">{two}</page><page w=\"1\"></page></doc>"
        ))
    }

    #[test]
    fn words_are_found_over_line_ends_and_have_a_place_on_each_line() {
        let words = sample();
        let found = words.find("FIRST  page", 9);
        assert!(found.is_empty(), "as it is written, once it has a capital");
        let found = words.find("first  page", 9);
        assert_eq!(found.len(), 1);
        let spots = words.spots(&found[0], 0);
        assert_eq!(spots.len(), 2);
        assert_eq!((spots[0].left, spots[0].right, spots[1].top), (40.0, 80.0, 20.0));
        assert!(words.spots(&found[0], 1).is_empty() && words.spots(&found[0], 7).is_empty());
        // part of a word
        let part = words.spots(&words.find("ag", 1)[0], 0);
        assert_eq!((part[0].left, part[0].right), (10.0, 30.0));
        let pages = words.find("page", 9);
        assert_eq!(pages.iter().map(|at| words.page_of(at.start)).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(words.find("page", 1).len(), 1);
        assert!(words.find("page a", 9).is_empty(), "over two pages");
        assert!(words.find("", 9).is_empty() && words.find(" ", 9).is_empty());
    }

    #[test]
    fn what_is_copied_has_the_lines_of_the_page() {
        let words = sample();
        assert_eq!(words.copied(&words.page(0)), "The first\npage");
        assert_eq!(words.copied(&(0..usize::MAX)), "The first\npage\n\na&b page");
        assert_eq!(words.copied(&words.page(2)), "");
        let near = |page, x, y| words.near(page, x, y).map(|at| words.copied(&at));
        assert_eq!(near(0, 45.0, 5.0).as_deref(), Some("first"));
        assert_eq!(near(0, 300.0, 22.0).as_deref(), Some("page"));
        assert_eq!(near(2, 0.0, 0.0), None);
    }
}
