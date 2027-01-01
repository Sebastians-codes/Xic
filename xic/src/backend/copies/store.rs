//! What was copied, the newest first, and what of it is worth keeping. Pure.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::config::{COPIES_BYTES, SECRET_KIND};
use crate::copying::{Rules, Settings};

/// On whatever is put on the clipboard from here, to know it again.
pub const OURS: &str = "application/x-xic-copies";

const FILES: &str = "text/uri-list";
/// What GNOME's programs and files know files by, and whether they are to go
/// or to stay where they are.
const GNOME_FILES: &str = "x-special/gnome-copied-files";
const HTML: &str = "text/html";
/// What programs call plain text, the best first.
const TEXTS: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
const PNG: &str = "image/png";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Files,
    Picture,
}

/// One form of what was copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub kind: String,
    pub bytes: Arc<Vec<u8>>,
}

#[derive(Debug)]
pub struct Copy {
    pub id: u64,
    /// By the clock on the wall, in seconds.
    pub when: u64,
    pub kind: Kind,
    /// The one it is known by is the first.
    pub forms: Vec<Form>,
}

/// The forms to ask for of a copy that can be had in `kinds`; none of one that
/// is not to be kept.
pub fn wanted(kinds: &[String]) -> Vec<&str> {
    let has = |kind: &str| kinds.iter().any(|k| k == kind);
    if has(SECRET_KIND) || has(OURS) {
        return Vec::new();
    }
    let mut wanted: Vec<&str> = [FILES, GNOME_FILES]
        .into_iter()
        .filter(|k| has(k))
        .collect();
    wanted.extend(TEXTS.into_iter().find(|k| has(k)));
    if wanted.is_empty() {
        // Some programs offer a picture of their text beside it: then the text
        // is what was copied.
        let any = || kinds.iter().find(|k| k.starts_with("image/"));
        let png = has(PNG).then_some(PNG);
        wanted.extend(png.or_else(|| any().map(String::as_str)));
    }
    if !wanted.is_empty() && has(HTML) {
        wanted.push(HTML);
    }
    wanted
}

/// Whether a list of addresses has a file among them.
fn has_files(list: &[u8]) -> bool {
    let mut lines = list.split(|&b| b == b'\n');
    lines.any(|line| line.starts_with(b"file://"))
}

/// What the forms are of, that one first; `None` if nothing is in them.
fn sorted(mut forms: Vec<Form>) -> Option<(Kind, Vec<Form>)> {
    forms.retain(|f| !f.bytes.iter().all(u8::is_ascii_whitespace));
    for form in forms.iter_mut().filter(|f| f.kind == GNOME_FILES) {
        // Cut files went as they were first pasted. Put back later they would
        // go again, from wherever they are by then.
        if let Some(rest) = form.bytes.strip_prefix(b"cut") {
            form.bytes = Arc::new([b"copy", rest].concat());
        }
    }
    let is = |form: &Form| match &*form.kind {
        FILES if has_files(&form.bytes) => Some(Kind::Files),
        kind if TEXTS.contains(&kind) => Some(Kind::Text),
        kind if kind.starts_with("image/") => Some(Kind::Picture),
        _ => None,
    };
    let found = [Kind::Files, Kind::Text, Kind::Picture]
        .into_iter()
        .find_map(|kind| Some((forms.iter().position(|f| is(f) == Some(kind))?, kind)));
    let (at, kind) = found?;
    forms.swap(0, at);
    Some((kind, forms))
}

impl Copy {
    /// What it is known by.
    pub fn whole(&self) -> &Arc<Vec<u8>> {
        &self.forms[0].bytes
    }

    fn held(&self) -> usize {
        self.forms.iter().map(|f| f.bytes.len()).sum()
    }

    /// Its size in pixels, as far as a PNG says it.
    pub fn pixels(&self) -> (u32, u32) {
        let number = |at: usize| {
            let bytes = self.whole().get(at..at + 4)?;
            Some(u32::from_be_bytes(bytes.try_into().ok()?))
        };
        let is_png = self.whole().starts_with(b"\x89PNG\r\n\x1a\n");
        let size = || Some((number(16)?, number(20)?));
        is_png.then(size).flatten().unwrap_or_default()
    }
}

/// The names to offer `forms` by.
pub fn offered(forms: &[Form]) -> Vec<&str> {
    let mut names = Vec::new();
    for form in forms {
        match TEXTS.contains(&&*form.kind) {
            true => names.extend(TEXTS),
            false => names.push(&*form.kind),
        }
    }
    names.push(OURS);
    names
}

/// What to paste where `kind` is asked for.
pub fn pasted<'a>(forms: &'a [Form], kind: &str) -> Option<&'a Arc<Vec<u8>>> {
    let text = TEXTS.contains(&kind);
    let same = |f: &&Form| f.kind == kind || (text && TEXTS.contains(&&*f.kind));
    forms.iter().find(same).map(|f| &f.bytes)
}

/// Every copy there is.
pub struct Store {
    /// The newest first, and so the one that has been here longest last.
    list: VecDeque<Copy>,
    next: u64,
    rules: Rules,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            list: VecDeque::new(),
            next: 0,
            rules: Settings::DEFAULT.rules(),
        }
    }
}

/// What taking one in changed: its number, and those that had to go for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    pub id: u64,
    pub gone: Vec<u64>,
}

impl Store {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Copy> {
        self.list.iter()
    }

    pub fn get(&self, id: u64) -> Option<&Copy> {
        self.list.iter().find(|c| c.id == id)
    }

    pub fn rules(&self) -> Rules {
        self.rules
    }

    /// Goes by other rules from now on, and says which had to go for it.
    pub fn obey(&mut self, rules: Rules, now: u64) -> Vec<u64> {
        self.rules = rules;
        let mut gone = self.outlived(now);
        gone.extend(self.trim());
        gone
    }

    /// Forgets those that were kept as long as they may be, and says which.
    pub fn outlived(&mut self, now: u64) -> Vec<u64> {
        let lasts = u64::from(self.rules.seconds);
        // A clock that was set back makes nothing older.
        let old = |c: &Copy| lasts > 0 && now.saturating_sub(c.when) >= lasts;
        let mut gone = Vec::new();
        while self.list.back().is_some_and(old) {
            gone.extend(self.list.pop_back().map(|c| c.id));
        }
        gone
    }

    /// In how many seconds the next one is.
    pub fn until_next(&self, now: u64) -> Option<u64> {
        let lasts = u64::from(self.rules.seconds);
        let oldest = self.list.back().filter(|_| lasts > 0)?;
        Some(lasts.saturating_sub(now.saturating_sub(oldest.when)))
    }

    /// Forgets the oldest of too many.
    fn trim(&mut self) -> Vec<u64> {
        let most = self.rules.most as usize;
        let mut gone = Vec::new();
        let mut held: usize = self.list.iter().map(Copy::held).sum();
        while self.list.len() > most || (held > COPIES_BYTES && self.list.len() > 1) {
            let Some(oldest) = self.list.pop_back() else {
                break;
            };
            held -= oldest.held();
            gone.push(oldest.id);
        }
        gone
    }

    /// Takes in what was copied; `None` if there is nothing in it, or nothing
    /// is to be kept. The same
    /// copied again is no second one: it is the newest then.
    pub fn add(&mut self, forms: Vec<Form>, when: u64) -> Option<Added> {
        if self.rules.most == 0 {
            return None;
        }
        let (kind, forms) = sorted(forms)?;
        let same = |c: &Copy| c.kind == kind && c.whole() == &forms[0].bytes;
        let id = match self.list.iter().position(same) {
            Some(at) => self.list.remove(at)?.id,
            None => {
                self.next += 1;
                self.next
            }
        };
        self.list.push_front(Copy {
            id,
            when,
            kind,
            forms,
        });
        let gone = self.trim();
        Some(Added { id, gone })
    }

    /// One is used again: it is the newest then.
    pub fn touch(&mut self, id: u64, when: u64) -> Option<&Copy> {
        let at = self.list.iter().position(|c| c.id == id)?;
        let copy = self.list.remove(at)?;
        self.list.push_front(Copy { when, ..copy });
        self.list.front()
    }

    /// Whether there was one to forget.
    pub fn forget(&mut self, id: u64) -> bool {
        let at = self.list.iter().position(|c| c.id == id);
        at.and_then(|at| self.list.remove(at)).is_some()
    }

    /// Forgets all, and says which.
    pub fn clear(&mut self) -> Vec<u64> {
        self.list.drain(..).map(|c| c.id).collect()
    }
}

#[cfg(test)]
mod tests;
