//! The places that are more than a folder: the trash and the recent files, which a tab shows as
//! rows like a folder's, and what the sidebar does with bookmarks, drives and network folders.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use qxtui::Point;
use qxtui::core::{ContextMenu, MenuItem, Ui};
use qxtui::widgets::{Modal, ModalEvent, Prompt, PromptEvent};

use super::commands::Do;
use super::inside;
use super::jobs::shown;
use super::sidebar::Role;
use super::{Files, Msg, format};
use crate::desktop::{bookmarks, drives, network, recent, runs, uri};
use crate::ops::{self, Trashed};
use crate::read::{Facts, Hit, Kind, Line, Look, Results, Sort};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfKind {
    Trash,
    Recent,
    /// The rows of an archive, at a path that goes on into it.
    Archive,
}

impl ShelfKind {
    pub fn name(self) -> &'static str {
        match self {
            ShelfKind::Trash => "Trash",
            ShelfKind::Recent => "Recent",
            ShelfKind::Archive => "Archive",
        }
    }
}

/// What a tab shows in place of its folder's rows.
pub struct Shelf {
    pub kind: ShelfKind,
    results: Results,
    /// What lies in the trash, by where it lies.
    trashed: HashMap<PathBuf, Trashed>,
    /// The address each recent file has in the list.
    recent: HashMap<PathBuf, String>,
    /// Tells the news of the latest reading from that of an earlier one.
    serial: u64,
    pub loaded: bool,
    /// What an archive calls each of its rows.
    members: HashMap<PathBuf, PathBuf>,
    /// Why it could not be read.
    pub failed: Option<String>,
}

impl Shelf {
    pub fn members(&self) -> &HashMap<PathBuf, PathBuf> {
        &self.members
    }
}

/// A shelf as read from the disk.
#[derive(Default)]
pub struct Loaded {
    pub hits: Vec<Hit>,
    trashed: Vec<Trashed>,
    recent: Vec<(PathBuf, String)>,
    pub members: HashMap<PathBuf, PathBuf>,
    pub failed: Option<String>,
}

/// Something the sidebar or a shelf is asked to do, or has news of.
pub enum Act {
    Loaded(u64, Loaded),
    Open(PathBuf),
    OpenTab(PathBuf),
    OpenWindow(PathBuf),
    PutBack,
    AskEmpty,
    Purge(qxtui::core::Id<Modal<Files>>, Vec<Trashed>),
    Forget,
    ClearRecent,
    Mark(PathBuf),
    Unmark(String),
    AskMarkName(String, String),
    MarkNamed(String, String),
    MoveMark(String, isize),
    Mount(PathBuf),
    Unlock(PathBuf, String),
    Unmount(PathBuf),
    Eject(PathBuf, String),
    /// The drives as they are after something was done to one.
    Drives(Vec<drives::Volume>),
    AskAddress,
    Connect(String),
    Question(network::Question, mpsc::Sender<Option<String>>),
    Answer(qxtui::core::Id<Modal<Files>>, mpsc::Sender<Option<String>>, Option<String>),
    Disconnect(PathBuf),
    Shares(Vec<network::Share>),
    /// Something happened to the disks.
    DrivesChanged,
}

fn act(act: Act) -> Msg {
    Msg::Side(act)
}

fn item(label: &str, msg: Act) -> MenuItem<Msg> {
    MenuItem::new(label, act(msg))
}

/// The ways to open the folder at `path`, for a menu.
pub(super) fn open_here(path: &Path) -> Vec<MenuItem<Msg>> {
    vec![
        item("Open", Act::Open(path.to_owned())),
        item("Open in new tab", Act::OpenTab(path.to_owned())),
        item("Open in new window", Act::OpenWindow(path.to_owned())),
    ]
}

fn hit(path: PathBuf, said: String) -> Option<Hit> {
    let own = path.symlink_metadata().ok()?;
    let link = own.is_symlink();
    let found = if link { path.metadata().ok() } else { Some(own) };
    let kind = match &found {
        None => Kind::Broken,
        Some(found) if found.is_dir() => Kind::Folder,
        Some(_) => Kind::File,
    };
    let nanos = |secs: i64, nanos: i64| secs.saturating_mul(1_000_000_000).saturating_add(nanos);
    let facts = found.map(|m| Facts {
        size: m.len(),
        modified: nanos(m.mtime(), m.mtime_nsec()),
        accessed: nanos(m.atime(), m.atime_nsec()),
        created: None,
        mode: (m.mode() & 0o7777) as u16,
        uid: m.uid(),
        gid: m.gid(),
        links: u32::try_from(m.nlink()).unwrap_or(u32::MAX),
        inode: m.ino(),
    });
    // line 0: words about the file, not a line of it
    let lines = [Line { number: 0, text: said, spots: Vec::new() }].into();
    Some(Hit { path: path.into(), kind, link, facts, spots: Vec::new(), lines, line_count: 1 })
}

/// `path` as said to a reader, the home folder as `~`.
fn said(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(below) if below.as_os_str().is_empty() => "~".to_owned(),
        Ok(below) => format!("~/{}", below.display()),
        Err(_) => path.display().to_string(),
    }
}

fn read_trash(dirs: &ops::Dirs, home: &Path) -> Loaded {
    let mut loaded = Loaded::default();
    for item in ops::trash_list(dirs) {
        let from = item.original.parent().map(|at| said(at, home)).unwrap_or_default();
        let when = item.deleted.get(..16).unwrap_or(&item.deleted).replace('T', " ");
        let mut words = format!("from {from} · deleted {when}");
        // two of one name lie in the trash under names that tell them apart
        if item.original.file_name() != item.file.file_name() {
            words = format!("was “{}” · {words}", shown(&item.original));
        }
        if let Some(found) = hit(item.file.clone(), words) {
            loaded.hits.push(found);
            loaded.trashed.push(item);
        }
    }
    loaded
}

fn read_recent(dirs: &crate::desktop::Dirs) -> Loaded {
    let mut loaded = Loaded::default();
    let mut had = HashSet::new();
    for entry in recent::load(dirs).unwrap_or_default() {
        let Some(path) = entry.path else { continue };
        if !had.insert(path.clone()) {
            continue;
        }
        let at = path.parent().map(|at| said(at, &dirs.home)).unwrap_or_default();
        let when = format::date(entry.when, SystemTime::now());
        // what is gone since is left out, and stays in the list for other programs
        if let Some(found) = hit(path.clone(), format!("in {at} · {when}")) {
            loaded.hits.push(found);
            loaded.recent.push((path, entry.uri));
        }
    }
    loaded
}

impl Files {
    fn trash_folder(&self) -> PathBuf {
        self.env.trash_folder()
    }

    pub(super) fn recent_file(&self) -> PathBuf {
        self.env.recent_file()
    }

    /// Which shelf a tab at `path` shows.
    pub(super) fn shelf_at(&self, path: &Path) -> Option<ShelfKind> {
        if path == self.trash_folder() {
            Some(ShelfKind::Trash)
        } else if path == self.recent_file() {
            Some(ShelfKind::Recent)
        } else {
            inside::split(path).map(|_| ShelfKind::Archive)
        }
    }

    pub(super) fn shelf_kind(&self) -> Option<ShelfKind> {
        self.tab().shelf.as_ref().map(|shelf| shelf.kind)
    }

    /// An empty shelf for a tab that goes to `path`, if it is one.
    pub(super) fn new_shelf(&self, path: &Path) -> Option<Shelf> {
        Some(Shelf {
            kind: self.shelf_at(path)?,
            results: Results::new(path),
            trashed: HashMap::new(),
            recent: HashMap::new(),
            serial: 0,
            loaded: false,
            members: HashMap::new(),
            failed: None,
        })
    }

    /// Reads what the tab at `at` has on its shelf, anew.
    pub(super) fn load_shelf(&mut self, ui: &Ui<Self>, at: usize) {
        if self.tabs[at].shelf.is_none() {
            return;
        }
        self.searches += 1;
        let serial = self.searches;
        let dirs = self.trash_dirs();
        let desktop = self.env.desktop.clone();
        let Some(shelf) = &mut self.tabs[at].shelf else { return };
        shelf.serial = serial;
        let (kind, sender) = (shelf.kind, ui.sender());
        let path = self.tabs[at].folder.path().to_owned();
        let listed = self.listed.clone();
        let key = inside::split(&path).and_then(|(archive, _)| self.keys.get(archive)).cloned();
        std::thread::spawn(move || {
            let loaded = match kind {
                ShelfKind::Trash => read_trash(&dirs, &desktop.home),
                ShelfKind::Recent => read_recent(&desktop),
                ShelfKind::Archive => inside::read(&path, &listed, key.as_deref()),
            };
            sender.post(act(Act::Loaded(serial, loaded)));
        });
    }

    pub(super) fn load_shelves(&mut self, ui: &Ui<Self>) {
        self.each_half(|app, at| app.load_shelf(ui, at));
    }

    /// The trash of home and those of the drives mounted now.
    fn trash_dirs(&self) -> ops::Dirs {
        let mut dirs = self.env.ops.clone();
        let mounted = self.drives.iter().filter_map(|(volume, _)| volume.mounted.clone());
        for at in mounted.filter(|at| at != Path::new("/")) {
            if !dirs.mounts.contains(&at) {
                dirs.mounts.push(at);
            }
        }
        dirs
    }

    fn loaded(&mut self, ui: &mut Ui<Self>, serial: u64, loaded: Loaded) {
        let mut loaded = Some(loaded);
        let mut sealed = None;
        self.each_half(|app, at| {
            let tab = &mut app.tabs[at];
            let Some(shelf) = &mut tab.shelf else { return };
            if shelf.serial != serial {
                return;
            }
            let Some(loaded) = loaded.take() else { return };
            shelf.results.take(&loaded.hits, true);
            shelf.trashed = loaded.trashed.into_iter().map(|t| (t.file.clone(), t)).collect();
            shelf.recent = loaded.recent.into_iter().collect();
            shelf.members = loaded.members;
            let locked = loaded.failed.as_deref().is_some_and(super::jobs::is_locked);
            if locked && let Some((archive, _)) = inside::split(tab.folder.path()) {
                // asked once, and again after a word that did not open it
                let wrong = app.keys.remove(archive).is_some();
                if wrong || shelf.failed.is_none() {
                    sealed = Some((archive.to_owned(), wrong));
                }
            }
            shelf.failed = loaded.failed;
            shelf.loaded = true;
            tab.listing.update(shelf.results.shown(&tab.listing.look));
        });
        if let Some((archive, wrong)) = sealed {
            self.ask_names(ui, archive, wrong);
        }
    }

    /// The rows of the current shelf again, in the order now asked for.
    pub(super) fn show_shelf(&mut self) {
        let tab = self.tab_mut();
        if let Some(shelf) = &tab.shelf {
            tab.listing.update(shelf.results.shown(&tab.listing.look));
        }
    }

    /// How a shelf is looked at: as a list, in the order it was read, newest first.
    pub(super) fn shelf_look(look: Look) -> Look {
        Look { sort: Sort::Found, descending: false, filter: String::new(), ..look }
    }

    /// What is chosen in the trash.
    fn chosen_trash(&self) -> Vec<Trashed> {
        let Some(shelf) = &self.tab().shelf else { return Vec::new() };
        let targets = self.listing().targets();
        targets.iter().filter_map(|path| shelf.trashed.get(path).cloned()).collect()
    }

    pub(super) fn ask_purge(&mut self, ui: &mut Ui<Self>, items: Vec<Trashed>, all: bool) {
        let what = match items.as_slice() {
            [] => return,
            [one] => format!("“{}”", shown(&one.original)),
            many if all => format!("all {} items in the trash", many.len()),
            many => format!("{} items", many.len()),
        };
        let modal = ui.open(
            Modal::new(format!("Delete {what} for good?"))
                .line("This cannot be undone.")
                .chip("Keep")
                .chip("Delete"),
        );
        let mut items = Some(items);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(1) => items.take().map(|items| act(Act::Purge(modal, items))),
            ModalEvent::Chip(_) => Some(Msg::Close(modal)),
            _ => None,
        });
    }

    /// Delete, on a shelf: from the trash for good, or from the list of recent files.
    pub(super) fn shelf_delete(&mut self, ui: &mut Ui<Self>) {
        match self.shelf_kind() {
            Some(ShelfKind::Trash) => {
                let items = self.chosen_trash();
                self.ask_purge(ui, items, false);
            }
            Some(ShelfKind::Recent) => self.forget(ui),
            Some(ShelfKind::Archive) => {
                self.only_looked_into(ui);
            }
            None => {}
        }
    }

    fn forget(&mut self, ui: &mut Ui<Self>) {
        let Some(shelf) = &self.tab().shelf else { return };
        for path in self.listing().targets() {
            if let Some(address) = shelf.recent.get(&path)
                && let Err(error) = recent::remove(&self.env.desktop, address)
            {
                ui.toast(format!("Still in the list: {error}"));
            }
        }
        self.listing_mut().clear();
        self.load_shelves(ui);
    }

    /// The menu of a row on a shelf, or of the blank beside them.
    pub(super) fn shelf_menu(
        &mut self,
        ui: &mut Ui<Self>,
        at: Point,
        on_row: bool,
        runs: Option<runs::Found>,
    ) {
        let Some(shelf) = &self.tab().shelf else { return };
        let hint = self.key_hints(ui);
        let hinted = |label: &str, what: Option<Do>, msg: Msg| {
            let mut item = MenuItem::new(label, msg);
            item.hint = what.and_then(&hint);
            item
        };
        let mut items = Vec::new();
        match (shelf.kind, on_row) {
            (ShelfKind::Trash, true) => items.extend([
                item("Put back", Act::PutBack),
                hinted("Open", Some(Do::Open), Msg::Enter),
                MenuItem::separator(),
                hinted("Copy", Some(Do::Copy), Msg::Copy),
                hinted("Delete for good", Some(Do::Trash), Msg::Trash),
                hinted("Properties…", Some(Do::Properties), Msg::AskProperties(None)),
            ]),
            (ShelfKind::Recent, true) => items.extend([
                hinted("Open", Some(Do::Open), Msg::Enter),
                hinted("Open with…", None, Msg::OpenWith(false)),
                hinted("Open its folder", Some(Do::Reveal), Msg::Reveal),
                MenuItem::separator(),
                hinted("Copy", Some(Do::Copy), Msg::Copy),
                hinted("Copy path", Some(Do::CopyPath), Msg::CopyPath),
                hinted("Remove from this list", Some(Do::Trash), Msg::Trash),
                hinted("Properties…", Some(Do::Properties), Msg::AskProperties(None)),
            ]),
            (ShelfKind::Archive, true) => items.extend([
                hinted("Open", Some(Do::Open), Msg::Enter),
                MenuItem::separator(),
                hinted("Copy", Some(Do::Copy), Msg::Copy),
                hinted("Copy path", Some(Do::CopyPath), Msg::CopyPath),
            ]),
            (ShelfKind::Archive, false) => {}
            (ShelfKind::Trash, false) => {
                let mut empty = item("Empty the trash", Act::AskEmpty);
                empty.enabled = !shelf.trashed.is_empty();
                items.push(empty);
            }
            (ShelfKind::Recent, false) => {
                let mut clear = item("Clear this list", Act::ClearRecent);
                clear.enabled = !shelf.recent.is_empty();
                items.push(clear);
            }
        }
        // only the recent ones are looked into
        for (at, (said, msg)) in self.run_items(runs).into_iter().enumerate() {
            items.insert(1 + at, MenuItem::new(said, msg));
        }
        if !on_row {
            let shown = self.tab().folder.path().to_owned();
            items.extend([
                hinted("New window", Some(Do::NewWindow), Msg::NewWindow(vec![shown])),
                hinted("Back", Some(Do::Back), Msg::Back),
                hinted("Commands…", Some(Do::Commands), Msg::Commands(false)),
                hinted("Settings…", Some(Do::Settings), Msg::OpenSettings),
            ]);
        }
        ui.open(ContextMenu::new(items, at));
    }

    /// What a right click on a place offers.
    pub(super) fn place_menu(&self, path: &Path, role: &Role) -> Vec<MenuItem<Msg>> {
        let open = || open_here(path);
        let mut items = Vec::new();
        match role {
            Role::Folder => items = open(),
            Role::Trash => {
                items = open();
                items.extend([MenuItem::separator(), item("Empty the trash", Act::AskEmpty)]);
            }
            Role::Recent => {
                items = open();
                items.extend([MenuItem::separator(), item("Clear this list", Act::ClearRecent)]);
            }
            Role::Mark(uri) => {
                items = open();
                let marks = &self.marks;
                let at = marks.iter().position(|mark| mark.uri == *uri);
                let label = at.and_then(|at| marks[at].label.clone());
                let name = label.unwrap_or_else(|| {
                    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
                });
                let mut up = item("Move up", Act::MoveMark(uri.clone(), -1));
                up.enabled = at.is_some_and(|at| at > 0);
                let mut down = item("Move down", Act::MoveMark(uri.clone(), 1));
                down.enabled = at.is_some_and(|at| at + 1 < marks.len());
                items.extend([
                    MenuItem::separator(),
                    item("Rename…", Act::AskMarkName(uri.clone(), name)),
                    up,
                    down,
                    item("Remove from the sidebar", Act::Unmark(uri.clone())),
                ]);
            }
            Role::Drive(volume) => {
                let device = volume.device.clone();
                if volume.mounted.is_some() {
                    items = open();
                    if path != Path::new("/") {
                        items.push(MenuItem::separator());
                        items.push(item("Unmount", Act::Unmount(device)));
                    }
                } else {
                    items.push(item("Mount", Act::Mount(device)));
                }
                if volume.kind != drives::DriveKind::Internal {
                    let eject = Act::Eject(volume.disk.clone(), volume.name.clone());
                    items.push(item("Eject", eject));
                }
            }
            Role::Share => {
                items = open();
                items.extend([
                    MenuItem::separator(),
                    item("Add to the sidebar", Act::Mark(path.to_owned())),
                    item("Disconnect", Act::Disconnect(path.to_owned())),
                ]);
            }
            Role::Connect => items.push(item("Connect to server…", Act::AskAddress)),
        }
        items
    }

    pub(super) fn side(&mut self, ui: &mut Ui<Self>, msg: Act) {
        match msg {
            Act::Loaded(serial, loaded) => self.loaded(ui, serial, loaded),
            Act::Open(path) => self.open(ui, path),
            Act::OpenTab(path) => self.new_tab(ui, path),
            Act::OpenWindow(path) => self.new_windows(ui, vec![path]),
            Act::PutBack => {
                let items = self.chosen_trash();
                if !items.is_empty() {
                    self.listing_mut().clear();
                    self.start(ui, ops::Op::Restore(items));
                }
            }
            Act::AskEmpty => {
                let items = ops::trash_list(&self.trash_dirs());
                if items.is_empty() {
                    ui.toast("The trash is empty");
                }
                self.ask_purge(ui, items, true);
            }
            Act::Purge(modal, items) => {
                ui.close(modal);
                self.listing_mut().clear();
                self.start(ui, ops::Op::Purge(items));
            }
            Act::Forget => self.forget(ui),
            Act::ClearRecent => {
                if let Err(error) = recent::clear(&self.env.desktop) {
                    ui.toast(format!("The list stays: {error}"));
                }
                self.load_shelves(ui);
            }
            Act::Mark(path) => self.mark(ui, &path),
            Act::Unmark(address) => {
                self.edit_marks(ui, |marks| marks.retain(|mark| mark.uri != address));
            }
            Act::AskMarkName(address, name) => {
                // emptied, it takes the given name away: the folder's own stands there then
                let own = uri::to_path(&address);
                let own = own.as_deref().and_then(Path::file_name).unwrap_or_default();
                let prompt = Prompt::new("Name in the sidebar", own.to_string_lossy());
                let prompt = ui.open(prompt.text(&name).may_be_empty());
                ui.on(prompt, move |event| match event {
                    PromptEvent::Submitted(name) => {
                        Some(act(Act::MarkNamed(address.clone(), name.clone())))
                    }
                    _ => None,
                });
            }
            Act::MarkNamed(address, name) => self.edit_marks(ui, |marks| {
                for mark in marks.iter_mut().filter(|mark| mark.uri == address) {
                    // no name at all shows the folder's own
                    let name = name.trim();
                    mark.label = (!name.is_empty()).then(|| name.to_owned());
                }
            }),
            Act::MoveMark(address, by) => self.edit_marks(ui, |marks| {
                let Some(at) = marks.iter().position(|mark| mark.uri == address) else { return };
                let to = at.saturating_add_signed(by).min(marks.len() - 1);
                let mark = marks.remove(at);
                marks.insert(to, mark);
            }),
            Act::Mount(device) => self.mount(ui, device),
            Act::Unlock(device, word) => self.unlock_drive(ui, device, word),
            Act::Unmount(device) => self.unmount(ui, device),
            Act::Eject(disk, name) => self.eject(ui, disk, name),
            Act::Drives(volumes) => self.drives_are(ui, volumes),
            Act::AskAddress => {
                let prompt = ui.open(Prompt::new("Connect to server", "sftp://host or smb://host"));
                ui.on(prompt, |event| match event {
                    PromptEvent::Submitted(address) => {
                        Some(act(Act::Connect(address.trim().to_owned())))
                    }
                    _ => None,
                });
            }
            Act::Connect(address) => self.connect(ui, address),
            Act::Question(question, reply) => ask(ui, &question, reply),
            Act::Answer(modal, reply, answer) => {
                ui.close(modal);
                // nobody waits any more where the connection was given up
                let _ = reply.send(answer);
            }
            Act::Disconnect(path) => self.disconnect(ui, path),
            Act::DrivesChanged => self.load_drives(ui),
            Act::Shares(shares) => {
                self.shares = shares;
                self.arrange_places();
            }
        }
    }

    /// Adds the folder at `path` to the sidebar.
    pub(super) fn mark(&mut self, ui: &mut Ui<Self>, path: &Path) {
        if self.marks.iter().any(|mark| mark.path().as_deref() == Some(path)) {
            ui.toast("It is in the sidebar already");
            return;
        }
        let mark = bookmarks::Bookmark { uri: uri::from_path(path), label: None };
        self.edit_marks(ui, |marks| marks.push(mark));
    }

    /// Keeps `folders` in the sidebar ahead of the bookmark `before`, or last; those that
    /// are in it already move there.
    pub(super) fn mark_at(&mut self, ui: &mut Ui<Self>, folders: &[PathBuf], before: Option<&str>) {
        let kept = |path: &PathBuf| {
            let held = self.marks.iter().find(|mark| mark.path().as_ref() == Some(path));
            held.map_or_else(|| uri::from_path(path), |mark| mark.uri.clone())
        };
        let addresses: Vec<String> = folders.iter().map(kept).collect();
        self.move_marks(ui, &addresses, before);
    }

    pub(super) fn move_marks(
        &mut self,
        ui: &mut Ui<Self>,
        addresses: &[String],
        before: Option<&str>,
    ) {
        self.edit_marks(ui, |marks| place_marks(marks, addresses, before));
    }

    fn edit_marks(
        &mut self,
        ui: &mut Ui<Self>,
        change: impl FnOnce(&mut Vec<bookmarks::Bookmark>),
    ) {
        match bookmarks::edit(&self.env.desktop, change) {
            Ok(marks) => {
                self.marks = marks;
                self.arrange_places();
            }
            Err(error) => ui.toast(format!("The sidebar is as it was: {error}")),
        }
    }

    /// Asks for the drives and the network folders: as long as the slowest of them takes.
    pub(super) fn load_drives(&self, ui: &Ui<Self>) {
        let tools = drives::Tools::find(&self.env.desktop);
        let (gvfs, sender) = (self.env.runtime.join("gvfs"), ui.sender());
        std::thread::spawn(move || {
            sender.post(act(Act::Shares(network::shares(&gvfs))));
            if let Ok(volumes) = drives::list(&tools) {
                sender.post(act(Act::Drives(volumes)));
            }
        });
    }

    pub(super) fn watch_drives(&self, ui: &Ui<Self>) -> Option<Child> {
        let tools = drives::Tools::find(&self.env.desktop);
        let sender = ui.sender();
        let quiet = Duration::from_millis(300);
        drives::watch(&tools, quiet, move || sender.post(act(Act::DrivesChanged)))
    }

    fn drives_are(&mut self, ui: &Ui<Self>, volumes: Vec<drives::Volume>) {
        let before = std::mem::take(&mut self.drives);
        for volume in volumes {
            let known = before.iter().find(|(old, _)| old.mounted == volume.mounted);
            let usage = known.and_then(|(_, usage)| *usage);
            self.drives.push((volume, usage));
        }
        self.weigh_drives(ui);
        self.arrange_places();
    }

    /// Asks each mounted drive how full it is.
    pub(super) fn weigh_drives(&self, ui: &Ui<Self>) {
        // each on its own: one that does not answer must not hold the others
        for at in self.drives.iter().filter_map(|(volume, _)| volume.mounted.clone()) {
            let sender = ui.sender();
            std::thread::spawn(move || {
                if let Ok(usage) = drives::usage(&at) {
                    sender.post(Msg::Usage(at, usage));
                }
            });
        }
    }

    /// Does `work` to a drive off the frame thread, says what came of it, and lists them again.
    fn drive_work(
        &self,
        ui: &Ui<Self>,
        work: impl FnOnce(&drives::Tools) -> Option<Msg> + Send + 'static,
    ) {
        let tools = drives::Tools::find(&self.env.desktop);
        let sender = ui.sender();
        std::thread::spawn(move || {
            let said = work(&tools);
            if let Ok(volumes) = drives::list(&tools) {
                sender.post(act(Act::Drives(volumes)));
            }
            if let Some(said) = said {
                sender.post(said);
            }
        });
    }

    /// Mounts the drive and goes there; a locked one is asked its passphrase first.
    pub(super) fn mount(&mut self, ui: &mut Ui<Self>, device: PathBuf) {
        let volume = self.drives.iter().find(|(volume, _)| volume.device == device);
        let Some((volume, _)) = volume else { return };
        if volume.locked {
            let title = format!("Passphrase of “{}”", volume.name);
            let prompt = ui.open(Prompt::new(title, "passphrase").secret());
            ui.on(prompt, move |event| match event {
                PromptEvent::Submitted(word) => {
                    Some(act(Act::Unlock(device.clone(), word.clone())))
                }
                _ => None,
            });
            return;
        }
        self.drive_work(ui, move |tools| {
            Some(match drives::mount(tools, &device) {
                Ok(at) => act(Act::Open(at)),
                Err(error) => Msg::Say(format!("Not mounted: {error}")),
            })
        });
    }

    fn unlock_drive(&mut self, ui: &mut Ui<Self>, device: PathBuf, word: String) {
        self.drive_work(ui, move |tools| {
            let opened = drives::unlock(tools, &device, word.as_bytes()).and_then(|()| {
                let inside = drives::list(tools)?
                    .into_iter()
                    .find(|volume| volume.lock.as_ref() == Some(&device));
                inside.map(|volume| drives::mount(tools, &volume.device)).transpose()
            });
            match opened {
                Ok(at) => at.map(|at| act(Act::Open(at))),
                Err(error) => Some(Msg::Say(format!("Not opened: {error}"))),
            }
        });
    }

    /// Takes the tabs out of what is to be unmounted: they would keep it busy.
    fn leave_mounts(&mut self, ui: &mut Ui<Self>, mounts: &[PathBuf]) {
        let home = self.home().to_owned();
        self.each_half(|app, at| {
            let path = app.tabs[at].folder.path();
            if mounts.iter().any(|mount| path.starts_with(mount)) {
                app.drop_usage(ui, at);
                app.reread(ui, at, home.clone());
            }
        });
    }

    fn mounts_of(&self, chosen: impl Fn(&drives::Volume) -> bool) -> Vec<PathBuf> {
        let volumes = self.drives.iter().map(|(volume, _)| volume).filter(|v| chosen(v));
        volumes.filter_map(|v| v.mounted.clone()).filter(|at| at != Path::new("/")).collect()
    }

    fn unmount(&mut self, ui: &mut Ui<Self>, device: PathBuf) {
        let mounts = self.mounts_of(|volume| volume.device == device);
        let name = self.drives.iter().find(|(v, _)| v.device == device);
        let name = name.map(|(v, _)| v.name.clone()).unwrap_or_default();
        self.leave_mounts(ui, &mounts);
        self.drive_work(ui, move |tools| {
            Some(Msg::Say(match drives::unmount(tools, &device) {
                Ok(()) => format!("“{name}” is unmounted"),
                Err(error) => refused(&name, &error, &mounts),
            }))
        });
    }

    fn eject(&mut self, ui: &mut Ui<Self>, disk: PathBuf, name: String) {
        let mounts = self.mounts_of(|volume| volume.disk == disk);
        self.leave_mounts(ui, &mounts);
        self.drive_work(ui, move |tools| {
            Some(Msg::Say(match drives::eject(tools, &disk) {
                Ok(()) => format!("“{name}” can be taken out now"),
                Err(error) => refused(&name, &error, &mounts),
            }))
        });
    }

    fn connect(&mut self, ui: &mut Ui<Self>, address: String) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        let gvfs = self.env.runtime.join("gvfs");
        ui.toast(format!("Connecting to {address}"));
        std::thread::spawn(move || {
            let asked = sender.clone();
            let ask = move |question| {
                let (reply, answer) = mpsc::channel();
                asked.post(act(Act::Question(question, reply)));
                answer.recv().ok().flatten()
            };
            let found = network::connect(&dirs, &address, ask, &AtomicBool::new(false));
            sender.post(act(Act::Shares(network::shares(&gvfs))));
            match found {
                Ok(at) => sender.post(act(Act::Open(at))),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => sender.post(Msg::Say(format!("Not connected: {error}"))),
            }
        });
    }

    fn disconnect(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.leave_mounts(ui, std::slice::from_ref(&path));
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        let gvfs = self.env.runtime.join("gvfs");
        std::thread::spawn(move || {
            if let Err(error) = network::disconnect(&dirs, &path) {
                sender.post(Msg::Say(format!("Still connected: {error}")));
            }
            sender.post(act(Act::Shares(network::shares(&gvfs))));
        });
    }
}

/// Why a drive stays, with who is on it where that is the reason.
fn refused(name: &str, error: &drives::DriveError, mounts: &[PathBuf]) -> String {
    if matches!(error, drives::DriveError::Busy) {
        let users = drives::users(Path::new("/proc"), mounts);
        if !users.is_empty() {
            return format!("“{name}” is still used by {}", users.join(", "));
        }
    }
    format!("“{name}” stays: {error}")
}

/// Puts a question of the network to the user; the answer goes back through `reply`, `None`
/// where they give up.
fn ask(ui: &mut Ui<Files>, question: &network::Question, reply: mpsc::Sender<Option<String>>) {
    // choices come as lines of `[1] Log In Anyway`, to be answered with their number
    let choices: Vec<(String, String)> = question
        .text
        .lines()
        .filter_map(|line| line.strip_prefix('[')?.split_once("] "))
        .map(|(number, label)| (number.to_owned(), label.to_owned()))
        .collect();
    let words = question.text.lines().filter(|line| !line.starts_with('['));
    let words: Vec<&str> = words.collect();
    let title = words.last().map_or("", |line| line.trim_end_matches(':')).to_owned();
    if choices.is_empty() {
        let prompt = Prompt::new(title, "");
        let prompt = ui.open(if question.secret { prompt.secret() } else { prompt });
        ui.on(prompt, move |event| {
            match event {
                PromptEvent::Submitted(word) => drop(reply.send(Some(word.clone()))),
                PromptEvent::Cancelled => drop(reply.send(None)),
                PromptEvent::Changed(_) => {}
            }
            None
        });
        return;
    }
    let mut modal = Modal::new("Connect to server?");
    for line in &words[..words.len().saturating_sub(1)] {
        modal = modal.line((*line).to_owned());
    }
    for (_, label) in &choices {
        modal = modal.chip(label.clone());
    }
    let modal = ui.open(modal);
    ui.on(modal, move |event| match event {
        ModalEvent::Chip(chip) => {
            let answer = choices.get(chip).map(|(number, _)| number.clone());
            Some(act(Act::Answer(modal, reply.clone(), answer)))
        }
        ModalEvent::Dismissed => Some(act(Act::Answer(modal, reply.clone(), None))),
        ModalEvent::Moved => None,
    });
}

/// Puts the bookmarks of `addresses`, new ones among them, ahead of `before`.
fn place_marks(marks: &mut Vec<bookmarks::Bookmark>, addresses: &[String], before: Option<&str>) {
    let at = before.and_then(|before| marks.iter().position(|mark| mark.uri == before));
    let at = at.unwrap_or(marks.len());
    let at = at - marks[..at].iter().filter(|mark| addresses.contains(&mark.uri)).count();
    let taken: Vec<_> = addresses
        .iter()
        .map(|address| {
            let held = marks.iter().find(|mark| mark.uri == *address).cloned();
            held.unwrap_or_else(|| bookmarks::Bookmark { uri: address.clone(), label: None })
        })
        .collect();
    marks.retain(|mark| !addresses.contains(&mark.uri));
    marks.splice(at..at, taken);
}

#[cfg(test)]
mod tests;
