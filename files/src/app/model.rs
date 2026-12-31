//! The folder a tab shows: the rows as read, the cursor and what is picked.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::ffi::OsString;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use qxtui::render::width;

use super::views::Flow;
use crate::read::{Entry, Id, Look, Shown, Sort};

/// How a row is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// It alone.
    One,
    /// It joins or leaves what is picked.
    Toggle,
    /// Everything from where the range began.
    Range,
    /// The range as well as what is selected.
    AddRange,
}

/// What was selected as a box began, and what that touches.
#[derive(Clone)]
struct Boxed {
    /// The listing's own fields of these names, given back where the box is called off.
    picked: HashSet<Id>,
    on: Option<Id>,
    anchor: Option<Id>,
    sticky: bool,
    visual: bool,
    held: bool,
    bare: bool,
    /// What was shown as selected stays so, whatever the box touches.
    adds: bool,
    /// The rows it touches; `None` until it is out, and where they have changed since.
    over: Option<Vec<Range<usize>>>,
}

/// Orders the user's doings with the jobs started between them.
static CLOCK: AtomicU64 = AtomicU64::new(0);

pub fn tick() -> u64 {
    CLOCK.fetch_add(1, Ordering::Relaxed) + 1
}

/// Rows are numbers on the screen and [`Id`]s underneath: the folder changes and is sorted
/// again under the cursor, which stays on its file.
#[derive(Clone, Default)]
pub struct Listing {
    pub shown: Option<Shown>,
    /// The columns of its longest name, once a view has asked.
    longest: Cell<Option<i32>>,
    pub look: Look,
    picked: HashSet<Id>,
    pub cursor: usize,
    /// The entry under the cursor, from when the folder is first read.
    on: Option<Id>,
    /// Where a range begins.
    anchor: Option<Id>,
    /// What is picked stays as the cursor moves: it was marked by key.
    sticky: bool,
    /// Moving extends the range: `V`.
    visual: bool,
    /// The cursor's row is selected where nothing is picked: not so in a folder just opened.
    held: bool,
    /// The cursor is not shown and nothing is selected: a click beside the entries leaves it so.
    bare: bool,
    /// The first row shown.
    pub offset: i32,
    /// The cursor is to be scrolled to.
    pub reveal: bool,
    /// Names to pick once they are there: what was just made, or left by going up.
    seek: Vec<OsString>,
    /// Set where these are sure to come: `touched` as it was then.
    made: Option<u64>,
    /// Set where the view is to stay as it is although rows come above the cursor: `touched` as
    /// it was then.
    still: Option<u64>,
    touched: u64,
    /// Set from the press that may draw a box until it is let go.
    boxed: Option<Box<Boxed>>,
}

impl Listing {
    pub fn new(look: Look) -> Listing {
        Listing { look, ..Listing::default() }
    }

    pub fn len(&self) -> usize {
        self.shown.as_ref().map_or(0, Shown::len)
    }

    /// The columns that the longest name takes.
    pub fn longest(&self) -> i32 {
        self.longest.get().unwrap_or_else(|| {
            let wide = |entry: Entry<'_>| match entry.name.as_bytes() {
                // most are, and there may be a hundred thousand of them
                name if name.is_ascii() => i32::try_from(name.len()).unwrap_or(i32::MAX),
                _ => width::of_text(&entry.name.to_string_lossy()),
            };
            let longest = self.shown.iter().flat_map(Shown::iter).map(wide).max().unwrap_or(0);
            self.longest.set(Some(longest));
            longest
        })
    }

    pub fn entry(&self, at: usize) -> Option<Entry<'_>> {
        self.shown.as_ref()?.get(at)
    }

    fn id_at(&self, at: usize) -> Option<Id> {
        self.entry(at).map(|entry| entry.id)
    }

    /// The row the cursor shows on: none once a click has selected nothing.
    pub fn cursor_row(&self) -> Option<usize> {
        (!self.bare).then_some(self.cursor)
    }

    /// The cursor's row where it is selected by itself.
    fn lone_row(&self) -> Option<usize> {
        self.cursor_row().filter(|_| self.held && self.picked.is_empty())
    }

    /// Whether the row `at` is shown as selected.
    pub fn is_selected(&self, at: usize) -> bool {
        match self.picked.is_empty() {
            true => self.lone_row() == Some(at),
            false => self.id_at(at).is_some_and(|id| self.picked.contains(&id)),
        }
    }

    pub fn picked(&self) -> &HashSet<Id> {
        &self.picked
    }

    pub fn picked_count(&self) -> usize {
        self.picked.len()
    }

    /// Whether something was marked, or marking is going on: the cursor's own row is neither.
    pub fn marked(&self) -> bool {
        self.visual || !self.picked.is_empty()
    }

    /// The bytes of the picked files.
    pub fn picked_bytes(&self) -> u64 {
        let Some(shown) = &self.shown else { return 0 };
        let entries = self.picked.iter().filter_map(|&id| shown.entry(id));
        entries.filter(|e| !e.is_folder()).filter_map(|e| e.facts.map(|f| f.size)).sum()
    }

    /// The rows an action takes: those shown as selected, but for what lies in a folder that is
    /// taken itself and goes along with it. With each, how many links the way to it leads through.
    fn taken(&self) -> impl Iterator<Item = (usize, Entry<'_>)> {
        let lone = self.lone_row().and_then(|at| self.entry(at));
        let picked = self.shown.iter().filter(|_| !self.picked.is_empty());
        let picked = picked.flat_map(move |shown| {
            // of each folder on the way to the row: whether what is in it goes along with it, and
            // how many links there are up to it
            let mut way: Vec<(bool, usize)> = Vec::new();
            shown.iter().filter_map(move |entry| {
                way.truncate(shown.depth_of(&entry));
                let (along, links) = way.last().copied().unwrap_or_default();
                let picked = self.picked.contains(&entry.id);
                // a link is taken as a link, without what it leads to
                way.push((!entry.link && (along || picked), links + usize::from(entry.link)));
                (picked && !along).then_some((links, entry))
            })
        });
        lone.map(|entry| (0, entry)).into_iter().chain(picked)
    }

    /// Of the rows an action takes, those that one takes which moves, copies or removes them whole:
    /// what a search found in a folder that is taken itself goes along with it.
    fn taken_whole(&self) -> impl Iterator<Item = (usize, Entry<'_>)> {
        let found = |entry: &Entry<'_>| {
            let shown = self.shown.as_ref()?;
            let path = &*shown.hit(entry)?.path;
            // a search follows no link below its folder; whether there is one on the way to a
            // file of another list, such as the recent ones, is not known
            path.starts_with(shown.path()).then_some(path)
        };
        let folders = self.taken().filter(|(_, entry)| entry.is_folder() && !entry.link);
        let folders: HashSet<&Path> = folders.filter_map(|(_, entry)| found(&entry)).collect();
        self.taken().filter(move |(_, entry)| {
            let mut above = found(entry).into_iter().flat_map(|path| path.ancestors().skip(1));
            !above.any(|folder| folders.contains(folder))
        })
    }

    /// The bytes of the files among [`Listing::targets_whole`].
    pub fn taken_bytes(&self) -> u64 {
        let files = self.taken_whole().filter(|(_, entry)| !entry.is_folder());
        files.filter_map(|(_, entry)| entry.facts.map(|facts| facts.size)).sum()
    }

    /// Whether there is a folder among [`Listing::targets_whole`].
    pub fn targets_hold_folder(&self) -> bool {
        self.taken_whole().any(|(_, entry)| entry.is_folder())
    }

    /// Whether [`Listing::targets_whole`] are folders and nothing else.
    pub fn targets_all_folders(&self) -> bool {
        self.targets_hold_folder() && self.taken_whole().all(|(_, entry)| entry.is_folder())
    }

    /// Whether [`Listing::targets`] are folders and nothing else.
    pub fn targets_are_folders(&self) -> bool {
        let mut taken = self.taken().peekable();
        taken.peek().is_some() && taken.all(|(_, entry)| entry.is_folder())
    }

    /// What an action takes, in the order shown, but first what is reached through a link: once
    /// that has gone there is no way to it.
    pub fn targets(&self) -> Vec<PathBuf> {
        self.paths_of(self.taken().collect())
    }

    /// The same for an action that moves, copies or removes what it takes, folders with all that
    /// is in them.
    pub fn targets_whole(&self) -> Vec<PathBuf> {
        self.paths_of(self.taken_whole().collect())
    }

    fn paths_of(&self, mut taken: Vec<(usize, Entry<'_>)>) -> Vec<PathBuf> {
        let Some(shown) = &self.shown else { return Vec::new() };
        taken.sort_by_key(|&(links, _)| Reverse(links));
        taken.iter().map(|(_, entry)| shown.path_of(entry)).collect()
    }

    /// When the user last moved the cursor or marked something.
    pub fn touched(&self) -> u64 {
        self.touched
    }

    /// Picks `names` and goes to the first, now or when they appear.
    pub fn seek(&mut self, names: Vec<OsString>) {
        (self.seek, self.made) = (names, None);
        self.find_sought();
    }

    /// The same for names that were just made: news from before that may still be on their way,
    /// so they are awaited until the user goes on.
    pub fn seek_made(&mut self, names: Vec<OsString>) {
        (self.seek, self.made) = (names, Some(self.touched));
        self.find_sought();
    }

    /// Selects nothing until `name` is there, so that no key acts on what the cursor was on
    /// before: for one asked for by name whose rows are still to come. It is on the disk, so a
    /// reading without it is an old one and it is awaited until the user goes on.
    pub fn await_name(&mut self, name: OsString) {
        self.picked.clear();
        (self.held, self.bare) = (false, true);
        self.seek_made(vec![name]);
    }

    fn find_sought(&mut self) {
        let Some(shown) = &self.shown else { return };
        if self.seek.is_empty() {
            return;
        }
        let rows: Vec<usize> = self.seek.iter().filter_map(|name| shown.row_named(name)).collect();
        if rows.len() == self.seek.len() {
            self.seek.clear();
        }
        let Some(&first) = rows.first() else { return };
        let ids: Vec<Id> = rows.iter().filter_map(|&at| self.id_at(at)).collect();
        (self.cursor, self.on, self.reveal) = (first, self.id_at(first), true);
        self.anchor = self.on;
        self.picked.clear();
        (self.held, self.bare) = (true, false);
        if ids.len() > 1 {
            self.picked.extend(ids);
            self.sticky = true;
        }
    }

    /// Has the view begin `offset` rows down, or as far as there is something to show.
    pub fn scroll_to(&mut self, flow: &Flow, height: i32, offset: i32) {
        let view = flow.scroll(self.offset, height);
        self.offset = offset.min(view.total - view.visible).max(0);
    }

    /// The folder's news.
    pub fn update(&mut self, shown: Shown) {
        let ready = !matches!(shown.state, crate::read::State::Reading);
        self.shown = Some(shown);
        self.longest.set(None);
        let Some(shown) = &self.shown else { return };
        if !self.picked.is_empty() || self.boxed.is_some() {
            // what is hidden from sight must not be acted on
            let rows: HashSet<Id> = shown.iter().map(|e| e.id).collect();
            self.picked.retain(|id| rows.contains(id));
            if let Some(boxed) = &mut self.boxed {
                boxed.picked.retain(|id| rows.contains(id));
                boxed.over = None;
            }
        }
        if let Some(id) = self.on {
            match shown.row_of(id) {
                Some(at) => {
                    let still = self.still == Some(self.touched) || self.boxed.is_some();
                    self.reveal |= at != self.cursor && !still;
                    self.cursor = at;
                }
                None => {
                    self.cursor = self.cursor.min(shown.len().saturating_sub(1));
                    self.on = self.id_at(self.cursor);
                }
            }
        }
        if self.made.is_some_and(|then| then != self.touched) {
            self.seek.clear();
        }
        self.find_sought();
        if ready {
            // or a file arriving above would put another one under the cursor
            self.on = self.on.or_else(|| self.id_at(self.cursor));
            if self.made.is_none() {
                self.seek.clear();
            }
        }
    }

    /// The look that sorts by `sort`; the same one again turns the order round.
    pub fn sort_by(&mut self, sort: Sort) -> Look {
        self.look.descending = self.look.sort == sort && !self.look.descending;
        self.look.sort = sort;
        self.reveal = true;
        self.look.clone()
    }

    fn put(&mut self, at: usize) {
        (self.cursor, self.on, self.reveal) = (at, self.id_at(at), true);
        (self.held, self.bare) = (true, false);
        self.seek.clear();
        self.touched = tick();
    }

    /// Brings the cursor back where it was, which selects nothing, if it is gone: what a key
    /// does first, so that nothing out of sight is moved from or marked.
    fn show_cursor(&mut self) -> bool {
        if !self.bare {
            return false;
        }
        (self.bare, self.reveal, self.touched) = (false, true, tick());
        true
    }

    /// Puts the cursor on `at`, taking it as `how` says.
    pub fn take(&mut self, at: usize, how: Take) {
        let Some(id) = self.id_at(at) else { return };
        // what is shown as selected before the click is what the click adds to
        let selected = self.lone_row().and_then(|row| self.id_at(row));
        if self.anchor.and_then(|id| self.shown.as_ref()?.row_of(id)).is_none() {
            self.anchor = self.cursor_row().and_then(|row| self.id_at(row));
        }
        self.put(at);
        match how {
            Take::One => {
                self.clear();
                self.anchor = Some(id);
            }
            Take::Toggle => {
                if self.picked.is_empty() {
                    self.picked.extend(selected);
                }
                let out = self.picked.remove(&id);
                if !out {
                    self.picked.insert(id);
                }
                self.anchor = Some(id);
                self.sticky = true;
                self.bare = self.picked.is_empty();
                if out {
                    self.settle_cursor();
                }
            }
            Take::Range => {
                self.picked.clear();
                self.sticky = self.visual;
                self.pick_range();
            }
            Take::AddRange => {
                if self.picked.is_empty() {
                    self.picked.extend(selected);
                }
                self.sticky = true;
                self.pick_range();
            }
        }
    }

    /// Moves the cursor off a row that has just left the selection, to the selected row
    /// nearest to it, so that Enter and the preview are about what is selected.
    fn settle_cursor(&mut self) {
        let from = self.cursor;
        let rows = (0..self.len()).filter(|&at| self.is_selected(at));
        let Some(near) = rows.min_by_key(|&at| at.abs_diff(from)) else { return };
        (self.cursor, self.on) = (near, self.id_at(near));
        // the click is where the eye is: nothing scrolls away from it
        self.reveal = false;
    }

    /// Puts the cursor on `at` and leaves what is picked: a right click on it.
    pub fn point(&mut self, at: usize) {
        self.put(at);
    }

    /// The cursor's row is about to go, and the one it lies in, `at`, gets the cursor.
    pub fn go_out(&mut self, at: usize) {
        (self.cursor, self.on, self.reveal) = (at, self.id_at(at), true);
    }

    /// The view stays where it is although rows come or go above the cursor, until that is moved.
    pub fn stay(&mut self) {
        self.touched = tick();
        self.still = Some(self.touched);
    }

    /// Moves the cursor by key.
    pub fn step(&mut self, by: isize, extend: bool) {
        let last = self.len().saturating_sub(1);
        if self.len() == 0 || self.show_cursor() {
            return;
        }
        if (extend || self.visual) && self.anchor.is_none() {
            self.anchor = self.id_at(self.cursor);
        }
        self.put(self.cursor.saturating_add_signed(by).min(last));
        if extend || self.visual {
            self.picked.clear();
            self.pick_range();
        } else {
            if !self.sticky {
                self.clear();
            }
            self.anchor = self.on;
        }
    }

    /// `m`: marks or unmarks the cursor's row and goes on to the next.
    pub fn mark(&mut self) {
        if self.show_cursor() {
            return;
        }
        self.touched = tick();
        let Some(id) = self.id_at(self.cursor) else { return };
        if !self.picked.remove(&id) {
            self.picked.insert(id);
        }
        (self.sticky, self.visual) = (true, false);
        self.step(1, false);
    }

    pub fn toggle_visual(&mut self) {
        if self.show_cursor() {
            return;
        }
        self.touched = tick();
        self.visual = !self.visual;
        if self.visual {
            self.anchor = self.id_at(self.cursor);
            self.picked.clear();
            self.pick_range();
        }
        self.sticky = true;
    }

    pub fn pick_all(&mut self) {
        self.touched = tick();
        let Some(shown) = &self.shown else { return };
        self.picked = shown.iter().map(|e| e.id).collect();
        self.sticky = true;
    }

    /// Selects nothing at all, the cursor's row neither.
    pub fn deselect(&mut self) {
        self.clear();
        (self.held, self.bare, self.touched) = (false, true, tick());
    }

    /// Keeps what is selected for a box that may be drawn from here, before the press changes it.
    pub fn expect_box(&mut self, adds: bool) {
        self.boxed = Some(Box::new(Boxed {
            picked: self.picked.clone(),
            on: self.on,
            anchor: self.anchor,
            sticky: self.sticky,
            visual: self.visual,
            held: self.held,
            bare: self.bare,
            adds,
            over: None,
        }));
    }

    /// No box was drawn, or it stays as it is.
    pub fn forget_box(&mut self) {
        self.boxed = None;
    }

    /// Whether there is a box, or may be one.
    pub fn is_boxed(&self) -> bool {
        self.boxed.is_some()
    }

    /// The box touches the rows of `over`: they are selected, and what it let go of is not any
    /// more. Answers whether that is news.
    pub fn box_over(&mut self, over: Vec<Range<usize>>) -> bool {
        let (Some(boxed), Some(shown)) = (&mut self.boxed, &self.shown) else { return false };
        if boxed.over.as_ref() == Some(&over) {
            return false;
        }
        self.picked.clear();
        if boxed.adds {
            self.picked.extend(&boxed.picked);
            let lone = boxed.held && !boxed.bare && boxed.picked.is_empty();
            self.picked.extend(boxed.on.filter(|_| lone));
        }
        let rows = over.iter().cloned().flatten();
        self.picked.extend(rows.filter_map(|at| shown.get(at).map(|entry| entry.id)));
        boxed.over = Some(over);
        (self.sticky, self.visual) = (true, false);
        self.seek.clear();
        self.touched = tick();
        true
    }

    /// The box is let go, with the cursor on the row `at`, where the pointer is, and `from` where
    /// the next range begins. Without them it touches nothing.
    pub fn end_box(&mut self, ends: Option<(usize, usize)>) {
        let Some(boxed) = &self.boxed else { return };
        match ends {
            Some((from, at)) => {
                self.put(at);
                self.anchor = self.id_at(from);
                // it is where the eye is: nothing scrolls away from it
                self.reveal = false;
                self.boxed = None;
            }
            None if boxed.adds => self.unbox(),
            None => {
                self.boxed = None;
                self.deselect();
            }
        }
    }

    /// Selects again what was selected before the box.
    pub fn unbox(&mut self) {
        let Some(boxed) = self.boxed.take() else { return };
        self.picked = boxed.picked;
        (self.on, self.anchor) = (boxed.on, boxed.anchor);
        (self.sticky, self.visual) = (boxed.sticky, boxed.visual);
        (self.held, self.bare) = (boxed.held, boxed.bare);
        let row = self.on.and_then(|id| self.shown.as_ref()?.row_of(id));
        match row {
            Some(row) => self.cursor = row,
            None => self.on = self.id_at(self.cursor),
        }
        self.reveal = false;
        self.touched = tick();
    }

    pub fn clear(&mut self) {
        self.picked.clear();
        (self.sticky, self.visual) = (false, false);
    }

    fn pick_range(&mut self) {
        let Some(shown) = &self.shown else { return };
        let from = self.anchor.and_then(|id| shown.row_of(id)).unwrap_or(self.cursor);
        let (from, to) = (from.min(self.cursor), from.max(self.cursor));
        self.picked.extend((from..=to).filter_map(|at| shown.get(at).map(|e| e.id)));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::read::{Folder, State};

    /// A folder of the test's own with `names` in it, one ending in `/` being a folder.
    fn made(test: &str, names: &[&str]) -> PathBuf {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(test);
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        for name in names {
            match name.strip_suffix('/') {
                Some(folder) => std::fs::create_dir(at.join(folder)).unwrap(),
                None => std::fs::write(at.join(name), "x").unwrap(),
            }
        }
        at
    }

    fn read(at: &Path, look: Look) -> Shown {
        let (send, got) = mpsc::channel();
        let _folder = Folder::open(at, look, move |shown| {
            let _ = send.send(shown);
        });
        loop {
            let shown = got.recv_timeout(Duration::from_secs(5)).unwrap();
            if matches!(shown.state, State::Ready) {
                return shown;
            }
        }
    }

    fn listing(at: &Path) -> Listing {
        let mut listing = Listing::new(Look::default());
        listing.update(read(at, Look::default()));
        listing
    }

    fn picked(listing: &Listing) -> Vec<String> {
        if listing.picked_count() == 0 {
            return Vec::new();
        }
        let name = |p: PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        listing.targets().into_iter().map(name).collect()
    }

    #[test]
    fn marks_stay_while_the_cursor_moves_and_a_range_does_not() {
        let at = made("app-marks", &["b", "c", "zoo/", "a"]);
        let mut listing = listing(&at);
        listing.mark();
        listing.step(1, false);
        listing.mark();
        assert_eq!(picked(&listing), ["zoo", "b"]);
        listing.clear();
        listing.take(1, Take::One);
        listing.take(3, Take::Range);
        assert_eq!(picked(&listing), ["a", "b", "c"]);
        listing.step(-1, false);
        assert!(picked(&listing).is_empty());
    }

    #[test]
    fn the_cursor_stays_on_its_file_through_news() {
        let at = made("app-news", &["b", "c", "d"]);
        let mut listing = listing(&at);
        listing.take(1, Take::Toggle);
        std::fs::write(at.join("a"), "x").unwrap();
        listing.update(read(&at, Look::default()));
        // another folder's ids mean nothing here: a fresh read keeps only the row
        assert!(listing.cursor < listing.len());
    }

    #[test]
    fn a_file_arriving_above_leaves_the_cursor_on_its_own() {
        let at = made("app-pinned", &["c", "d"]);
        let (send, got) = mpsc::channel();
        let folder = Folder::open(&at, Look::default(), move |shown| {
            let _ = send.send(shown);
        });
        let mut listing = Listing::new(Look::default());
        while listing.shown.as_ref().is_none_or(|s| !matches!(s.state, State::Ready)) {
            listing.update(got.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        std::fs::write(at.join("a"), "x").unwrap();
        folder.refresh();
        while listing.len() < 3 {
            listing.update(got.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        assert_eq!(listing.entry(listing.cursor).unwrap().name, "c");
        assert!(listing.targets().is_empty());
    }

    #[test]
    fn the_mouse_selects_as_in_any_file_manager() {
        let at = made("app-mouse", &["a", "b", "c", "d", "e"]);
        let names = |listing: &Listing| -> String {
            let targets = listing.targets();
            targets.iter().map(|path| path.file_name().unwrap().to_str().unwrap()).collect()
        };
        let shown = |listing: &Listing| -> String {
            let rows = (0..listing.len()).filter(|&row| listing.is_selected(row));
            rows.map(|row| listing.entry(row).unwrap().name.to_str().unwrap().to_owned()).collect()
        };
        let mut listing = listing(&at);
        let mut click = |row: usize, how: Take, selected: &str| {
            listing.take(row, how);
            assert_eq!(names(&listing), selected);
            assert_eq!(shown(&listing), selected);
        };
        // a range from a folder nothing was clicked in starts at the row shown as selected
        click(2, Take::Range, "abc");
        click(1, Take::One, "b");
        click(3, Take::Toggle, "bd");
        click(1, Take::Toggle, "d");
        click(3, Take::Toggle, "");
        click(4, Take::Toggle, "e");
        click(0, Take::One, "a");
        click(1, Take::Range, "ab");
        click(3, Take::Toggle, "abd");
        click(4, Take::AddRange, "abde");
        click(2, Take::Range, "cd");
        listing.deselect();
        assert_eq!((names(&listing), shown(&listing)), (String::new(), String::new()));
        listing.take(2, Take::Toggle);
        assert_eq!(names(&listing), "c");
    }

    #[test]
    fn a_folder_just_opened_has_a_cursor_and_nothing_selected() {
        let at = made("app-fresh", &["a", "b", "c"]);
        let mut listing = listing(&at);
        assert_eq!(listing.cursor_row(), Some(0));
        assert!(!listing.is_selected(0) && listing.targets().is_empty());
        listing.take(2, Take::Toggle);
        assert_eq!(listing.targets(), [at.join("c")]);
    }

    #[test]
    fn after_a_click_beside_the_entries_a_key_first_only_shows_the_cursor() {
        let at = made("app-bare", &["a", "b", "c"]);
        let mut listing = listing(&at);
        let keys: [fn(&mut Listing); 4] =
            [|l| l.step(1, false), |l| l.step(1, true), |l| l.mark(), |l| l.toggle_visual()];
        for key in keys {
            listing.take(1, Take::One);
            listing.deselect();
            assert_eq!(listing.cursor_row(), None);
            key(&mut listing);
            assert_eq!(listing.cursor_row(), Some(1));
            assert!(listing.targets().is_empty());
        }
        listing.step(1, false);
        assert_eq!(listing.targets(), [at.join("c")]);
    }

    #[test]
    fn the_cursor_leaves_a_row_that_is_taken_out_of_the_selection() {
        let at = made("app-taken-out", &["a", "b", "c", "d"]);
        let mut listing = listing(&at);
        listing.take(1, Take::One);
        listing.take(3, Take::Toggle);
        listing.take(3, Take::Toggle);
        assert_eq!((listing.cursor_row(), listing.targets()), (Some(1), vec![at.join("b")]));
    }

    #[test]
    fn a_name_sought_is_picked_when_it_appears() {
        let at = made("app-seek", &["b", "c"]);
        let mut listing = Listing::new(Look::default());
        listing.seek(vec!["c".into()]);
        listing.update(read(&at, Look::default()));
        assert_eq!(listing.cursor, 1);
        assert_eq!(listing.targets(), [at.join("c")]);
    }

    #[test]
    fn what_was_just_made_is_picked_though_older_news_comes_first() {
        let at = made("app-seek-made", &["b"]);
        let old = read(&at, Look::default());
        std::fs::write(at.join("c"), "").unwrap();
        let new = read(&at, Look::default());
        let mut listing = Listing::new(Look::default());
        listing.seek_made(vec!["c".into()]);
        listing.update(old.clone());
        listing.update(new.clone());
        assert_eq!(listing.targets(), [at.join("c")]);
        // not once the user is at something else
        listing.update(old.clone());
        listing.seek_made(vec!["c".into()]);
        listing.pick_all();
        listing.update(new);
        assert_eq!(listing.targets(), [at.join("b")]);
    }

    #[test]
    fn a_name_awaited_outlasts_a_reading_from_before_it_was_there() {
        let at = made("app-await", &["b"]);
        let old = read(&at, Look::default());
        std::fs::write(at.join("c"), "").unwrap();
        let mut listing = Listing::new(Look::default());
        listing.await_name("c".into());
        listing.update(old);
        assert!(listing.targets().is_empty());
        listing.update(read(&at, Look::default()));
        assert_eq!(listing.targets(), [at.join("c")]);
    }

    #[test]
    fn an_empty_folder_takes_any_key() {
        let at = made("app-empty", &[]);
        let mut listing = listing(&at);
        listing.step(1, true);
        listing.mark();
        listing.toggle_visual();
        listing.take(0, Take::One);
        listing.pick_all();
        assert!(listing.targets().is_empty());
    }
}
