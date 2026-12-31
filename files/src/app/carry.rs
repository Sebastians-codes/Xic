//! Dragging what is chosen from one place of the window onto another.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qxtui::Point;
use qxtui::core::{ContextMenu, Drag, DragData, DragLook, DropEffect, MenuItem, Offer, Ui};
use qxtui::terminal::MouseEvent;

use super::model::Take;
use super::start::in_time;
use super::{Files, Msg, peek};
use crate::ops::{Op, in_drive_trash};
use crate::read::State;
use crate::settings::Drag as Rule;

/// What a files window marks its drags with, before the disks their files lie on: another
/// files window knows them by it, and moves them as it would its own.
const MARK: &str = "files.";

/// How often the bottom line looks whether a drag from another window is still here.
const LOOK: Duration = Duration::from_millis(100);

/// How long a drag rests on a folder before it is opened.
const REST: Duration = Duration::from_millis(700);

/// What a drag inside the window carries.
pub struct Carried {
    pub paths: Vec<PathBuf>,
    /// Some of them are folders: they are not all "files" then.
    folders: bool,
    all_folders: bool,
    /// The mount table as the drag began. The kernel answers it at once, where a question
    /// to a disk could hang.
    mounts: Vec<u8>,
    /// Out of an archive: it and what it calls them. They are unpacked, whatever the drop says.
    unpacked: Option<(PathBuf, Vec<PathBuf>)>,
}

impl Carried {
    /// The files another program can be given. An archive's entries are none until they
    /// are unpacked, so they stay in this window.
    fn leaving(&self) -> Option<Vec<PathBuf>> {
        self.unpacked.is_none().then(|| self.paths.clone())
    }

    /// As it would be with `folder` on a disk of its own.
    #[cfg(test)]
    pub fn across(&self, folder: &Path) -> Self {
        let mounts = format!("1 0 8:1 / / rw\n2 1 8:2 / {} rw\n", folder.display()).into_bytes();
        Self { paths: self.paths.clone(), unpacked: self.unpacked.clone(), mounts, ..*self }
    }

    /// All of them, where each is a folder of the disk: what can be kept in the sidebar.
    pub fn only_folders(&self) -> Option<&[PathBuf]> {
        (self.all_folders && self.unpacked.is_none()).then_some(&self.paths)
    }

    /// Those of them that a drop into `into` would do something with.
    fn sources(&self, into: &Path) -> Vec<PathBuf> {
        let moves = |path: &&PathBuf| path.parent() != Some(into) && !into.starts_with(path);
        self.paths.iter().filter(moves).cloned().collect()
    }

    /// Whether `into` is one of them or lies in one.
    pub(super) fn holds(&self, into: &Path) -> bool {
        self.paths.iter().any(|path| into.starts_with(path))
    }
}

/// A device as a drag's mark can write it.
fn disk_name(device: &[u8]) -> String {
    String::from_utf8_lossy(device).replace(':', "-")
}

/// The device of what is mounted over `path`, by a `mountinfo` table.
fn disk_of<'a>(mountinfo: &'a [u8], path: &Path) -> Option<&'a [u8]> {
    let mut held: Option<(usize, &[u8])> = None;
    for line in mountinfo.split(|&b| b == b'\n') {
        let mut parts = line.split(|&b| b == b' ').skip(2);
        let (Some(device), Some(at)) = (parts.next(), parts.nth(1)) else { continue };
        let at = peek::unescaped(at);
        let at = Path::new(OsStr::from_bytes(&at));
        let deep = at.components().count();
        // of two on one place the later covers the earlier
        if path.starts_with(at) && held.is_none_or(|(held, _)| deep >= held) {
            held = Some((deep, device));
        }
    }
    held.map(|(_, device)| device)
}

/// What letting go does with what is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Move,
    Copy,
    /// Where it was let go, a menu asks which of the two.
    Ask,
}

fn verb(how: How) -> &'static str {
    match how {
        How::Move => "Move",
        How::Copy => "Copy",
        How::Ask => "Move or copy",
    }
}

/// Where a drop would go, as the widget under the pointer last said.
#[derive(Clone, PartialEq)]
pub struct Spot {
    pub into: PathBuf,
    /// Resting here opens it, in the half of this side; `None`: the half in use.
    pub opens: Option<Option<bool>>,
    /// It would be kept in the sidebar, and nothing moved.
    pub marks: bool,
}

/// A press that may become a drag, or a click.
pub struct Press {
    /// The entry it is on, and the row that had it.
    path: PathBuf,
    at: usize,
    from: (i32, i32),
    /// What was held back until it is clear that nothing is dragged: a press on what is
    /// picked must not unpick the rest, which is to be carried along.
    held_back: Option<Take>,
    opens: bool,
    /// Where the entry is in a column beside the folder in use: whether it is a folder.
    beside: Option<bool>,
    /// What showed when the button went down.
    on: Showing,
}

/// The tab, its folder and whether a search's results stand in its place.
type Showing = (usize, PathBuf, bool);

impl Press {
    /// The press changes nothing until it turns out to be a click.
    pub fn holds_back(&self) -> bool {
        self.held_back.is_some()
    }
}

impl Files {
    /// A held press is about what showed then: once that is left, by a key or a side button,
    /// nothing comes of it.
    fn showing(&self) -> Showing {
        let tab = self.tab();
        (self.current, tab.folder.path().to_owned(), tab.find.is_some())
    }

    fn path_at(&self, row: usize) -> Option<PathBuf> {
        let listing = self.listing();
        Some(listing.shown.as_ref()?.path_of(&listing.entry(row)?))
    }

    /// The row that has the pressed entry now. The list may have changed under a held button:
    /// left and come back to, or a file deleted by another program.
    fn pressed_row(&self, press: &Press) -> Option<usize> {
        let has = |row: &usize| self.path_at(*row).as_ref() == Some(&press.path);
        Some(press.at).filter(has).or_else(|| (0..self.listing().len()).find(has))
    }

    /// The mount table. The kernel answers it at once, where a question to a disk could
    /// hang.
    fn mounts(&self) -> Vec<u8> {
        #[cfg(test)]
        if let Some(made) = &self.made_mounts {
            return made.clone();
        }
        std::fs::read("/proc/self/mountinfo").unwrap_or_default()
    }

    /// The disk `folder` really lies on, as a link may lead to another. `None`: it can't be
    /// told. The disk is asked once for a drag, and one that doesn't answer is not waited for.
    fn disk_behind(&self, mounts: &[u8], folder: &Path) -> Option<String> {
        let ask = || in_time(folder.to_owned(), |folder| folder.canonicalize().ok()).flatten();
        let real = self.real.borrow_mut().entry(folder.to_owned()).or_insert_with(ask).clone()?;
        disk_of(mounts, &real).map(disk_name)
    }

    /// Whether all of `sources` lie on the disk `into` is on, as far as that can be told.
    pub(super) fn on_one_disk(&self, mounts: &[u8], sources: &[PathBuf], into: &Path) -> bool {
        let Some(there) = self.disk_behind(mounts, into) else { return false };
        let same = |source: &PathBuf| {
            let folder = source.parent().unwrap_or(source);
            self.disk_behind(mounts, folder).as_ref() == Some(&there)
        };
        sources.iter().all(same)
    }

    /// The mark of a drag of `paths`, see [`MARK`].
    fn mark_of(&self, mounts: &[u8], paths: &[PathBuf]) -> String {
        let mut disks = Vec::new();
        for path in paths {
            let disk = self.disk_behind(mounts, path.parent().unwrap_or(path));
            let unknown = disk.is_none();
            disks.push(disk.unwrap_or_default());
            // the nameless disk makes it a copy, whatever the rest lie on
            if unknown {
                break;
            }
        }
        disks.sort_unstable();
        disks.dedup();
        format!("{MARK}{}", disks.join("_"))
    }

    /// The mark a window on this machine gives a drag of `paths`.
    #[cfg(test)]
    pub fn mark_here(&self, paths: &[PathBuf]) -> String {
        self.mark_of(&self.mounts(), paths)
    }

    pub fn is_trash(&self, path: &Path) -> bool {
        path.starts_with(self.env.ops.data.join("Trash")) || in_drive_trash(path)
    }

    /// A press on the entry `at` of the pane in use. `None`: it is no beginning of a drag,
    /// and is dealt with as any press.
    pub fn may_carry(&self, event: &MouseEvent, at: Option<usize>) -> Option<Press> {
        let at = at.filter(|_| event.button == 0)?;
        let picked = self.listing().is_selected(at) && !event.shift;
        let how = if event.ctrl { Take::Toggle } else { Take::One };
        let plain = !event.ctrl && !event.shift;
        let one = self.settings.clicks == crate::settings::Clicks::One;
        let held_back = picked.then_some(how);
        let (path, from, opens) = (self.path_at(at)?, (event.x, event.y), plain && one);
        Some(Press { path, at, from, held_back, opens, beside: None, on: self.showing() })
    }

    /// A press on an entry of another column.
    pub fn may_carry_beside(&self, event: &MouseEvent, path: PathBuf, folder: bool) -> Press {
        let from = (event.x, event.y);
        let (beside, on) = (Some(folder), self.showing());
        Press { path, at: 0, from, held_back: None, opens: false, beside, on }
    }

    /// Takes into use the folder `path` lies in, with the cursor on it.
    pub fn go_beside(&mut self, ui: &mut Ui<Self>, path: &Path) {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return };
        self.open(ui, folder.to_owned());
        self.listing_mut().seek(vec![name.to_owned()]);
    }

    /// Has the row menu of `path` open at `at` when its folder, just taken into use, shows it.
    pub fn menu_once_there(&mut self, path: PathBuf, at: Point) {
        self.menu_due = Some((path, at, self.listing().touched()));
    }

    /// Opens the menu that waits for its row, or forgets it once it can't come any more.
    pub(super) fn open_menu_due(&mut self, ui: &mut Ui<Self>) {
        let Some((path, at, touched)) = self.menu_due.take() else { return };
        let listing = self.listing();
        if listing.touched() != touched || path.parent() != Some(self.tab().folder.path()) {
            return;
        }
        if listing.targets() == std::slice::from_ref(&path) {
            return self.row_menu(ui, at);
        }
        if listing.shown.as_ref().is_none_or(|shown| matches!(shown.state, State::Reading)) {
            self.menu_due = Some((path, at, touched));
        }
    }

    /// The pointer moved with the button held: a drag, once it left the cell of the press.
    pub fn carry(
        &mut self,
        ui: &mut Ui<Self>,
        pane: qxtui::core::WidgetId,
        press: &Press,
        event: &MouseEvent,
    ) -> bool {
        if (event.x, event.y) == press.from {
            return false;
        }
        // the press is used up
        let here = press.beside.is_some()
            || self.pressed_row(press).is_some_and(|row| self.listing().is_selected(row));
        if press.on != self.showing() || !here {
            return true;
        }
        let paths = match press.beside {
            Some(_) => vec![press.path.clone()],
            None => self.listing().targets_whole(),
        };
        let folders = press.beside.unwrap_or_else(|| self.listing().targets_hold_folder());
        // what is taken out of the trash by hand would leave its record behind
        if paths.iter().any(|path| self.is_trash(path)) {
            return false;
        }
        let label = match &paths[..] {
            [] => return false,
            [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            many => format!("{} {}", many.len(), if folders { "items" } else { "files" }),
        };
        let unpacked = self.members_of(&paths);
        if self.in_archive() && unpacked.is_none() {
            return false;
        }
        let carried = Carried {
            unpacked,
            folders,
            all_folders: press.beside.unwrap_or_else(|| self.listing().targets_all_folders()),
            mounts: self.mounts(),
            paths,
        };
        let (count, taken) = (carried.paths.len(), carried.paths.iter().cloned().collect());
        let files = carried.leaving();
        self.real.get_mut().clear();
        let mark = self.mark_of(&carried.mounts, &carried.paths);
        let look = DragLook { coming: true, ..DragLook::default() };
        let said = label.clone();
        let data =
            DragData { payload: Box::new(carried), label, count, look, ..DragData::default() };
        let begun = ui.begin_drag(pane, data, Point::new(event.x, event.y));
        if begun {
            // before the look: with it the drag is ready to leave the window
            if let Some(files) = files {
                ui.drag_files(files);
                ui.drag_mark(&mark);
            }
            self.dress_drag(ui, press.at, &said, taken);
            self.status(ui);
        }
        begun
    }

    /// The press ended where it began, so it was a click.
    pub fn clicked(&mut self, ui: &mut Ui<Self>, press: Press, at: Option<usize>) {
        if press.on != self.showing() {
            return;
        }
        if press.beside.is_some() {
            self.go_beside(ui, &press.path);
            return self.changed(ui);
        }
        let Some(row) = self.pressed_row(&press).filter(|&row| at == Some(row)) else { return };
        if let Some(how) = press.held_back {
            self.listing_mut().take(row, how);
        }
        // what opens is what the cursor is on
        if press.opens && self.listing().cursor_row() == Some(row) {
            self.enter(ui);
        }
        self.changed(ui);
    }

    /// What a drag inside the window would do on `into`. `None`: nothing.
    fn how(&self, carried: &Carried, drag: &Drag, into: &Path) -> Option<How> {
        let sources = carried.sources(into);
        let by_disk = || match self.on_one_disk(&carried.mounts, &sources, into) {
            true => How::Move,
            false => How::Copy,
        };
        Some(match () {
            () if sources.is_empty() || into == self.recent_file() => return None,
            // taken, so that the drop can say why it does nothing
            () if super::inside::within(into) => How::Copy,
            () if carried.unpacked.is_some() && self.is_trash(into) => return None,
            () if carried.unpacked.is_some() => How::Copy,
            () if self.is_trash(into) => How::Move,
            // a held key says it for this one drag
            () if drag.ctrl() => How::Copy,
            () if drag.shift() => How::Move,
            () => match self.settings.drag {
                Rule::Disk => by_disk(),
                Rule::Ask => How::Ask,
                Rule::Move => How::Move,
                Rule::Copy => How::Copy,
            },
        })
    }

    /// What a drop of another window's files into `into` does: another program's are
    /// copied, a files window's as its own would be.
    pub(super) fn offered_how(&self, offer: &Offer, drag: &Drag, into: &Path) -> How {
        let Some(disks) = offer.mark().and_then(|mark| mark.strip_prefix(MARK)) else {
            return How::Copy;
        };
        match () {
            () if super::inside::within(into) => How::Copy,
            () if self.is_trash(into) => How::Move,
            () if drag.ctrl() => How::Copy,
            () if drag.shift() => How::Move,
            () => match self.settings.drag {
                Rule::Disk => {
                    let there = self.disk_behind(&self.mounts(), into);
                    match disks.split('_').all(|disk| there.as_deref() == Some(disk)) {
                        true => How::Move,
                        false => How::Copy,
                    }
                }
                Rule::Ask => How::Ask,
                Rule::Move => How::Move,
                Rule::Copy => How::Copy,
            },
        }
    }

    /// The bottom line of another window's `drag` over a widget that answers `effect`: what
    /// letting go would do, for as long as it is over a place that takes it.
    pub fn coming(&mut self, ui: &mut Ui<Self>, drag: &Drag, effect: DropEffect) {
        match self.would_say(drag).filter(|_| effect != DropEffect::None) {
            Some(said) => self.say_coming(ui, said),
            None => self.gone(ui),
        }
    }

    /// The wait to look again is over.
    pub fn coming_due(&mut self, ui: &mut Ui<Self>) {
        let drag = ui.drag().filter(|drag| drag.target().is_some());
        match drag.and_then(|drag| self.would_say(drag)) {
            Some(said) => {
                self.looking = None;
                self.say_coming(ui, said);
            }
            None => self.gone(ui),
        }
        if ui.drag().is_none() {
            self.real.get_mut().clear();
        }
    }

    fn would_say(&self, drag: &Drag) -> Option<String> {
        let offer = drag.offer().filter(|offer| offer.has_files() && !offer.is_pasted())?;
        let spot = self.spot.borrow();
        let into = &spot.as_ref()?.into;
        if super::inside::within(into) {
            return Some(super::inside::ONLY_LOOKED_INTO.to_owned());
        }
        let how = self.offered_how(offer, drag, into);
        Some(format!("{} files to {}", verb(how), self.called(into)))
    }

    fn say_coming(&mut self, ui: &mut Ui<Self>, said: String) {
        self.says = Some(said);
        if self.looking.is_none() {
            self.looking = Some(ui.after(LOOK, || Msg::Coming));
        }
        self.status(ui);
    }

    /// Another window's drag is over nothing here any more.
    pub fn gone(&mut self, ui: &mut Ui<Self>) {
        if ui.drag().is_none() {
            self.real.get_mut().clear();
        }
        if let Some(timer) = self.looking.take() {
            ui.cancel(timer);
            self.says = self.taken_said();
            self.status(ui);
        }
    }

    /// The folder `into` as the bottom line names it.
    fn called(&self, into: &Path) -> String {
        match into.file_name() {
            _ if self.is_trash(into) => "the Trash".to_owned(),
            Some(name) => name.to_string_lossy().into_owned(),
            None => "/".to_owned(),
        }
    }

    pub(super) fn carried_effect(&self, carried: &Carried, drag: &Drag, into: &Path) -> DropEffect {
        match self.how(carried, drag, into) {
            None => DropEffect::None,
            Some(How::Copy) => DropEffect::Copy,
            Some(How::Move | How::Ask) => DropEffect::Move,
        }
    }

    pub(super) fn put_carried(
        &mut self,
        ui: &mut Ui<Self>,
        carried: &Carried,
        drag: &Drag,
        into: PathBuf,
    ) {
        if let Some(how) = self.how(carried, drag, &into) {
            if let Some((archive, only)) = &carried.unpacked
                && !super::inside::within(&into)
            {
                return self.unpack(ui, archive.clone(), only.clone(), into);
            }
            self.drop_carried(ui, carried.sources(&into), into, how, drag.at());
        }
    }

    /// Does what letting go at `at` asked for.
    pub fn drop_carried(
        &mut self,
        ui: &mut Ui<Self>,
        sources: Vec<PathBuf>,
        into: PathBuf,
        how: How,
        at: Point,
    ) {
        if how != How::Ask {
            return self.put(ui, sources, into, how == How::Move, self.settings.ask_trash);
        }
        let item = |label: &str, how| {
            MenuItem::new(label, Msg::Put(sources.clone(), into.clone(), how, at))
        };
        let items = vec![item("Move here", How::Move), item("Copy here", How::Copy)];
        ui.open(ContextMenu::new(items, at));
    }

    /// Moves or copies `sources` into `into`, which may be the trash.
    pub fn put(
        &mut self,
        ui: &mut Ui<Self>,
        sources: Vec<PathBuf>,
        into: PathBuf,
        moving: bool,
        ask: bool,
    ) {
        if sources.is_empty() {
            return;
        }
        if super::inside::within(&into) {
            ui.toast(super::inside::ONLY_LOOKED_INTO);
            return;
        }
        // what is copied into the trash's folder could never be restored
        if self.is_trash(&into) {
            self.trash_these(ui, sources, ask);
        } else if moving {
            self.start(ui, Op::Move { sources, into });
        } else {
            self.start(ui, Op::Copy { sources, into });
        }
        self.changed(ui);
    }

    /// Called as the drag of `pane` moves: says in the bottom line what letting go would do,
    /// and starts the wait that opens a folder rested on.
    pub fn carried_moved(&mut self, ui: &mut Ui<Self>, drag: &Drag) {
        let spot = drag.target().and_then(|_| self.spot.borrow().clone());
        self.says =
            spot.as_ref().zip(drag.payload().downcast_ref::<Carried>()).map(|(spot, carried)| {
                let sources = match spot.marks {
                    true => carried.paths.clone(),
                    false => carried.sources(&spot.into),
                };
                let what = match &sources[..] {
                    [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    many => format!(
                        "{} {}",
                        many.len(),
                        if carried.folders { "items" } else { "files" }
                    ),
                };
                let verb = verb(self.how(carried, drag, &spot.into).unwrap_or(How::Move));
                let to = self.called(&spot.into);
                if spot.marks {
                    return format!("Add {what} to the sidebar");
                }
                match super::inside::within(&spot.into) {
                    true => super::inside::ONLY_LOOKED_INTO.to_owned(),
                    false => format!("{verb} {what} to {to}"),
                }
            });
        self.says = self.says.take().or_else(|| self.taken_said());
        let rests = spot.and_then(|spot| Some((spot.into, spot.opens?)));
        if self.rest.as_ref().map(|rest| &rest.0) != rests.as_ref() {
            if let Some((_, timer)) = self.rest.take() {
                ui.cancel(timer);
            }
            self.rest = rests.map(|on| {
                let (path, side) = on.clone();
                (on, ui.after(REST, move || Msg::Rested(path.clone(), side)))
            });
        }
        self.status(ui);
    }

    pub fn carried_ended(&mut self, ui: &mut Ui<Self>) {
        (self.says, *self.spot.get_mut()) = (None, None);
        if let Some((_, timer)) = self.rest.take() {
            ui.cancel(timer);
        }
        self.undress_drag(ui);
        self.real.get_mut().clear();
        self.status(ui);
    }

    pub fn over_tab(&self, drag: &Drag, tab: usize) -> DropEffect {
        // where it was let go nobody says: no tab is meant
        if drag.offer().is_some_and(|offer: &Offer| !offer.is_placed()) {
            return DropEffect::None;
        }
        let Some(into) = self.tabs.get(tab).map(|tab| tab.folder.path().to_owned()) else {
            return DropEffect::None;
        };
        let effect = self.drop_effect(drag, &into);
        if effect != DropEffect::None {
            *self.spot.borrow_mut() = Some(Spot { into, opens: None, marks: false });
        }
        effect
    }

    /// The message that does what a drop on a tab asks for.
    pub fn tab_drop(&self, drag: &Drag, tab: usize) -> Option<Msg> {
        let into = self.tabs.get(tab)?.folder.path().to_owned();
        if let Some(carried) = drag.payload().downcast_ref::<Carried>() {
            let how = self.how(carried, drag, &into)?;
            if let Some((archive, only)) = &carried.unpacked
                && !super::inside::within(&into)
            {
                return Some(Msg::Unpack(archive.clone(), only.clone(), into));
            }
            return Some(Msg::Put(carried.sources(&into), into, how, drag.at()));
        }
        let offer = drag.offer()?;
        let how = self.offered_how(offer, drag, &into);
        Some(Msg::Dropped(offer.paths(), into, how, drag.at(), offer.is_pasted()))
    }

    /// The wait on a folder is over.
    pub fn rested(&mut self, ui: &mut Ui<Self>, path: PathBuf, side: Option<bool>) {
        let still = ui.drag().is_some_and(|drag| drag.target().is_some())
            && self.spot.borrow().as_ref().is_some_and(|spot| spot.into == path);
        if !still {
            return;
        }
        if side.is_some_and(|right| self.tabs[self.current].right != right) {
            self.turn_half(ui);
        }
        let listing = self.listing();
        // a place of the sidebar is no row, although one may be of the same folder
        let shown = listing.shown.as_ref().filter(|shown| side.is_some() && shown.is_tree());
        let row = shown.and_then(|shown| {
            let way = path.strip_prefix(shown.path()).ok()?;
            shown.row_named(way.as_os_str())
        });
        match row {
            Some(at) => self.fold(at, true),
            None => self.open(ui, path),
        }
        self.changed(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_that_are_on_disk_leave_the_window() {
        let carried = |unpacked| Carried {
            paths: vec!["/a/b".into()],
            folders: false,
            all_folders: false,
            mounts: Vec::new(),
            unpacked,
        };
        assert_eq!(carried(None).leaving(), Some(vec!["/a/b".into()]));
        let archive = Some(("/a.zip".into(), vec!["b".into()]));
        assert_eq!(carried(archive).leaving(), None);
    }

    #[test]
    fn a_disk_is_what_is_mounted_over_a_path() {
        let mounts = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
            30 22 0:40 / /home rw - btrfs /dev/sdb rw\n\
            31 22 0:40 /x /srv/two\\040words rw - btrfs /dev/sdb rw\n\
            32 30 8:17 / /home/me/stick rw - vfat /dev/sdc1 rw\n";
        let of = |path: &str| disk_of(mounts, Path::new(path));
        assert_eq!(of("/etc"), Some(&b"8:1"[..]));
        assert_eq!(of("/home/me"), of("/srv/two words/a"));
        assert_eq!(of("/home/me/stick/a"), Some(&b"8:17"[..]));
        assert_eq!(of("/home/me/sticks"), of("/home"));
    }
}
