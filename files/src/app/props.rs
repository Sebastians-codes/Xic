//! The window that says what a file is: its kind, size, dates, rights and the program that opens
//! it. A folder's size is counted while the window is open.

use std::collections::HashSet;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use qxtui::Size;
use qxtui::core::{Ui, View, Widget, canvas::Canvas};
use qxtui::render::width;
use qxtui::widgets::{Modal, ModalEvent};

use super::paint::ink;
use super::{Files, Msg, format, jobs, kind};
use crate::desktop::{self, apps::Apps, mime::MimeDb};
use crate::read;

/// How often a count that is still running says where it is.
const NEWS: Duration = Duration::from_millis(100);
/// The widest a value is shown before it is cut short.
const WIDEST: i32 = 64;

/// What the open window shows.
pub struct Properties {
    paths: Vec<PathBuf>,
    /// The paths are what was marked, not a folder asked about on its own.
    marked: bool,
    /// The window is up: it waits for the rows, so that it opens in its place.
    open: bool,
    /// Which window a thread's news is for.
    number: u64,
    rows: Vec<(&'static str, String)>,
    total: Tally,
    counting: bool,
    /// Ends the count when the window is gone.
    stop: Arc<AtomicBool>,
}

impl Drop for Properties {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What has been counted so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    files: u64,
    folders: u64,
    bytes: u64,
    /// What it takes on the disk.
    disk: u64,
    /// Folders that would not be read.
    closed: u64,
    /// Folders on which another disk lies: theirs is not counted.
    others: u64,
}

pub enum News {
    Said(Vec<(&'static str, String)>),
    Counted(Tally, bool),
}

/// The rows of the window.
struct Body;

impl Widget<Files> for Body {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let Some(shown) = &cx.app.properties else { return };
        let rows = shown.lines();
        let labels = rows.iter().map(|(label, _)| width::of_text(label)).max().unwrap_or(0);
        let room = canvas.width() - labels - 2;
        for (y, (label, value)) in rows.iter().enumerate() {
            let y = y as i32;
            canvas.text(0, y, label, ink(theme.dim, theme.panel_bg));
            canvas.text_fit(labels + 2, y, room, value, ink(theme.text, theme.panel_bg));
        }
    }
}

impl Properties {
    /// Every row: what was looked up, with the size as far as it is counted.
    fn lines(&self) -> Vec<(&'static str, String)> {
        let t = self.total;
        let mut rows = self.rows.clone();
        if rows.is_empty() {
            return rows;
        }
        // the exact count, where the short form has rounded it away
        let exact = |bytes: u64| {
            let short = format::size(bytes);
            if bytes < 1000 { short } else { format!("{short} ({} bytes)", grouped(bytes)) }
        };
        let mut size = exact(t.bytes);
        if self.counting {
            size.push_str(", counting…");
        }
        let at = rows.iter().position(|(label, _)| *label == "Where").map_or(1, |at| at + 1);
        let mut sizes = vec![("Size", size), ("On disk", exact(t.disk))];
        if t.files + t.folders > 1 || t.folders > 0 {
            let said = |n: u64, one: &str| {
                format!("{} {one}{}", grouped(n), if n == 1 { "" } else { "s" })
            };
            let mut holds = format!("{}, {}", said(t.files, "file"), said(t.folders, "folder"));
            if t.closed > 0 {
                holds.push_str(&format!(" · {} would not open", said(t.closed, "folder")));
            }
            if t.others > 0 {
                holds.push_str(" · other disks in it left out");
            }
            sizes.insert(0, ("Holds", holds));
        }
        rows.splice(at..at, sizes);
        rows
    }
}

/// `1234567` as `1 234 567`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

/// `rwxr-x---  750`, with the bits that change who a program runs as where there are any.
fn rights(mode: u32) -> String {
    let mut letters = String::new();
    for at in (0..9).rev() {
        let on = mode & (1 << at) != 0;
        letters.push(if on { ['x', 'w', 'r'][at % 3] } else { '-' });
    }
    let bits = mode & 0o7777;
    let octal = if bits > 0o777 { format!("{bits:04o}") } else { format!("{bits:03o}") };
    format!("{letters}  {octal}")
}

/// The name `id` has in a file like `/etc/passwd`, else the number.
fn name_of(file: &str, id: u32) -> String {
    let found = file.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse() == Ok(id)).then(|| name.to_owned())
    });
    found.unwrap_or_else(|| id.to_string())
}

/// The one thing they all say, else that they differ.
fn shared(mut said: impl Iterator<Item = String>) -> String {
    let first = said.next().unwrap_or_default();
    if said.all(|one| one == first) { first } else { "Mixed".to_owned() }
}

fn kind_of(path: &Path, found: &Metadata) -> kind::Kind {
    let plain = match () {
        () if found.is_dir() => read::Kind::Folder,
        () if found.is_file() => read::Kind::File,
        // any of pipe, socket and device: they are all said to be special
        () => read::Kind::Pipe,
    };
    kind::Kind::of(plain, path.file_name().unwrap_or_default())
}

fn kind_word(path: &Path, found: &Metadata, types: &MimeDb) -> String {
    if found.is_symlink() {
        return match std::fs::metadata(path) {
            Ok(to) if to.is_dir() => "Link to a folder".to_owned(),
            Ok(_) => "Link to a file".to_owned(),
            Err(_) => "Broken link".to_owned(),
        };
    }
    match () {
        () if found.is_file() => {
            format!("{} ({})", kind_of(path, found).word(), types.of(path))
        }
        () => kind_of(path, found).word().to_owned(),
    }
}

/// Everything but the sizes, which are counted apart.
fn said(dirs: &desktop::Dirs, paths: &[PathBuf]) -> Vec<(&'static str, String)> {
    let types = MimeDb::load(dirs);
    let found: Vec<(&PathBuf, Metadata)> =
        paths.iter().filter_map(|p| Some((p, std::fs::symlink_metadata(p).ok()?))).collect();
    let Some((path, first)) = found.first() else {
        return vec![("Name", "It is gone".to_owned())];
    };
    let one = paths.len() == 1;
    let now = std::time::SystemTime::now();
    let name = |p: &Path| match p.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => p.display().to_string(),
    };
    let mut rows = vec![match one {
        true => ("Name", name(path)),
        false => ("Name", format!("{} items", found.len())),
    }];
    rows.push(("Kind", shared(found.iter().map(|(p, m)| kind_word(p, m, &types)))));
    if first.is_symlink()
        && one
        && let Ok(to) = std::fs::read_link(path)
    {
        let gone = if path.exists() { "" } else { "  (nothing there)" };
        rows.push(("Links to", format!("{}{gone}", to.display())));
    }
    let folder = |p: &Path| p.parent().map_or_else(String::new, |at| at.display().to_string());
    rows.push(("Where", shared(found.iter().map(|(p, _)| folder(p)))));
    if one {
        let dated = [
            ("Modified", first.modified()),
            ("Opened", first.accessed()),
            ("Created", first.created()),
        ];
        for (label, time) in dated {
            // not every filesystem keeps when a file was made
            if let Ok(time) = time {
                rows.push((label, format::full(time, now)));
            }
        }
    }
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    // a link's own rights mean nothing
    let real = || found.iter().filter(|(_, m)| !m.is_symlink()).map(|(_, m)| m);
    if real().next().is_some() {
        rows.push(("Rights", shared(real().map(|m| rights(m.mode())))));
    }
    rows.push(("Owner", shared(found.iter().map(|(_, m)| name_of(&users, m.uid())))));
    rows.push(("Group", shared(found.iter().map(|(_, m)| name_of(&groups, m.gid())))));
    if found.iter().all(|(p, _)| p.is_file()) {
        let apps = Apps::load(dirs);
        let program = |p: &Path| {
            let programs = apps.for_mime(&types, &types.of(p));
            programs.first().map_or_else(|| "No program".to_owned(), |app| app.name.clone())
        };
        rows.push(("Opens with", shared(found.iter().map(|(p, _)| program(p)))));
    }
    rows
}

/// Adds up `paths` and all inside the folders among them, without following links or going
/// onto another disk. A file with several names is counted once.
fn count(paths: &[PathBuf], stop: &AtomicBool, mut news: impl FnMut(Tally, bool)) {
    let mut total = Tally::default();
    let mut seen = HashSet::new();
    let mut last = Instant::now();
    let mut add = |total: &mut Tally, found: &Metadata| {
        if found.is_dir() {
            total.disk += found.blocks() * 512;
        } else if found.nlink() < 2 || seen.insert((found.dev(), found.ino())) {
            total.files += 1;
            total.bytes += found.len();
            total.disk += found.blocks() * 512;
        }
    };
    for path in paths {
        let Ok(top) = std::fs::symlink_metadata(path) else { continue };
        add(&mut total, &top);
        // one folder asked about is not among what it holds
        total.folders += u64::from(top.is_dir() && paths.len() > 1);
        let mut left = if top.is_dir() { vec![path.clone()] } else { Vec::new() };
        while let Some(folder) = left.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                total.closed += 1;
                continue;
            };
            for entry in entries {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(found) = entry.and_then(|e| Ok((e.path(), e.metadata()?))) else {
                    continue;
                };
                let (path, found) = found;
                if found.is_dir() {
                    total.folders += 1;
                    if found.dev() != top.dev() {
                        total.others += 1;
                        continue;
                    }
                    left.push(path);
                }
                add(&mut total, &found);
                if last.elapsed() >= NEWS {
                    last = Instant::now();
                    news(total, false);
                }
            }
        }
    }
    news(total, true);
}

impl Files {
    /// Shows what is marked, or `folder` itself where one is given.
    pub fn open_properties(&mut self, ui: &mut Ui<Self>, folder: Option<PathBuf>) {
        if self.only_looked_into(ui) {
            return;
        }
        let marked = folder.is_none();
        let paths = folder.map_or_else(|| self.listing().targets(), |folder| vec![folder]);
        if paths.is_empty() {
            return;
        }
        self.properties_opened += 1;
        let number = self.properties_opened;
        let stop = Arc::new(AtomicBool::new(false));
        self.properties = Some(Properties {
            paths: paths.clone(),
            marked,
            open: false,
            number,
            rows: Vec::new(),
            total: Tally::default(),
            counting: true,
            stop: stop.clone(),
        });

        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        std::thread::spawn(move || {
            sender.post(Msg::Properties(number, News::Said(said(&dirs, &paths))));
            count(&paths, &stop, |total, done| {
                sender.post(Msg::Properties(number, News::Counted(total, done)));
            });
        });
    }

    /// Opens the window on the rows that have arrived.
    fn show_properties(&mut self, ui: &mut Ui<Self>) {
        let Some(shown) = self.properties.as_mut().filter(|shown| !shown.open) else { return };
        shown.open = true;
        let title = match shown.paths.as_slice() {
            [one] => format!("Properties of “{}”", jobs::shown(one)),
            many => format!("Properties of {} items", many.len()),
        };
        let marked = shown.marked;
        let mut window = Modal::new(title).chip("Close");
        // both act on what is marked, and neither on what lies on a shelf
        if marked && self.tab().shelf.is_none() {
            window = window.chip("Permissions…").chip("Open with…");
        }
        window.fit_body = Some(Box::new(|cx: &View<'_, Files>| {
            let rows = cx.app.properties.as_ref().map(Properties::lines).unwrap_or_default();
            let labels = rows.iter().map(|(label, _)| width::of_text(label)).max().unwrap_or(0);
            let values = rows.iter().map(|(_, value)| width::of_text(value)).max().unwrap_or(0);
            Size::new(labels + 2 + values.min(WIDEST), rows.len() as i32)
        }));
        let window = ui.open(window);
        ui.add(window, Body);
        ui.on(window, move |event| match event {
            ModalEvent::Chip(chip) => Some(Msg::PropertiesDone(window, chip)),
            ModalEvent::Dismissed => Some(Msg::PropertiesGone),
            ModalEvent::Moved => None,
        });
    }

    pub fn properties_news(&mut self, ui: &mut Ui<Self>, number: u64, news: News) {
        let Some(shown) = self.properties.as_mut().filter(|shown| shown.number == number) else {
            return;
        };
        match news {
            News::Said(rows) => {
                shown.rows = rows;
                self.show_properties(ui);
            }
            News::Counted(total, done) => {
                shown.total = total;
                shown.counting = !done;
            }
        }
        ui.invalidate_all();
    }

    pub fn properties_done(
        &mut self,
        ui: &mut Ui<Self>,
        window: qxtui::core::Id<Modal<Self>>,
        chip: usize,
    ) {
        ui.close(window);
        let Some(shown) = self.properties.take() else { return };
        // the marks may have changed under a window that was left open
        if self.listing().targets() != shown.paths {
            return;
        }
        match chip {
            1 => self.open_permissions(ui),
            2 => self.open_with(ui, false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
