//! A book or a web page, read into the blocks of text it shows: all of it, or as much as fills
//! the first screen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qxtui::Size;
use qxtui::core::Cancel;

use super::contents::Chapter;
use super::epub::{self, Package};
use super::flow::{Block, Picture};
use super::html::{self, Around, Page};
use super::text::Text;
use super::tool::{self, Failed, Limits};
use crate::zip::Wrong;

/// How much of a web page's file is read.
const HTML: usize = 8 << 20;
/// The text that fills the first screen of a book, and more.
const FIRST: usize = 24 << 10;
/// The beginning of a picture that says how large it is.
const HEAD: usize = 256 << 10;
/// More of its chapters' markup than any book has: one that names the same long chapter over and
/// over is cut there.
const MARKUP: usize = 64 << 20;
/// Named places of a whole book, and pictures whose size is looked up.
const NAMES: usize = 200_000;
const PICTURES: usize = 2_000;
/// The largest picture file that is shown.
pub const PICTURE: usize = 32 << 20;

/// Where the text comes from, and with it the pictures in it.
pub enum Source {
    Book(Box<Package>),
    /// A web page, and the folder it is in.
    Page(PathBuf),
}

/// The sizes of the pictures looked up so far: a text may name one a great many times, and each
/// look reads the file.
#[derive(Default)]
struct Sizes(RefCell<HashMap<String, Option<Size>>>);

impl Sizes {
    fn of(&self, name: &str, look: impl FnOnce() -> Option<Size>) -> Option<Size> {
        let mut known = self.0.borrow_mut();
        if let Some(&size) = known.get(name) {
            return size;
        }
        if known.len() == PICTURES {
            return None;
        }
        let size = look();
        known.insert(name.to_owned(), size);
        size
    }
}

/// A place in the text that means the same however much of it is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub chapter: u32,
    pub block: u32,
    pub byte: u32,
}

impl Place {
    /// As the list of contents counts places.
    pub fn target(self) -> usize {
        (self.chapter as usize) << 20 | self.block.min((1 << 20) - 1) as usize
    }

    pub fn of_target(target: usize) -> Self {
        Place { chapter: (target >> 20) as u32, block: (target & ((1 << 20) - 1)) as u32, byte: 0 }
    }
}

#[derive(Debug, Default)]
pub struct Doc {
    pub title: String,
    pub blocks: Vec<Block>,
    /// The chapters that are read: their number and first block, in order.
    pub chapters: Vec<(u32, u32)>,
    /// The named places, as `chapter#name`.
    pub ids: HashMap<String, Place>,
    /// Whether these are all of them.
    pub is_whole: bool,
}

impl Doc {
    /// The block a place is in; the nearest there is of what isn't read.
    pub fn block_of(&self, place: Place) -> usize {
        let after = self.chapters.partition_point(|&(number, _)| number <= place.chapter);
        let Some(&(number, first)) = self.chapters.get(after.saturating_sub(1)) else { return 0 };
        let end = self.chapters.get(after).map_or(self.blocks.len(), |&(_, first)| first as usize);
        let within = if number == place.chapter { place.block as usize } else { 0 };
        (first as usize + within).min(end.saturating_sub(1))
    }

    pub fn place_of(&self, block: usize, byte: u32) -> Place {
        let after = self.chapters.partition_point(|&(_, first)| first as usize <= block);
        let (chapter, first) =
            self.chapters.get(after.saturating_sub(1)).copied().unwrap_or((0, 0));
        Place { chapter, block: block.saturating_sub(first as usize) as u32, byte }
    }

    fn add(&mut self, chapter: u32, page: Page) {
        let first = self.blocks.len() as u32;
        self.chapters.push((chapter, first));
        self.ids.insert(format!("{chapter}#"), Place { chapter, ..Place::default() });
        for (name, block, byte) in page.ids {
            let place = Place { chapter, block: block as u32, byte };
            if self.ids.len() < NAMES {
                self.ids.entry(format!("{chapter}#{name}")).or_insert(place);
            }
        }
        self.blocks.extend(page.blocks);
        // a chapter without anything in it still has its place
        if self.blocks.len() as u32 == first {
            self.blocks.push(Block::new(super::flow::Kind::Words, ""));
        }
    }
}

impl Source {
    pub fn open(path: &Path, is_book: bool) -> Result<Self, Failed> {
        if !is_book {
            return Ok(Source::Page(path.to_owned()));
        }
        Package::open(path).map(|book| Source::Book(Box::new(book))).map_err(said)
    }

    /// The list of contents of a book, each entry's place as far as `doc` knows it.
    pub fn contents(&self, doc: &Doc) -> Vec<Chapter> {
        let Source::Book(book) = self else { return Vec::new() };
        let chapter = |(title, depth, target): &(String, usize, String)| {
            let (name, fragment) = target.split_once('#').unwrap_or((target, ""));
            let at = book.number(name)? as u32;
            let known = doc.ids.get(&format!("{at}#{fragment}"));
            let place = known.copied().unwrap_or(Place { chapter: at, ..Place::default() });
            Some(Chapter { title: title.clone(), depth: *depth, target: place.target() })
        };
        book.toc.iter().filter_map(chapter).collect()
    }

    /// All the text, or from the chapter `from` on only as much as fills a screen.
    pub fn read(&self, from: u32, whole: bool, cancel: &Cancel) -> Result<Doc, Failed> {
        let mut doc = Doc { is_whole: true, ..Doc::default() };
        let sizes = Sizes::default();
        match self {
            Source::Page(path) => {
                let mut bytes = Vec::new();
                File::open(path)?.take(HTML as u64).read_to_end(&mut bytes)?;
                let page = self.page(&decoded(bytes, cancel)?, path, &sizes, cancel);
                doc.title = page.title.clone();
                doc.add(0, page);
            }
            Source::Book(book) => {
                let from = (from as usize).min(book.spine.len() - 1);
                let from = if whole { 0 } else { from };
                let (mut read, mut markup) = (0, 0);
                for at in from..book.spine.len() {
                    if cancel.is_cancelled() {
                        return Err(Failed::Cancelled);
                    }
                    let page = match book.chapter(at) {
                        Ok(text) => {
                            markup += text.len();
                            self.chapter(&text, at, &sizes, cancel)
                        }
                        // the rest of the book is still worth reading
                        Err(why) => {
                            let text = format!("<p><i>This chapter can't be read: {why}</i></p>");
                            self.chapter(&text, at, &sizes, cancel)
                        }
                    };
                    // one of nothing but rules fills a screen too, with no text at all
                    read += page.blocks.iter().map(|block| block.text.len() + 1).sum::<usize>();
                    doc.add(at as u32, page);
                    if !whole && read >= FIRST {
                        doc.is_whole = from == 0 && at + 1 == book.spine.len();
                        break;
                    }
                    doc.is_whole = from == 0;
                    if doc.blocks.len() >= html::MOST || markup >= MARKUP {
                        let cut = "… and more, which is left out here.";
                        doc.blocks.push(Block::new(super::flow::Kind::Words, cut));
                        break;
                    }
                }
                doc.title = book.title.clone();
            }
        }
        // what was given up in the middle of a page is not the page
        if cancel.is_cancelled() {
            return Err(Failed::Cancelled);
        }
        Ok(doc)
    }

    fn chapter(&self, text: &str, at: usize, sizes: &Sizes, cancel: &Cancel) -> Page {
        let Source::Book(book) = self else { return Page::default() };
        let name = &book.spine[at];
        let folder = epub::folder(name);
        let link = |href: &str| -> Option<Arc<str>> {
            if leads_out(href) {
                return Some(href.into());
            }
            let (mut to, fragment) = epub::resolve(folder, href)?;
            if href.starts_with('#') {
                to.clone_from(name);
            }
            let number = book.number(&to)?;
            Some(format!("#{number}#{fragment}").into())
        };
        let picture = |source: &str| {
            let (to, _) = epub::resolve(folder, source)?;
            if !book.has(&to) {
                return None;
            }
            let size = sizes.of(&to, || size(&book.bytes(&to, HEAD)?))?;
            Some(Picture { source: to.into(), size })
        };
        html::read(text, Around { link: &link, picture: &picture, cancel })
    }

    fn page(&self, text: &str, path: &Path, sizes: &Sizes, cancel: &Cancel) -> Page {
        let folder = path.parent().unwrap_or(Path::new("."));
        let link = |href: &str| -> Option<Arc<str>> {
            match href.strip_prefix('#') {
                Some(name) => Some(format!("#0#{}", epub::unpercent(name)).into()),
                None => leads_out(href).then(|| href.into()),
            }
        };
        let picture = |source: &str| {
            let name = beside(source)?;
            let size = sizes.of(&name, || size(&start(&folder.join(&name), HEAD)?))?;
            Some(Picture { source: name.into(), size })
        };
        html::read(text, Around { link: &link, picture: &picture, cancel })
    }

    /// The bytes of a picture named by [`Picture::source`].
    pub fn picture(&self, name: &str) -> Option<Vec<u8>> {
        match self {
            Source::Book(book) => book.bytes(name, PICTURE),
            Source::Page(path) => {
                let bytes = start(&path.parent()?.join(name), PICTURE + 1)?;
                (bytes.len() <= PICTURE).then_some(bytes)
            }
        }
    }
}

fn said(wrong: Wrong) -> Failed {
    match wrong {
        Wrong::Disk(error) => error.into(),
        Wrong::Locked => Failed::Because("This book is locked (DRM)".into()),
        wrong => Failed::Because(format!("This book can't be read: {wrong}")),
    }
}

/// The first `most` bytes of an ordinary file.
fn start(path: &Path, most: usize) -> Option<Vec<u8>> {
    // a pipe or a device would never end
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(most as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// A link the terminal can open.
pub fn leads_out(url: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme))
}

/// The path of a picture beside a page, or below its folder; none for anything else.
fn beside(source: &str) -> Option<String> {
    let path = source.split(['?', '#']).next()?;
    if path.is_empty() || path.starts_with('/') || path.split('/').next()?.contains(':') {
        return None;
    }
    let path = epub::unpercent(path);
    (!path.split('/').any(|part| part == "..") && !path.starts_with('/')).then_some(path)
}

/// A web page's text in the encoding it says it has.
pub fn decoded(bytes: Vec<u8>, cancel: &Cancel) -> Result<String, Failed> {
    let has_mark =
        matches!(bytes[..], [0xff, 0xfe, ..] | [0xfe, 0xff, ..] | [0xef, 0xbb, 0xbf, ..]);
    let charset = (!has_mark).then(|| charset(&bytes[..bytes.len().min(2048)])).flatten();
    match charset {
        Some(name) if !matches!(name.as_str(), "utf-8" | "utf8" | "us-ascii") => {
            let name = match name.as_str() {
                // what calls itself so is nearly always this
                "iso-8859-1" | "latin1" => "WINDOWS-1252".to_owned(),
                name => name.to_ascii_uppercase(),
            };
            let bytes: Arc<[u8]> = bytes.into();
            let arguments = |command: &mut std::process::Command| {
                command.args(["-c", "-f", &name, "-t", "UTF-8"]);
            };
            let limits = Limits { bytes: 4 * HTML, ..Limits::default() };
            match tool::piped("iconv", arguments, Arc::clone(&bytes), limits, cancel) {
                Ok(read) if !read.is_empty() => Ok(String::from_utf8_lossy(&read).into_owned()),
                Err(Failed::Cancelled) => Err(Failed::Cancelled),
                // a name nobody knows: read as if it said nothing
                _ => Ok(Text::read(bytes.to_vec()).all().to_owned()),
            }
        }
        _ => Ok(Text::read(bytes).all().to_owned()),
    }
}

/// The word of `charset=` in the head of a page.
fn charset(head: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    let at = head.find("charset=").map(|at| at + 8).or_else(|| {
        head.starts_with("<?xml").then(|| head.find("encoding=").map(|at| at + 9)).flatten()
    })?;
    let rest = head[at..].trim_start_matches(['"', '\'']);
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c)));
    let name = &rest[..end.unwrap_or(rest.len())];
    (!name.is_empty() && !name.starts_with('-') && name.len() < 40).then(|| name.to_owned())
}

/// The pixels of a picture, from its beginning: PNG, JPEG, GIF and WebP.
pub fn size(bytes: &[u8]) -> Option<Size> {
    let big = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let small = |at: usize| Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let size = |w: u32, h: u32| {
        let fits = |side: u32| (1..=30_000).contains(&side);
        (fits(w) && fits(h)).then(|| Size::new(w as i32, h as i32))
    };
    if bytes.starts_with(b"\x89PNG") {
        let long = |at| Some((u32::from(big(at)?) << 16) | u32::from(big(at + 2)?));
        return size(long(16)?, long(20)?);
    }
    if bytes.starts_with(b"GIF8") {
        return size(small(6)?.into(), small(8)?.into());
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return match bytes.get(12..16)? {
            b"VP8 " => size((small(26)? & 0x3fff).into(), (small(28)? & 0x3fff).into()),
            b"VP8L" => {
                let bits = u32::from_le_bytes(*bytes.get(21..)?.first_chunk()?);
                size((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
            }
            b"VP8X" => {
                let long =
                    |at| Some(u32::from(small(at)?) | (u32::from(*bytes.get(at + 2)?) << 16));
                size(long(24)? + 1, long(27)? + 1)
            }
            _ => None,
        };
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut at = 2;
        while *bytes.get(at)? == 0xff {
            let marker = *bytes.get(at + 1)?;
            match marker {
                0xff => at += 1,
                0x01 | 0xd0..=0xd9 => at += 2,
                0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                    return size(big(at + 7)?.into(), big(at + 5)?.into());
                }
                _ => at += 2 + usize::from(big(at + 2)?),
            }
        }
    }
    None
}

/// A picture's pixels, four bytes each, at `size`; ffmpeg reads what a book has.
pub fn pixels(bytes: Vec<u8>, size: Size, cancel: &Cancel) -> Result<Vec<u8>, Failed> {
    let kind = match bytes.get(..4) {
        Some(b"\x89PNG") => "png_pipe",
        Some(b"GIF8") => "gif",
        Some(b"RIFF") => "webp_pipe",
        _ => "jpeg_pipe",
    };
    let Size { w, h } = size;
    let filter = format!("scale={w}:{h},format=rgba");
    let arguments = |command: &mut std::process::Command| {
        command.args(["-v", "error", "-protocol_whitelist", "pipe", "-f", kind]);
        command.args(["-i", "pipe:0", "-vf", &filter, "-frames:v", "1"]);
        command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    };
    let long = w.max(0) as usize * h.max(0) as usize * 4;
    let limits = Limits { bytes: long, ..Limits::default() };
    let pixels = tool::piped("ffmpeg", arguments, bytes.into(), limits, cancel)?;
    let is_whole = pixels.len() == long;
    is_whole.then_some(pixels).ok_or_else(|| Failed::Because("not a picture".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::tests::zipped;

    #[test]
    fn a_book_that_names_one_chapter_over_and_over_is_cut() {
        let container = br#"<container><rootfile full-path="book.opf"/></container>"#;
        let spine = r#"<itemref idref="c"/>"#.repeat(40);
        let opf = format!(
            r#"<package><manifest><item id="c" href="c.xhtml"/></manifest>
            <spine>{spine}</spine></package>"#
        );
        let chapter = "<p>x</p>".repeat(100_000);
        let bytes = zipped(&[
            ("META-INF/container.xml", container),
            ("book.opf", opf.as_bytes()),
            ("c.xhtml", chapter.as_bytes()),
        ]);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/repeated.epub");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let source = Source::open(&path, true).unwrap();
        let doc = source.read(0, true, &Cancel::default()).unwrap();
        assert_eq!(doc.blocks.len(), html::MOST + 1);
        assert!(doc.blocks.last().unwrap().text.contains("left out"));
    }

    #[test]
    fn only_a_picture_beside_the_page_is_its_picture() {
        assert_eq!(beside("img/a%20b.png?x"), Some("img/a b.png".into()));
        for other in ["/etc/a.png", "../a.png", "%2e%2e/a.png", "https://e.org/a.png", "data:x", ""]
        {
            assert_eq!(beside(other), None, "{other}");
        }
    }

    #[test]
    fn a_page_is_read_in_the_encoding_it_names() {
        let page = b"<meta charset=\"iso-8859-1\"><p>gr\xfcn \x80</p>".to_vec();
        assert!(decoded(page, &Cancel::default()).unwrap().contains("grün €"));
        assert_eq!(
            charset(b"<meta http-equiv=c content='text/html; charset=EUC-KR'>"),
            Some("euc-kr".into())
        );
        assert_eq!(charset(b"<p>charset is a word"), None);
    }

    #[test]
    fn a_picture_says_its_size_at_its_beginning() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\0\0\0\0\x20\x08\x06\0\0\0";
        assert_eq!(size(png), Some(Size::new(256, 32)));
        assert_eq!(size(b"GIF89a\x10\0\x08\0"), Some(Size::new(16, 8)));
        assert_eq!(
            size(b"\xff\xd8\xff\xe0\0\x04ab\xff\xc0\0\x11\x08\0\x20\0\x10"),
            Some(Size::new(16, 32))
        );
        assert_eq!((size(b"\xff\xd8\xff\xe0\xff\xff"), size(b"nothing")), (None, None));
    }
}
