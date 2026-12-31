//! An EPUB book's package: its chapters in reading order, its list of contents, and the files it
//! holds. Everything is read from the zip; nothing outside it is ever reached for.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use super::markup::unescape;
use super::tags::{Attributes, Tags, Token};
use super::text::Text;
use crate::zip::{Limits, Wrong, Zip};

/// More chapters than any book has.
const CHAPTERS: usize = 5_000;
/// Entries of the list of contents.
const LISTED: usize = 5_000;
const DEEP: usize = 16;
/// The bytes of an entry's title, and of a path inside a book: longer ones are none.
const LABEL: usize = 500;
const PATH: usize = 4096;

pub struct Package {
    zip: Zip,
    pub title: String,
    pub author: String,
    /// The entries of the chapters, in reading order.
    pub spine: Vec<String>,
    /// Where each entry first stands in `spine`: a book may have a great many links.
    numbers: HashMap<String, usize>,
    /// The list of contents: title, how deep, and where to as `entry#fragment`.
    pub toc: Vec<(String, usize, String)>,
}

fn attribute(attributes: Attributes<'_>, wanted: &str) -> Option<String> {
    let found = attributes.each().find(|(name, _)| name.eq_ignore_ascii_case(wanted));
    found.map(|(_, value)| unescape(value).into_owned())
}

/// The words of the text, with single blanks.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Adds to a title as far as one goes: it is copied for every entry that has it.
fn add(title: &mut String, said: &str) {
    let room = LABEL.saturating_sub(title.len());
    title.push_str(&said[..said.floor_char_boundary(room)]);
}

/// The folder of an entry, with its `/`.
pub fn folder(name: &str) -> &str {
    name.rfind('/').map_or("", |at| &name[..=at])
}

/// `%20` and the like, as they were before.
pub fn unpercent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|&b| char::from(b).to_digit(16));
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The entry `href` means, seen from the folder `base`, and the fragment behind `#`. None for
/// what leads out of the book. A bare fragment means the file it is in, which the caller knows.
pub fn resolve(base: &str, href: &str) -> Option<(String, String)> {
    let (path, fragment) = href.split_once('#').unwrap_or((href, ""));
    let scheme = path.split('/').next().is_some_and(|first| first.contains(':'));
    // every entry of a book may be seen from the same folder, so that one is no longer either
    if scheme || path.starts_with("//") || base.len() + path.len() > PATH {
        return None;
    }
    let path = unpercent(path.split('?').next().unwrap_or(path));
    let mut parts: Vec<&str> = Vec::new();
    let from = if path.starts_with('/') { "" } else { base };
    for part in from.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => _ = parts.pop(),
            part => parts.push(part),
        }
    }
    Some((parts.join("/"), unpercent(fragment)))
}

struct Item {
    name: String,
    kind: String,
    is_nav: bool,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self, Wrong> {
        let zip = Zip::open(File::open(path)?, Limits::default())?;
        let container = text(&zip, "META-INF/container.xml")?;
        let tags = Tags::new(&container);
        let mut rootfile = None;
        for token in tags {
            if let Token::Open { name, attributes, .. } = token
                && name == "rootfile"
            {
                rootfile = attribute(attributes, "full-path");
                break;
            }
        }
        let rootfile = rootfile.ok_or(Wrong::Damaged)?;
        let opf = text(&zip, &rootfile)?;
        let base = folder(&rootfile);

        let (mut title, mut author) = (String::new(), String::new());
        let mut items: HashMap<String, Item> = HashMap::new();
        let mut order = Vec::new();
        let mut ncx = None;
        let tags = Tags::new(&opf);
        // the element whose text is wanted
        let mut within = "";
        for token in tags {
            match token {
                Token::Open { name, attributes, empty } => match name.as_ref() {
                    "title" if title.is_empty() && !empty => within = "title",
                    "creator" if author.is_empty() && !empty => within = "creator",
                    "item" if items.len() < 4 * CHAPTERS => {
                        let id = attribute(attributes, "id").unwrap_or_default();
                        let href = attribute(attributes, "href").unwrap_or_default();
                        let Some((name, _)) = resolve(base, &href) else { continue };
                        let kind = attribute(attributes, "media-type").unwrap_or_default();
                        let properties = attribute(attributes, "properties").unwrap_or_default();
                        let is_nav = properties.split_whitespace().any(|one| one == "nav");
                        items.insert(id, Item { name, kind, is_nav });
                    }
                    "spine" => ncx = attribute(attributes, "toc"),
                    "itemref" if order.len() < CHAPTERS => {
                        order.extend(attribute(attributes, "idref"));
                    }
                    _ => {}
                },
                Token::Text(said) if within == "title" => title = words(&said),
                Token::Text(said) if within == "creator" => author = words(&said),
                Token::Close(_) => within = "",
                Token::Text(_) => {}
            }
        }
        let spine: Vec<String> = order
            .iter()
            .filter_map(|id| items.get(id))
            .filter(|item| item.kind.contains("html") || item.kind.is_empty())
            .map(|item| item.name.clone())
            .collect();
        if spine.is_empty() {
            return Err(Wrong::Damaged);
        }
        let mut numbers = HashMap::new();
        for (at, name) in spine.iter().enumerate() {
            numbers.entry(name.clone()).or_insert(at);
        }
        if locked(&zip, &numbers) {
            return Err(Wrong::Locked);
        }
        let mut toc = Vec::new();
        if let Some(nav) = items.values().find(|item| item.is_nav)
            && let Ok(said) = text(&zip, &nav.name)
        {
            toc = read_nav(&said, &nav.name);
        }
        if toc.is_empty()
            && let Some(ncx) = ncx.and_then(|id| items.get(&id))
            && let Ok(said) = text(&zip, &ncx.name)
        {
            toc = read_ncx(&said, &ncx.name);
        }
        Ok(Self { zip, title, author, spine, numbers, toc })
    }

    /// The number of the chapter that is this entry.
    pub fn number(&self, name: &str) -> Option<usize> {
        self.numbers.get(name).copied()
    }

    /// The text of the chapter with this number.
    pub fn chapter(&self, at: usize) -> Result<String, Wrong> {
        text(&self.zip, self.spine.get(at).ok_or(Wrong::Damaged)?)
    }

    pub fn bytes(&self, name: &str, most: usize) -> Option<Vec<u8>> {
        let entry = self.zip.find(name)?;
        if most >= entry.len as usize {
            self.zip.read(entry).ok()
        } else {
            self.zip.start(entry, most).ok()
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.zip.find(name).is_some()
    }
}

fn text(zip: &Zip, name: &str) -> Result<String, Wrong> {
    let entry = zip.find(name).ok_or(Wrong::Damaged)?;
    let text = Text::read(zip.read(entry)?);
    Ok(text.all().to_owned())
}

/// Whether chapters are encrypted: fonts alone often are, and the book is still readable.
fn locked(zip: &Zip, chapters: &HashMap<String, usize>) -> bool {
    let Ok(said) = text(zip, "META-INF/encryption.xml") else { return false };
    let tags = Tags::new(&said);
    for token in tags {
        if let Token::Open { name, attributes, .. } = token
            && name == "cipherreference"
            && let Some(uri) = attribute(attributes, "URI")
            && resolve("", &uri).is_some_and(|(name, _)| chapters.contains_key(&name))
        {
            return true;
        }
    }
    false
}

fn target(from: &str, href: &str) -> Option<String> {
    let (mut name, fragment) = resolve(folder(from), href)?;
    if href.starts_with('#') {
        from.clone_into(&mut name);
    }
    Some(format!("{name}#{fragment}"))
}

/// EPUB 3: the `nav` element of type `toc`, lists within lists.
fn read_nav(said: &str, from: &str) -> Vec<(String, usize, String)> {
    let tags = Tags::new(said);
    let (mut out, mut depth, mut is_toc) = (Vec::new(), 0usize, false);
    let mut link: Option<(String, String)> = None;
    for token in tags {
        match token {
            Token::Open { name, attributes, empty } => match name.as_ref() {
                "nav" => {
                    let kind = attribute(attributes, "epub:type").unwrap_or_default();
                    is_toc = kind.split_whitespace().any(|one| one == "toc") && !empty;
                }
                "ol" | "ul" if is_toc && !empty => depth += 1,
                "a" if is_toc && !empty => {
                    link = attribute(attributes, "href").map(|href| (href, String::new()));
                }
                _ => {}
            },
            Token::Text(said) => {
                if let Some((_, title)) = &mut link {
                    add(title, &said);
                }
            }
            Token::Close(name) => match name.as_ref() {
                "nav" if is_toc => break,
                "ol" | "ul" if is_toc => depth = depth.saturating_sub(1),
                "a" => {
                    if let Some((href, title)) = link.take()
                        && let Some(target) = target(from, &href)
                        && out.len() < LISTED
                    {
                        out.push((words(&title), depth.saturating_sub(1).min(DEEP), target));
                    }
                }
                _ => {}
            },
        }
    }
    out
}

/// EPUB 2: points within points, each with a label and what it leads to.
fn read_ncx(said: &str, from: &str) -> Vec<(String, usize, String)> {
    let tags = Tags::new(said);
    let (mut out, mut depth) = (Vec::new(), 0usize);
    let (mut label, mut in_label) = (String::new(), false);
    for token in tags {
        match token {
            Token::Open { name, attributes, .. } => match name.as_ref() {
                "navpoint" => {
                    depth += 1;
                    label.clear();
                }
                "navlabel" => in_label = true,
                "content" if depth > 0 && out.len() < LISTED => {
                    let src = attribute(attributes, "src").unwrap_or_default();
                    if let Some(target) = target(from, &src) {
                        out.push((words(&label), (depth - 1).min(DEEP), target));
                    }
                }
                _ => {}
            },
            Token::Text(said) if in_label => add(&mut label, &said),
            Token::Close(name) => match name.as_ref() {
                "navpoint" => depth = depth.saturating_sub(1),
                "navlabel" => in_label = false,
                _ => {}
            },
            Token::Text(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_to_an_entry_of_the_book_or_nowhere() {
        let to = |href| resolve("OEBPS/text/", href);
        assert_eq!(to("two.xhtml#a%20b"), Some(("OEBPS/text/two.xhtml".into(), "a b".into())));
        assert_eq!(to("../img/a.png").unwrap().0, "OEBPS/img/a.png");
        assert_eq!(to("../../../../etc/passwd").unwrap().0, "etc/passwd");
        assert_eq!((to("http://example.org/a"), to("//host/a")), (None, None));
    }

    #[test]
    fn a_title_is_no_longer_than_one_is() {
        let label = "é ".repeat(10_000);
        let said = format!(
            "<navPoint><navLabel><text>{label}</text></navLabel><content src=\"a\"/></navPoint>"
        );
        assert!(read_ncx(&said, "toc.ncx")[0].0.len() <= LABEL);
        assert_eq!(resolve(&"d/".repeat(PATH), "a"), None);
    }

    #[test]
    fn the_older_list_of_contents_is_read_with_its_depths() {
        let said = r#"<ncx><navMap><navPoint><navLabel><text>One</text></navLabel>
            <content src="a.xhtml"/><navPoint><navLabel><text>Within</text></navLabel>
            <content src="a.xhtml#in"/></navPoint></navPoint></navMap></ncx>"#;
        let listed = read_ncx(said, "OPS/toc.ncx");
        let one = ("One".to_owned(), 0, "OPS/a.xhtml#".to_owned());
        assert_eq!(listed, [one, ("Within".to_owned(), 1, "OPS/a.xhtml#in".to_owned())]);
    }
}
