//! Small pictures of files, in the cache all file managers share (the freedesktop thumbnail
//! specification): what another one made is shown at once, and what is made here serves it.

mod md5;
pub(super) mod png;

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use qxtui::Size;
use qxtui::core::Cancel;
use qxtui::terminal::pictures::Still;

use super::kind::{Format, HEAD, Kind};
use super::shelf::Shelf;
use super::tool::{self, Failed, LOOK, Limits};
use super::{header, media};

/// The sizes the cache has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Edge {
    Normal,
    Large,
    XLarge,
    XxLarge,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Normal, Edge::Large, Edge::XLarge, Edge::XxLarge];

    /// The smallest that fills `pixels` a side.
    pub fn filling(pixels: i32) -> Edge {
        Self::ALL.into_iter().find(|edge| edge.pixels() >= pixels).unwrap_or(Edge::XxLarge)
    }

    /// The longest side a picture of it has.
    pub fn pixels(self) -> i32 {
        128 << self as i32
    }

    fn folder(self) -> &'static str {
        match self {
            Edge::Normal => "normal",
            Edge::Large => "large",
            Edge::XLarge => "x-large",
            Edge::XxLarge => "xx-large",
        }
    }
}

/// A small picture, ready to be shown.
#[derive(Clone, Debug)]
pub struct Thumb {
    pub size: Size,
    pub png: Arc<[u8]>,
}

impl Thumb {
    fn new(png: Vec<u8>) -> Option<Self> {
        Some(Self { size: png::size(&png)?, png: png.into() })
    }

    pub fn still(&self) -> Still {
        Still::png(self.png.clone())
    }
}

/// The cache. Clones share it, and with it the number of pictures made at a time.
#[derive(Clone)]
pub struct Thumbs {
    folder: Arc<Path>,
    turns: Arc<Turns>,
    shelf: Shelf,
}

impl Thumbs {
    /// `cache` is the folder for caches: `$XDG_CACHE_HOME`, or `~/.cache`.
    pub fn new(cache: &Path) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, usize::from);
        // where 16 threads can run, 12 pictures at a time fill a view of new photos in a third
        // of the time 4 take, and 16 are little faster
        let turns = Turns::new((cores * 3 / 4).max(2));
        let shelf = Shelf::new(cache.join("files").join("reading"));
        Self { folder: cache.join("thumbnails").into(), turns: Arc::new(turns), shelf }
    }

    /// Where what is read was left.
    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    /// How many pictures are made at a time at most, whoever asks.
    pub fn at_once(&self) -> usize {
        self.turns.all
    }

    /// A turn at making a picture, to be kept while one is made; none when given up meanwhile.
    pub fn turn(&self, cancel: &Cancel) -> Option<impl Sized + '_> {
        self.turns.take(1, cancel).ok()
    }

    /// The picture of `file` if there is one that is not older than it, of `edge` or larger.
    /// Reads a small file or two: fast, but not for the frame thread.
    pub fn cached(&self, file: &Path, edge: Edge) -> Option<Thumb> {
        let seconds = fs::metadata(file).ok()?.mtime();
        self.look(&Name::of(file)?, seconds, edge)
    }

    /// The picture of `file`, whose type is `mime`: the one there is, else made now and kept.
    /// Takes from a millisecond to seconds; for a job.
    pub fn get(
        &self,
        file: &Path,
        mime: &str,
        edge: Edge,
        cancel: &Cancel,
    ) -> Result<Thumb, Failed> {
        let about = fs::metadata(file)?;
        let name = Name::of(file).ok_or_else(|| Failed::Because("not a whole path".into()))?;
        if let Some(thumb) = self.look(&name, about.mtime(), edge) {
            return Ok(thumb);
        }
        if !about.is_file() {
            return Err(Failed::Because("not a file".into()));
        }
        if self.has_failed(&name, about.mtime()) {
            return Err(Failed::Because("it can't be read".into()));
        }
        let mut head = Vec::with_capacity(HEAD);
        File::open(file)?.take(HEAD as u64).read_to_end(&mut head)?;
        let kind = Kind::of(mime, &head);
        if !kind.has_thumbnail() {
            return Err(Failed::Because("no picture for this kind of file".into()));
        }
        let made = {
            let _turn = self.turns.take(turns_for(file, kind), cancel)?;
            make(file, kind, edge, cancel)
        };
        self.take_in(file, &name, &about, edge, made)
    }

    /// Keeps what was made of a file, or that nothing can be.
    fn take_in(
        &self,
        file: &Path,
        name: &Name,
        about: &Metadata,
        edge: Edge,
        made: Result<Vec<u8>, Failed>,
    ) -> Result<Thumb, Failed> {
        let keeps = !file.starts_with(&*self.folder);
        let marks = [
            ("Thumb::URI", name.uri.clone()),
            ("Thumb::MTime", about.mtime().to_string()),
            ("Thumb::Size", about.len().to_string()),
            ("Software", "files".to_owned()),
        ];
        match made {
            Ok(png) => {
                let png = png::marked(&png, &marks)
                    .ok_or_else(|| Failed::Because("it can't be read".into()))?;
                if keeps {
                    // one that can't be kept is still shown
                    _ = self.keep(&self.folder.join(edge.folder()), name, &png);
                }
                Thumb::new(png).ok_or_else(|| Failed::Because("it can't be read".into()))
            }
            Err(Failed::Because(why)) => {
                if keeps && let Some(png) = png::marked(png::DOT, &marks) {
                    _ = self.keep(&self.failures(), name, &png);
                }
                Err(Failed::Because(why))
            }
            Err(other) => Err(other),
        }
    }

    fn failures(&self) -> PathBuf {
        self.folder.join("fail").join(concat!("files-", env!("CARGO_PKG_VERSION")))
    }

    fn look(&self, name: &Name, seconds: i64, edge: Edge) -> Option<Thumb> {
        Edge::ALL.into_iter().filter(|&e| e >= edge).find_map(|e| {
            let png = fs::read(self.folder.join(e.folder()).join(&name.file)).ok()?;
            name.fits(&png, seconds).then(|| Thumb::new(png)).flatten()
        })
    }

    fn has_failed(&self, name: &Name, seconds: i64) -> bool {
        fs::read(self.failures().join(&name.file)).is_ok_and(|png| name.fits(&png, seconds))
    }

    /// Under another name first: who looks meanwhile finds the old one or none, never a half.
    fn keep(&self, folder: &Path, name: &Name, png: &[u8]) -> std::io::Result<()> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let part = folder.join(format!(".files-{}-{count}.part", std::process::id()));
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)
            .and_then(|mut file| file.write_all(png))
            .and_then(|()| fs::rename(&part, folder.join(&name.file)));
        if written.is_err() {
            _ = fs::remove_file(&part);
        }
        written
    }
}

/// What a file is called in the cache.
struct Name {
    uri: String,
    file: String,
}

impl Name {
    /// `None` for a path that does not begin at the root.
    fn of(file: &Path) -> Option<Self> {
        if !file.is_absolute() {
            return None;
        }
        let uri = uri(file);
        let file = format!("{}.png", md5::hex(uri.as_bytes()));
        Some(Self { uri, file })
    }

    /// Whether the cached picture is of this file as it is now.
    fn fits(&self, png: &[u8], seconds: i64) -> bool {
        let mark = |key| png::mark(png, key);
        mark("Thumb::MTime").is_some_and(|at| at == seconds.to_string().as_bytes())
            && mark("Thumb::URI").is_none_or(|uri| uri == self.uri.as_bytes())
    }
}

/// The path as GLib writes it: the name in the cache is made of it, so every byte counts.
fn uri(file: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in file.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()/&=:@+$,".contains(&byte) {
            uri.push(byte.into());
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Lets so many make a picture at a time: a folder of a thousand asks for all at once.
struct Turns {
    all: usize,
    free: Mutex<usize>,
    left: Condvar,
}

/// So many of the turns, given back when let go of.
struct Turn<'a>(&'a Turns, usize);

/// How many turns a picture takes: a large one, unpacked, fills the memory of several.
fn turns_for(file: &Path, kind: Kind) -> usize {
    const PIXELS: f64 = 32e6;
    match kind {
        Kind::Picture(Format::Svg) => 1,
        Kind::Picture(format) | Kind::Video(format) => match header::look(file, format) {
            Some(look) => 1 + (look.width * look.height / PIXELS) as usize,
            // its size isn't known yet, and a video holds several frames
            None => 2,
        },
        _ => 1,
    }
}

impl Turns {
    fn new(all: usize) -> Self {
        Self { all, free: Mutex::new(all), left: Condvar::new() }
    }

    fn take(&self, count: usize, cancel: &Cancel) -> Result<Turn<'_>, Failed> {
        let count = count.min(self.all);
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if cancel.is_cancelled() {
                return Err(Failed::Cancelled);
            }
            if *free >= count {
                *free -= count;
                return Ok(Turn(self, count));
            }
            free = self.left.wait_timeout(free, LOOK).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += self.1;
        // one that waits for more than came back would keep it from the others
        self.0.left.notify_all();
    }
}

fn make(file: &Path, kind: Kind, edge: Edge, cancel: &Cancel) -> Result<Vec<u8>, Failed> {
    let side = edge.pixels();
    let limits = Limits { bytes: 32 << 20, ..Limits::default() };
    match kind {
        Kind::Pdf => {
            let arguments = |c: &mut Command| {
                c.args(["-png", "-singlefile", "-scale-to", &side.to_string()]).arg(file);
            };
            tool::output("pdftoppm", arguments, limits, cancel)
        }
        Kind::Picture(Format::Svg) => {
            let side = side.to_string();
            let arguments = |c: &mut Command| {
                c.args(["--keep-aspect-ratio", "-w", &side, "-h", &side]).arg(file);
            };
            tool::output("rsvg-convert", arguments, limits, cancel)
        }
        Kind::Picture(format) | Kind::Video(format) | Kind::Sound(format) => {
            media::small(file, format, side, limits, cancel)
        }
        _ => Err(Failed::Because("no picture for this kind of file".into())),
    }
}

#[cfg(test)]
mod tests;
