//! The window.

mod actions;
mod ajar;
mod band;
mod before;
#[cfg(test)]
mod blinks;
mod card;
mod carry;
mod commands;
mod disk;
mod drop;
#[cfg(test)]
mod escape_tests;
mod find;
mod folder_art;
mod format;
mod gallery;
mod halves;
mod image;
mod inside;
mod jobs;
mod kept;
mod kind;
mod lanes;
mod letters;
mod model;
mod open;
mod paint;
mod pale;
mod pathbar;
mod pathfield;
mod peek;
mod places;
mod prints;
mod props;
mod rename_many;
mod rows;
mod settings_page;
#[cfg(test)]
mod side_tests;
mod sidebar;
mod start;
mod status;
mod taken;
mod thumbs;
mod tree;
mod views;
mod windows;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, SystemTime};

use desk::shade;
use qxtui::Color;
use qxtui::anim::{Easing, Transition};
use qxtui::core::canvas::Sign;
use qxtui::core::keymap::{Chord, Keymap};
use qxtui::core::theme::Theme;
use qxtui::core::{
    App, ContextMenu, Drag, DropEffect, Id, MenuItem, Picture, Sender, Styled, Ui, WidgetId,
};
use qxtui::terminal::pictures::{Format, Still};
use qxtui::terminal::{Key, KeyEvent, KeyKind, MouseEvent, MouseKind, PosixTerminal};
use qxtui::widgets::{
    Container, Modal, Picker, Prompt, PromptEvent, SettingsView, Split, SplitEvent, TabStrip,
    TabsEvent,
};
use qxtui::{Point, Size};

use crate::desktop::{self, bookmarks, drives, network, places::PlaceKind, runs};
use crate::ops;
use crate::preview::{Preview, PreviewEvent, Thumb, Thumbs, Types, ViewerEvent};
use crate::read::{Category, Entry, Folder, Look, Shown, Sort, State, Unfolded, Within};
use crate::settings::{self, FolderView, Folders, Settings, Tabs, View as ViewKind};
use crate::usage::{UsageEvent, UsageView};
use before::Before;
use commands::Do;
use folder_art::Tones;
use jobs::Job;
use kind::Kind;
use model::Listing;
use pathbar::PathBar;
use pathfield::Writing;
use peek::{News, Peeks};
use sidebar::{Item, Role, Sidebar};
use start::Begin;
use status::StatusLine;
use thumbs::Pictures;
use views::{Column, Mode, Pane, Spacing};

const SIDEBAR: i32 = 24;
/// The most a preview takes beside the folder, in cells, and under it, in rows, until its line
/// is dragged.
const PREVIEW: i32 = 38;
const BELOW: i32 = 16;
/// The fewest the folder and the preview keep beside each other, and one above the other; a
/// window without room for both shows the folder alone.
const LEAST_BESIDE: (i32, i32) = (24, 20);
const LEAST_UNDER: (i32, i32) = (5, 6);

/// The widgets that show or hide.
#[derive(Clone, Copy)]
struct Panes {
    /// The folder's pane on the left and on the right.
    folder: [Id<Pane>; 2],
    /// Where each pane stands, and the disk use views in its place.
    holder: [Id<Container>; 2],
    /// Each half's path above its holder.
    column: [Id<Container>; 2],
    path: [Id<PathBar>; 2],
    /// The path across the window, while one folder shows.
    page_path: Id<PathBar>,
    /// The two halves beside each other.
    halves: Id<Split>,
    /// Holds the halves and the preview beside or under it.
    content: Id<Split>,
    /// The preview beside the folder or under it.
    side: Id<Preview>,
    /// The large preview of each half's gallery, over the top of its pane.
    large: [Id<Preview>; 2],
}

struct Tab {
    folder: Folder,
    /// What is unfolded in the folder's rows while they show as a tree.
    tree: Unfolded,
    listing: Listing,
    /// How this folder is looked at.
    view: FolderView,
    /// Whether it is a grid for the pictures in it alone; nothing until its rows can tell.
    by_itself: Option<bool>,
    back: Vec<Spot>,
    forward: Vec<Spot>,
    /// Set while the tab shows disk use.
    usage: Option<disk::Usage>,
    /// The search below this folder, while there is one.
    find: Option<find::Find>,
    /// The trash or the recent files, shown in place of the folder's rows.
    shelf: Option<places::Shelf>,
    /// The tab's other half, while it shows two folders.
    other: Option<Box<Tab>>,
    /// The width and height the list was last laid out in, and whether the cursor showed.
    laid: Option<(i32, i32, bool)>,
    /// Which side of the window this half is on.
    right: bool,
    /// Entries beside each other in the view: one in the list, more in the grid.
    across: isize,
    /// The cells its rows have for their width, and the rows of them for their height.
    width: i32,
    height: i32,
    /// The folders shown beside it in columns.
    walk: Vec<views::Held>,
}

/// A step of a tab's history.
#[derive(PartialEq, Eq)]
struct Spot {
    path: PathBuf,
    /// Shown as disk use.
    usage: bool,
}

impl Tab {
    /// The listing of the folder itself, also while results are shown instead.
    fn folder_listing(&mut self) -> &mut Listing {
        match &mut self.find {
            Some(find) => &mut find.behind,
            None => &mut self.listing,
        }
    }

    /// How many folders it lies in; `None` while its rows are not the folder's.
    fn depth(&self) -> Option<usize> {
        let folders = self.shelf.is_none() && self.find.is_none();
        folders.then(|| self.folder.path().ancestors().count() - 1)
    }

    fn mode_in(&self, width: i32) -> Mode {
        views::mode(self.view, Size::new(width, self.height), self.depth())
    }

    fn title(&self, home: &Path) -> String {
        let path = self.folder.path();
        if let Some(shelf) = self.shelf.as_ref().filter(|s| s.kind != places::ShelfKind::Archive) {
            return shelf.kind.name().to_owned();
        }
        if path == home {
            return "Home".to_owned();
        }
        path.file_name().map_or_else(|| "/".to_owned(), |n| n.to_string_lossy().into_owned())
    }
}

pub enum Msg {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    MoveTab(usize, usize),
    /// Opens or closes the second folder.
    Two,
    /// This folder in the other half.
    Beside(PathBuf),
    /// What is chosen, copied into the other half's folder, or moved there.
    ToOther(bool),
    /// The line between the two folders was moved.
    HalvesSized,
    /// A drag rested on this folder, in the half of this side.
    Rested(PathBuf, Option<bool>),
    /// Files another window dropped on a tab: into its folder, what to do with them, where
    /// to ask, and whether they were pasted.
    Dropped(Vec<PathBuf>, PathBuf, carry::How, Point, bool),
    /// Another window's drag may have moved.
    Coming,
    /// What was dragged inside the window and dropped on a tab: into this folder, moved
    /// there or copied, or asked at this place which.
    Put(Vec<PathBuf>, PathBuf, carry::How, Point),
    /// A folder's news.
    Rows(Shown),
    /// Rows of a column beside the folder in use.
    Walked(Shown),
    Enter,
    OpenInTab,
    NewWindow(Vec<PathBuf>),
    NewWindows(Id<Modal<Files>>, Vec<PathBuf>),
    Back,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    Trash,
    DeleteAsk,
    NewFolder,
    NewFile,
    Delete(Option<Id<Modal<Files>>>, Vec<PathBuf>),
    Close(Id<Modal<Files>>),
    Renamed(PathBuf, String),
    Made(PathBuf, String, bool),
    Filter(String),
    /// News of the search with this number.
    Found(u64, crate::read::Found),
    FindText(String),
    FindEnter,
    /// What to search, and whether a key chose it.
    FindWithin(Within, bool),
    Reveal,
    Job(u64, ops::Event),
    Done(u64, ops::Summary),
    Answer(u64, Option<usize>),
    /// The sidebar, and what its places do.
    Side(places::Act),
    Usage(PathBuf, drives::Usage),
    Places(Vec<Item>, HashMap<PathBuf, PlaceKind>, Vec<bookmarks::Bookmark>),
    Peek(peek::Of, peek::Found),
    /// Something changed in a folder whose pictures show.
    Stir(PathBuf),
    Again(PathBuf),
    /// A folder's own picture, painted, then once painting it shows it.
    Painted(PathBuf, peek::Look, image::Image),
    Drawn(PathBuf, peek::Look, Picture),
    /// The picture of folders with nothing to show.
    Plain(peek::Look, Picture),
    /// How far up what has just been found in a folder has come.
    Rise(PathBuf, f32),
    /// What the desktop marks things with.
    Desk(desk::News),
    /// How far a folder that a drop would go into is open.
    Ajar(PathBuf, f32),
    /// Paler pictures of what is cut or dragged are made, then one is there.
    Paled(pale::Made),
    Pale(thumbs::Of, Picture, Size),
    /// The letters of a drag's look are drawn.
    Lettered,
    /// A look of the drag with this number; `None`: none so far, or no better one comes.
    Dressed(u32, Option<taken::Made>),
    CutOff(Vec<ops::Unfinished>),
    Offered(Id<Modal<Files>>, Option<usize>),
    Quit,
    /// The path's field says this now.
    PathText(String),
    PathEnter,
    /// Where the link in this folder leads, and whether that is for a tab of its own.
    Led(PathBuf, PathBuf, bool),
    /// A path typed or pasted, and what turned out to be there.
    Went(PathBuf, io::Result<(PathBuf, bool)>),
    Preview(PreviewEvent),
    /// The viewer, on these files.
    View(open::Way),
    ViewedWay(open::Way),
    GaveWay,
    ViewedKind(u64, Option<crate::preview::Kind>),
    Viewed(ViewerEvent),
    /// The line between the folder and the preview was moved.
    PreviewSized,
    /// Searches by name below the open folder.
    Search,
    Thumb(thumbs::Of, Option<Thumb>),
    /// The same, once painting it shows it.
    Pictured(thumbs::Of, Picture, Size),
    /// There was none of a file that has changed; nor has it changed again since.
    Unpictured(thumbs::Of),
    /// All pictures that only have to be fetched have been.
    Fetched,
    /// What was left has shown long enough.
    Late,
    Say(String),
    OpenSettings,
    /// The list of commands, or with `true` of the keys to change.
    Commands(bool),
    /// A line of that list.
    CommandPicked(usize),
    /// Ctrl and a letter on a line of it.
    CommandKey(char, usize),
    /// A button of the window that waits for a new key.
    KeyChip(usize),
    /// Shows the column in the list, or no longer.
    Column(Column),
    /// The choice of what to group by, opened here.
    GroupMenu(Point),
    ViewMenu(Point),
    ShowAs(ViewKind),
    /// An option, by its place in the table, and its new word.
    Set(usize, String),
    EditSetting(usize),
    TrashNow(Id<Modal<Files>>, Vec<PathBuf>),
    OpenWith(bool),
    Programs(actions::Programs),
    /// The row's menu, with what a look into its file found.
    RowMenu(Point, PathBuf, open::RowLooked),
    /// Runs the file, in a terminal if so.
    Run(PathBuf, bool),
    /// The question whether to run a file.
    AskRun(open::Asked),
    Allow(Id<Modal<Files>>, open::Asked),
    OpenIn(open::Program),
    ViewedProgram(PathBuf, Option<open::Program>),
    /// These with that program, which is to stay the one for this type if one is named.
    With(Vec<PathBuf>, String, Option<String>),
    Extract,
    /// The passphrase of an archive: it, where to, what of it, the word.
    Unlock(PathBuf, PathBuf, Vec<PathBuf>, String),
    /// The passphrase of an archive whose names are sealed.
    Names(PathBuf, String),
    /// Members of an archive, dragged: it, what of it, where to.
    Unpack(PathBuf, Vec<PathBuf>, PathBuf),
    AskCompress,
    Compress(Vec<PathBuf>, PathBuf, String),
    Permissions,
    Permit(u16, bool),
    Deep(bool),
    /// The window of what a file is: the marked ones, or this folder.
    AskProperties(Option<PathBuf>),
    Properties(u64, props::News),
    /// One of that window's buttons.
    PropertiesDone(Id<Modal<Files>>, usize),
    PropertiesGone,
    /// A file of an archive, taken out to be opened.
    TakenOut(Result<PathBuf, String>, bool),
    /// The permissions files have after a change.
    Modes(Vec<(PathBuf, u16)>),
    RenameRule(rename_many::Field, String),
    RenameChip(usize),
    RenamePlanned(u64, Result<Vec<ops::Renaming>, String>),
    /// Disk use of this folder.
    ShowUsage(PathBuf),
    /// News of a count, with the folders still to be read.
    Counted(u64, u32),
    Disk(Id<UsageView>, UsageEvent),
    DiskOpen(PathBuf),
    DiskTrash(PathBuf),
    DiskDelete(PathBuf),
    /// The levels below the folder that the graph of disk use shows.
    DiskLevels(u32),
    /// The list of the folder this is in, the cursor on it.
    ShowInList(PathBuf),
}

/// The folders the window works with: the user's own, or a test's.
pub struct Env {
    pub desktop: desktop::Dirs,
    pub ops: ops::Dirs,
    /// Where small pictures are kept.
    pub cache: PathBuf,
    /// Where the settings file is.
    pub settings: PathBuf,
    /// Where the session keeps what runs, network folders among it: `$XDG_RUNTIME_DIR`.
    pub runtime: PathBuf,
    /// This program, for another window of it. Read at the start: once an update has replaced
    /// the file, Linux names the running one "(deleted)".
    pub program: PathBuf,
}

impl Env {
    fn trash_folder(&self) -> PathBuf {
        self.ops.data.join("Trash/files")
    }

    fn recent_file(&self) -> PathBuf {
        self.desktop.data_home.join("recently-used.xbel")
    }
}

/// A file a preview was given, with its size and time of change.
type Previewed = Option<(PathBuf, Option<(u64, i64)>)>;

pub struct Files {
    env: Env,
    settings: Settings,
    /// The sidebar, made of the user's folders, bookmarks, drives and network folders.
    places: Vec<Item>,
    own: Vec<Item>,
    marks: Vec<bookmarks::Bookmark>,
    shares: Vec<network::Share>,
    drives: Vec<(drives::Volume, Option<drives::Usage>)>,
    /// Copies and moves cut off, waiting to be asked about.
    cut_off: Vec<ops::Unfinished>,
    tabs: Vec<Tab>,
    current: usize,
    /// What still shows, where the current tab or a half of it isn't ready to.
    before: Option<Before>,
    bar: find::Bar,
    /// The path as text, while it is written in.
    writing: Option<Writing>,
    /// Counts the searches.
    searches: u64,
    strip: Id<TabStrip>,
    status: Id<StatusLine>,
    /// The settings page, where one was opened.
    page: Option<Id<SettingsView<Files>>>,
    /// Opened for a folder: its tabs are not the ones to begin with next time.
    asked: bool,
    /// The tabs as last written down.
    kept_tabs: Tabs,
    /// The first `g` of `gg`, the first `y` of `yy` and so on.
    pending: Option<Chord>,
    /// The commands with their keys.
    keymap: Arc<Keymap>,
    command_list: Option<commands::List>,
    capture: Option<commands::Capture>,
    jobs: Vec<Job>,
    last_job: u64,
    history: ops::History,
    /// What was cut or copied, and which.
    held: HashSet<PathBuf>,
    cut: bool,
    /// Names starting with a dot are shown.
    hidden: bool,
    panes: Panes,
    /// The preview shows.
    side: bool,
    pictures: Pictures,
    pales: pale::Pales,
    peeks: Peeks,
    ajar: Vec<ajar::Ajar>,
    /// The user's folders that carry a sign, by where they are.
    known: HashMap<PathBuf, PlaceKind>,
    permissions: actions::Permissions,
    properties: Option<props::Properties>,
    /// Counts the windows, so news of one is not shown in the next.
    properties_opened: u64,
    /// The last archive listed.
    listed: inside::Listed,
    /// The passphrases of the archives whose very names are sealed, as long as the window is.
    keys: HashMap<PathBuf, std::ffi::OsString>,
    /// What was copied in an archive: the archive, and what it calls them.
    held_inside: Option<(PathBuf, Vec<PathBuf>)>,
    /// Changes of permissions asked for while one was still being made, of whatever files.
    mode_changes: VecDeque<(ops::Op, Option<(PathBuf, bool)>)>,
    renaming: Option<rename_many::RenameMany>,
    /// The file the preview or the viewer was last given, as it was then.
    previewing: Previewed,
    /// What each half's gallery shows large.
    larger: [Previewed; 2],
    open: Option<open::Open>,
    /// The question whether to run a file.
    asks_to_run: Option<Id<Modal<Files>>>,
    /// How many files were opened: what comes late is told by it.
    turn: u64,
    types: Types,
    /// The type a file's name alone gives.
    names: Types,
    thumbs: Thumbs,
    /// Set while the half not in use is drawn or scrolled.
    aside: std::cell::Cell<bool>,
    /// A right click in another column: its row, the place and when the cursor last moved.
    menu_due: Option<(PathBuf, Point, u64)>,
    counts: disk::Counts,
    cache: PathBuf,
    /// The disk use view that shows.
    viewing: Option<Id<UsageView>>,
    wearer: desk::Wearer,
    /// The accents that the folders' pictures are in.
    folder_accents: [Color; 3],
    /// A test can't ask the window whether it is going.
    #[cfg(test)]
    asked_to_quit: u32,
    folders: Folders,
    saver: Saver,
    /// Where the preview goes when it shows: beside the folder or under it.
    beside: settings::Preview,
    /// The settings and folder views as this window last had them written or read.
    written: (Settings, Folders),
    /// Where the drag over the window would be let go.
    spot: std::cell::RefCell<Option<carry::Spot>>,
    /// Where the folders of the drag really lie, as far as they were asked.
    real: std::cell::RefCell<std::collections::HashMap<PathBuf, Option<PathBuf>>>,
    #[cfg(test)]
    made_mounts: Option<Vec<u8>>,
    /// What letting go would do, for the bottom line.
    says: Option<String>,
    /// The wait to look again for another window's drag, while the bottom line says what it
    /// would do.
    looking: Option<qxtui::anim::AnimId>,
    /// The box that is drawn over what it selects, from the press on.
    band: Option<band::Band>,
    /// The folder a drag rests on, and the wait before it opens.
    rest: Option<((PathBuf, Option<bool>), qxtui::anim::AnimId)>,
    taken: taken::Taken,
}

impl Files {
    fn home(&self) -> &Path {
        &self.env.desktop.home
    }

    fn listing(&self) -> &Listing {
        &self.tab().listing
    }

    fn listing_mut(&mut self) -> &mut Listing {
        &mut self.tab_mut().listing
    }

    /// Whether `path` is cut: its row is faint until it is pasted.
    fn is_cut(&self, path: &Path) -> bool {
        self.cut && self.held.contains(path)
    }

    fn read(ui: &Ui<Self>, path: PathBuf, look: &Look) -> Folder {
        let sender = ui.sender();
        Folder::open(path, look.clone(), move |shown| sender.post(Msg::Rows(shown)))
    }

    /// The order and filter `path` is read in, from `look` and how that folder is looked at.
    fn look_at(&self, path: &Path, look: Look) -> (FolderView, Look) {
        // the trash and the recent files are lists of their own; an archive is a folder to look at
        let shelf = matches!(
            self.shelf_at(path),
            Some(places::ShelfKind::Trash | places::ShelfKind::Recent)
        );
        let mut view = self.folders.view(path, &self.settings);
        if shelf {
            (view.view, view.sort, view.descending) = (ViewKind::Details, Sort::Found, false);
        }
        let look = Look {
            sort: view.sort,
            descending: view.descending,
            folders_first: self.settings.folders_first,
            group: self.settings.group,
            hidden: self.hidden,
            ..look
        };
        // the trash shows all that was put in it
        let look = match shelf {
            true => {
                Look { hidden: true, group: crate::read::Group::None, ..Files::shelf_look(look) }
            }
            false => look,
        };
        (view, look)
    }

    fn tab_on(&self, ui: &Ui<Self>, path: PathBuf) -> Tab {
        let (view, look) = self.look_at(&path, Look::default());
        let shelf = self.new_shelf(&path);
        let sender = ui.sender();
        Tab {
            shelf,
            tree: Unfolded::new(move |shown| sender.post(Msg::Walked(shown))),
            laid: None,
            view,
            by_itself: None,
            folder: Files::read(ui, path, &look),
            listing: Listing::new(look),
            back: Vec::new(),
            forward: Vec::new(),
            usage: None,
            find: None,
            other: None,
            right: false,
            across: 1,
            width: 0,
            height: 0,
            walk: Vec::new(),
        }
    }

    /// Shows `spot` in the current tab.
    fn show(&mut self, ui: &mut Ui<Self>, spot: Spot) {
        if self.tab().folder.path() != spot.path {
            self.reread(ui, self.current, spot.path.clone());
        }
        // a search ends where its folder is left, for disk use too
        self.close_find(ui);
        if spot.usage {
            self.enter_usage(ui, &spot.path);
        } else {
            self.drop_usage(ui, self.current);
        }
    }

    /// Reads `path` for the tab at `at`, in place of what it had.
    fn reread(&mut self, ui: &mut Ui<Self>, at: usize, path: PathBuf) {
        let before = self.tabs[at].folder_listing().look.clone();
        let before = Look { filter: String::new(), ..before };
        let (mut view, look) = self.look_at(&path, before);
        // columns are a way of walking: going on keeps them
        if self.tabs[at].view.view == ViewKind::Columns && self.shelf_at(&path).is_none() {
            view.view = ViewKind::Columns;
        }
        // a tab that isn't the current one shows nothing that could go
        if at == self.current {
            self.leave();
        }
        let shelf = self.new_shelf(&path);
        let tab = &mut self.tabs[at];
        (tab.view, tab.by_itself) = (view, None);
        tab.tree.end(&tab.folder);
        let mut listing = Listing::new(look.clone());
        // going up leaves the cursor on the folder that was left, or on the one it is in
        if let Ok(below) = tab.folder.path().strip_prefix(&path) {
            let way = match tab.view.view {
                ViewKind::Tree => tab.tree.way(&path, below),
                _ => below.iter().next().map(OsStr::to_owned),
            };
            listing.seek(way.into_iter().collect());
        }
        (tab.folder, tab.listing, tab.shelf) = (Files::read(ui, path, &look), listing, shelf);
        // the bar goes with the results, but takes no more keys
        if tab.find.take().is_some() && ui.focused() == Some(self.bar.field.raw()) {
            ui.focus(self.pane());
        }
        self.load_shelf(ui, at);
        self.titles(ui);
    }

    fn open(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        let usage = self.shelf_at(&path).is_none() && self.counts(&path);
        self.go_to(ui, Spot { path, usage });
    }

    fn go_to(&mut self, ui: &mut Ui<Self>, spot: Spot) {
        let now = self.spot();
        if now == spot {
            return self.close_find(ui);
        }
        let tab = &mut self.tabs[self.current];
        tab.back.push(now);
        tab.forward.clear();
        self.show(ui, spot);
    }

    fn back(&mut self, ui: &mut Ui<Self>) {
        if self.tab().find.is_some() {
            return self.close_find(ui);
        }
        let now = self.spot();
        let tab = &mut self.tabs[self.current];
        if let Some(spot) = tab.back.pop() {
            tab.forward.push(now);
            self.show(ui, spot);
        }
    }

    fn forward(&mut self, ui: &mut Ui<Self>) {
        let now = self.spot();
        let tab = &mut self.tabs[self.current];
        if let Some(spot) = tab.forward.pop() {
            tab.back.push(now);
            self.show(ui, spot);
        }
    }

    fn side_button(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) {
        if ui.drag().is_some() || self.boxes() {
            return;
        }
        // menus and lists take no focus, so they have to be looked for
        let list = (0..ui.overlay_count()).filter_map(|n| ui.overlay_at(n)).any(|id| {
            ui.get(id.cast::<ContextMenu<Files>>()).is_some()
                || ui.get(id.cast::<Picker>()).is_some()
        });
        if list {
            return;
        }
        if let Some(over) = asked_over(ui) {
            // back from the viewer is to the folder it was opened over
            let viewed = self.open.as_ref().map(|open| WidgetId::from(open.viewer));
            if event.button == 8 && viewed == Some(over) {
                ui.close(over);
            }
            return;
        }
        // in a split window it is the half under the pointer that moves
        self.pressed_at(ui, event.x, event.y);
        self.pending = None;
        match event.button {
            8 => self.back(ui),
            _ => self.forward(ui),
        }
        self.changed(ui);
    }

    /// One step backwards in the folder for each press of Escape: the filter, the search, the
    /// marks, and with nothing left open the place one was at before.
    fn escape(&mut self, ui: &mut Ui<Self>) {
        if !self.listing().look.filter.is_empty() {
            self.filter(String::new());
        } else if self.tab().find.is_some() {
            self.close_find(ui);
        } else if self.listing().marked() {
            self.listing_mut().clear();
        } else {
            // a step that leads here would be a press that does nothing
            let now = self.spot();
            while self.tabs[self.current].back.pop_if(|spot| *spot == now).is_some() {}
            self.back(ui);
        }
    }

    fn up(&mut self, ui: &mut Ui<Self>) {
        if self.tab().find.is_some() {
            return self.close_find(ui);
        }
        // the trash and the recent files lie in no folder
        if self.tab().shelf.is_some() && !self.in_archive() {
            return;
        }
        if let Some(above) = self.tab().folder.path().parent() {
            let above = above.to_owned();
            self.open(ui, above);
        }
    }

    /// The size and the time of change of the file under the cursor.
    fn stamp(&self) -> Option<(u64, i64)> {
        let listing = self.listing();
        let facts = listing.entry(listing.cursor)?.facts?;
        Some((facts.size, facts.modified))
    }

    /// The path under the cursor, and whether it is a folder.
    fn here(&self) -> Option<(PathBuf, bool)> {
        let listing = self.listing();
        let entry = listing.entry(listing.cursor_row()?)?;
        Some((listing.shown.as_ref()?.path_of(&entry), entry.is_folder()))
    }

    /// Goes into the folder under the cursor, or opens the file there.
    fn enter(&mut self, ui: &mut Ui<Self>) {
        match self.here() {
            Some((path, true)) => {
                self.open_folder(ui, path, self.settings.opens == settings::Opens::Tab);
            }
            Some((path, false)) if self.in_archive() => self.open_member(ui, path, true),
            Some((path, false)) if inside::browsable(&path) => self.open(ui, path),
            Some((path, false)) => self.open_file(ui, path),
            None => {}
        }
    }

    /// What the middle button does with the entry it was pressed on.
    fn middle(&mut self, ui: &mut Ui<Self>) {
        match (self.settings.middle, self.here()) {
            (settings::Middle::Tab, Some((path, true))) => self.open_folder(ui, path, true),
            (settings::Middle::Tab | settings::Middle::Open, _) => self.enter(ui),
            (settings::Middle::Nothing, _) => {}
        }
    }

    /// Opens the folder under the cursor. Where a link's leads is asked off the window's thread:
    /// a disk that doesn't answer has it opened under the link's own name.
    fn open_folder(&mut self, ui: &mut Ui<Self>, path: PathBuf, in_tab: bool) {
        let listing = self.listing();
        let link = listing.entry(listing.cursor).is_some_and(|entry| entry.link);
        if link && self.settings.follow_links && !self.in_archive() {
            let (from, sender) = (self.tab().folder.path().to_owned(), ui.sender());
            std::thread::spawn(move || {
                let leads = start::in_time(path.clone(), |path| path.canonicalize().ok());
                sender.post(Msg::Led(from, leads.flatten().unwrap_or(path), in_tab));
            });
        } else if in_tab {
            self.new_tab(ui, path);
        } else {
            self.open(ui, path);
        }
    }

    /// A folder of mostly pictures is a grid where that is wished for and nobody chose
    /// otherwise for it. Its first rows tell: what comes later doesn't turn the view round.
    fn suit(&mut self, at: usize) {
        let tab = &self.tabs[at];
        if tab.by_itself.is_some() || tab.shelf.is_some() {
            return;
        }
        let listing = tab.find.as_ref().map_or(&tab.listing, |find| &find.behind);
        let Some(shown) = listing.shown.as_ref().filter(|s| s.settled || !s.is_empty()) else {
            return;
        };
        let by_itself = self.settings.grid_for_pictures
            && !matches!(tab.view.view, ViewKind::Grid | ViewKind::Gallery)
            && !self.folders.has(tab.folder.path(), &self.settings)
            && mostly_pictures(shown);
        let tab = &mut self.tabs[at];
        tab.by_itself = Some(by_itself);
        if by_itself {
            tab.view.view = ViewKind::Grid;
        }
    }

    /// What an entry is called in a view: without its ending where those are left out and the
    /// sign or picture beside the name says the same.
    fn name_of<'a>(&self, entry: &Entry<'a>) -> Cow<'a, str> {
        let name = entry.name.to_string_lossy();
        let whole = self.settings.endings || self.tab().find.is_some();
        match whole {
            true => name,
            false => without_ending(name, kind::Kind::of(entry.kind, entry.name)),
        }
    }

    fn new_tab(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.leave_all();
        let tab = self.tab_on(ui, path.clone());
        self.tabs.insert(self.current + 1, tab);
        self.current += 1;
        self.load_shelf(ui, self.current);
        if self.settings.split {
            self.add_half(ui, path);
        }
        self.titles(ui);
    }

    /// Gives each of these folders a tab after the one that shows, which stays there.
    fn open_beside_it(&mut self, ui: &mut Ui<Self>, folders: Vec<PathBuf>) {
        if folders.is_empty() {
            return;
        }
        let shown = self.current;
        for folder in folders {
            self.new_tab(ui, folder);
        }
        self.go_to_tab(shown);
        self.titles(ui);
    }

    /// The same folder again, in another order or with another filter.
    fn look(&mut self, look: Look) {
        self.leave();
        let tab = &mut self.tabs[self.current];
        tab.listing.look = look.clone();
        match (&tab.find, &tab.shelf) {
            (Some(_), _) => self.show_results(),
            (None, Some(_)) => self.show_shelf(),
            (None, None) => tab.set_look(look),
        }
    }

    fn sort_by(&mut self, sort: Sort) {
        self.leave();
        let look = self.listing_mut().sort_by(sort);
        // how results are sorted is not how the folder is
        if self.tab().find.is_some() {
            return self.show_results();
        }
        if self.tab().shelf.is_some() {
            return self.show_shelf();
        }
        let tab = &mut self.tabs[self.current];
        (tab.view.sort, tab.view.descending) = (look.sort, look.descending);
        tab.set_look(look);
        self.remember();
    }

    /// Keeps how the current folder is looked at.
    fn remember(&mut self) {
        let tab = &self.tabs[self.current];
        if tab.shelf.is_some() {
            return;
        }
        let mut view = tab.view;
        if tab.by_itself == Some(true) && !self.settings.folder_views {
            // what all folders share is not to follow from what is in this one
            view.view = self.settings.view;
        }
        self.folders.set(tab.folder.path(), view, &mut self.settings);
        self.save();
    }

    /// Writes what has changed here since the last time, and nothing else: the files may have
    /// been edited by hand or by another window.
    fn save(&mut self) {
        let now = (self.settings.clone(), self.folders.clone());
        let before = std::mem::replace(&mut self.written, now.clone());
        self.saver.save(before, now);
    }

    /// Has every tab show by the settings as they are now. `walking`: columns that were only
    /// taken along from folder to folder stay.
    fn look_again(&mut self, walking: bool) {
        self.leave_all();
        self.each_half(|app, at| {
            let before = app.tabs[at].folder_listing().look.clone();
            let (view, look) = app.look_at(app.tabs[at].folder.path(), before);
            let shown = app.tabs[at].view.view;
            let mut view = view;
            let path = app.tabs[at].folder.path();
            if walking
                && shown == ViewKind::Columns
                && !app.folders.has(path, &app.settings)
                && app.shelf_at(path).is_none()
            {
                view.view = ViewKind::Columns;
            }
            (app.tabs[at].view, app.tabs[at].by_itself) = (view, None);
            app.suit(at);
            let tab = &mut app.tabs[at];
            if tab.view.view != shown {
                (tab.listing.offset, tab.listing.reveal) = (0, true);
            }
            tab.folder_listing().look = look.clone();
            if let Some(find) = &tab.find {
                let own = &tab.listing.look;
                let found = Look {
                    sort: own.sort,
                    descending: own.descending,
                    filter: own.filter.clone(),
                    ..look.clone()
                };
                tab.listing.look = found;
                tab.listing.update(find.shown(&tab.listing.look));
            }
            tab.set_look(look);
        });
    }

    fn is_grid(&self) -> bool {
        self.tab().view.view == ViewKind::Grid
    }

    /// How close the entries of a half stand.
    fn spacing_of(&self, tab: &Tab) -> Spacing {
        // a hit in a file's contents has its line under its name, and so has what a shelf says
        // of a file
        let lines = tab.find.as_ref().is_some_and(|f| f.within == Within::Contents)
            || tab.shelf.as_ref().is_some_and(|s| s.kind != places::ShelfKind::Archive);
        let rows = self.settings.rows;
        Spacing { step: if lines || rows == settings::Rows::Roomy { 2 } else { 1 }, rows }
    }

    /// An entry up or down, over a section's heading.
    fn step_line(&mut self, down: bool, extend: bool) {
        self.step(self.tab().view.view != ViewKind::Compact, down, extend);
    }

    /// An entry to the side.
    fn step_aside(&mut self, right: bool, extend: bool) {
        self.step(self.tab().view.view == ViewKind::Compact, right, extend);
    }

    /// To the next line of the view, or along the one the cursor is on.
    fn step(&mut self, line: bool, on: bool, extend: bool) {
        let by = match line {
            true => views::beside(self.listing(), self.tab().across.unsigned_abs(), on),
            false if on => 1,
            false => -1,
        };
        self.moving().step(by, extend);
    }

    fn set_view(&mut self, view: ViewKind) {
        if self.tab().view.view == view {
            return;
        }
        self.leave();
        let tab = &mut self.tabs[self.current];
        tab.view.view = view;
        tab.by_itself = Some(false);
        // the offset counts other rows now
        (tab.listing.offset, tab.listing.reveal) = (0, true);
        self.remember();
    }

    fn toggle_grid(&mut self) {
        self.set_view(if self.is_grid() { ViewKind::Details } else { ViewKind::Grid });
    }

    /// One size up or down from the one that shows.
    fn resize_grid(&mut self, by: isize) {
        let kept = self.tab().view.grid_size;
        let Some(size) = views::resized(kept, by, self.tab().width) else {
            return;
        };
        self.leave();
        self.listing_mut().reveal = true;
        self.tabs[self.current].view.grid_size = size;
        self.remember();
    }

    fn filter(&mut self, filter: String) {
        let look = Look { filter, ..self.listing().look.clone() };
        self.leave();
        self.listing_mut().offset = 0;
        self.look(look);
    }

    /// F5: the folder is read once more, and a search is made again.
    fn read_again(&mut self, ui: &Ui<Self>) {
        self.tabs[self.current].refresh();
        self.find_changed(ui, &[]);
    }

    fn toggle_hidden(&mut self, ui: &Ui<Self>) {
        self.leave_all();
        self.hidden = !self.hidden;
        self.each_half(|app, at| {
            let hidden = app.hidden;
            let tab = &mut app.tabs[at];
            tab.folder_listing().look.hidden = hidden;
            let look = tab.folder_listing().look.clone();
            tab.set_look(look);
        });
        self.settings.hidden = self.hidden;
        self.save();
        // a search reads with or without the hidden ones
        self.find_changed(ui, &[]);
    }

    fn ask_filter(&mut self, ui: &mut Ui<Self>) {
        let said = self.listing().look.filter.clone();
        let before = said.clone();
        let asked = Prompt::new("Find in this folder", "name or *.jpg").text(&said);
        // else an emptied filter would pass for Escape, and the one before would come back
        let prompt = ui.open(asked.may_be_empty());
        ui.on(prompt, move |event| match event {
            PromptEvent::Changed(text) | PromptEvent::Submitted(text) => {
                Some(Msg::Filter(text.clone()))
            }
            PromptEvent::Cancelled => Some(Msg::Filter(before.clone())),
        });
    }

    fn terminal_here(&mut self, ui: &mut Ui<Self>) {
        if self.only_looked_into(ui) {
            return;
        }
        let dirs = &self.env.desktop;
        let done = desktop::terminal::here(dirs, self.tab().folder.path())
            .ok_or_else(|| "No terminal found".to_owned())
            .and_then(|cmd| desktop::run::detached(dirs, &cmd).map_err(|e| e.to_string()));
        if let Err(error) = done {
            ui.toast(error);
        }
    }

    fn copy_path(&mut self, ui: &mut Ui<Self>) {
        let targets = self.listing().targets();
        let said: Vec<_> = targets.iter().map(|path| path.to_string_lossy()).collect();
        if !said.is_empty() {
            ui.copy(&said.join("\n"));
        }
    }

    fn close_tab(&mut self, ui: &mut Ui<Self>, at: usize) {
        if at >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.quit(ui);
            return;
        }
        if at == self.current {
            self.leave_all();
        }
        self.drop_usage(ui, at);
        if self.swap_halves(at) {
            self.drop_usage(ui, at);
            self.swap_halves(at);
        }
        self.tabs.remove(at);
        if self.current > at || self.current == self.tabs.len() {
            self.current -= 1;
        }
        self.titles(ui);
    }

    fn titles(&mut self, ui: &mut Ui<Self>) {
        self.keep_tabs();
        // with the folder, when that shows
        if self.stays() {
            return;
        }
        if let Some(strip) = ui.get_mut(self.strip) {
            let home = &self.env.desktop.home;
            strip.set_titles(self.tabs.iter().map(|tab| tab.title(home)));
            strip.set_selected(self.current);
        }
        self.sync_bar(ui);
    }

    /// Which columns the list shows, from its head.
    fn column_menu(&mut self, ui: &mut Ui<Self>, at: Point) {
        let items = Column::ALL.map(|column| {
            let mut item = MenuItem::new(column.title(), Msg::Column(column));
            item.hint = column.is_in(&self.settings.columns).then(|| "✓".to_owned());
            item
        });
        let mut items = Vec::from(items);
        items.extend([MenuItem::separator(), MenuItem::new("Group by…", Msg::GroupMenu(at))]);
        ui.open(ContextMenu::new(items, at));
    }

    /// The views of the folder in use.
    fn view_menu(&mut self, ui: &mut Ui<Self>, at: Point) {
        let hint = self.key_hints(ui);
        let views = [
            (ViewKind::Details, "Details", Do::ListView),
            (ViewKind::Compact, "Compact", Do::CompactView),
            (ViewKind::Grid, "Grid", Do::GridView),
            (ViewKind::Columns, "Columns", Do::ColumnsView),
            (ViewKind::Gallery, "Gallery", Do::GalleryView),
            (ViewKind::Tree, "Tree", Do::TreeView),
        ];
        let items = views.map(|(view, said, what)| {
            let mut item = MenuItem::new(said, Msg::ShowAs(view));
            item.hint = hint(what);
            if self.tab().view.view == view {
                item.label = format!("✓ {said}");
            }
            item
        });
        ui.open(ContextMenu::new(items.into(), at));
    }

    fn group_menu(&mut self, ui: &mut Ui<Self>, at: Point) {
        let Some(option) = settings::OPTIONS.iter().position(|option| option.name == "group")
        else {
            return;
        };
        let items =
            <crate::read::Group as settings::Choice>::ALL.iter().map(|&(group, word, said)| {
                let mut item = MenuItem::new(said, Msg::Set(option, word.to_owned()));
                item.hint = (group == self.settings.group).then(|| "✓".to_owned());
                item
            });
        ui.open(ContextMenu::new(items.collect(), at));
    }

    /// The entries that run the row's file.
    fn run_items(&self, runs: Option<runs::Found>) -> Vec<(&'static str, Msg)> {
        let (Some(found), Some((path, _))) = (runs, self.here()) else { return Vec::new() };
        let mut items = vec![("Run", Msg::Run(path.clone(), false))];
        if found.kind.has_terminal() {
            items.push(("Run in terminal", Msg::Run(path, true)));
        }
        items
    }

    fn menu(&mut self, ui: &mut Ui<Self>, at: Point, on_row: bool, looked: open::RowLooked) {
        if self.tab().shelf.is_some() {
            return self.shelf_menu(ui, at, on_row, looked.runs);
        }
        let hint = self.key_hints(ui);
        let item = |label: &str, what: Option<Do>, msg: Msg| {
            let mut item = MenuItem::new(label, msg);
            item.hint = what.and_then(&hint);
            item
        };
        let paste = {
            let mut item = item("Paste", Some(Do::Paste), Msg::Paste);
            item.enabled = !self.held.is_empty();
            item
        };
        let items = match on_row {
            true => {
                let mut items = vec![
                    item("Open", Some(Do::Open), Msg::Enter),
                    item("Open with…", None, Msg::OpenWith(false)),
                    item("Always open with…", None, Msg::OpenWith(true)),
                    item("Open in new tab", None, Msg::OpenInTab),
                    {
                        // each row gets a window, also one that lies in another of them
                        let folders = self.listing().targets_are_folders();
                        let targets = if folders { self.listing().targets() } else { Vec::new() };
                        let msg = Msg::NewWindow(targets);
                        let mut window = item("Open in new window", None, msg);
                        window.enabled = folders;
                        window
                    },
                    MenuItem::separator(),
                    item("Cut", Some(Do::Cut), Msg::Cut),
                    item("Copy", Some(Do::Copy), Msg::Copy),
                    paste,
                    item("Copy path", Some(Do::CopyPath), Msg::CopyPath),
                    MenuItem::separator(),
                    item("Rename", Some(Do::Rename), Msg::Rename),
                    item("Compress…", None, Msg::AskCompress),
                    item("Permissions…", None, Msg::Permissions),
                    item("Properties…", Some(Do::Properties), Msg::AskProperties(None)),
                    item("Move to trash", Some(Do::Trash), Msg::Trash),
                    item("Delete for good", Some(Do::Delete), Msg::DeleteAsk),
                ];
                if let Some((path, true)) = self.here() {
                    items.insert(5, item("Open beside", None, Msg::Beside(path.clone())));
                    items.insert(6, item("Disk use", None, Msg::ShowUsage(path.clone())));
                    let mark = Msg::Side(places::Act::Mark(path));
                    items.insert(7, item("Add to the sidebar", None, mark));
                }
                if self.tab().other.is_some() {
                    let at = items.iter().position(|item| item.label == "Rename").unwrap_or(0);
                    for (said, key, msg) in halves::to_other_items().into_iter().rev() {
                        items.insert(at, item(said, Some(key), msg));
                    }
                }
                if self.tab().find.is_some() {
                    items.insert(1, item("Open its folder", Some(Do::Reveal), Msg::Reveal));
                    items.retain(|item| item.label != "Paste");
                }
                if !self.archives().is_empty() {
                    items.insert(1, item("Unpack here", None, Msg::Extract));
                }
                for (at, (said, msg)) in self.run_items(looked.runs).into_iter().enumerate() {
                    items.insert(1 + at, item(said, None, msg));
                }
                if let Some(program) = looked.program {
                    let label = format!("Open in {}", program.name);
                    items.insert(1, item(&label, None, Msg::OpenIn(program)));
                }
                items
            }
            false => vec![
                item("New folder", Some(Do::NewFolder), Msg::NewFolder),
                item("New file", Some(Do::NewFile), Msg::NewFile),
                paste,
                MenuItem::separator(),
                item(
                    "New window",
                    Some(Do::NewWindow),
                    Msg::NewWindow(vec![self.tab().folder.path().to_owned()]),
                ),
                item("Search below…", Some(Do::Search), Msg::Search),
                item("View…", Some(Do::Views), Msg::ViewMenu(at)),
                item("Group by…", None, Msg::GroupMenu(at)),
                {
                    let mut two = item("Two folders side by side", Some(Do::TwoFolders), Msg::Two);
                    if self.tab().other.is_some() {
                        two.label = "✓ Two folders side by side".to_owned();
                    }
                    two
                },
                item("Disk use", None, Msg::ShowUsage(self.tab().folder.path().to_owned())),
                item(
                    "Properties…",
                    None,
                    Msg::AskProperties(Some(self.tab().folder.path().to_owned())),
                ),
                item(
                    "Add this folder to the sidebar",
                    Some(Do::MarkFolder),
                    Msg::Side(places::Act::Mark(self.tab().folder.path().to_owned())),
                ),
                item("Back", Some(Do::Back), Msg::Back),
                item("Commands…", Some(Do::Commands), Msg::Commands(false)),
                item("Settings…", Some(Do::Settings), Msg::OpenSettings),
            ],
        };
        ui.open(ContextMenu::new(items, at));
    }

    fn set_side(&mut self, ui: &mut Ui<Self>, side: bool) {
        self.side = side;
        self.fit_side(ui);
    }

    /// Whether the half in use shows the file under the cursor large by itself.
    fn in_gallery(&self) -> bool {
        self.tab().view.view == ViewKind::Gallery && self.tab().usage.is_none()
    }

    /// Shows the side preview where it is wanted: not beside a gallery, which would show the
    /// same file twice.
    fn fit_side(&mut self, ui: &mut Ui<Self>) {
        let hidden = !self.side || self.in_gallery();
        if ui.style(self.panes.side).is_none_or(|style| style.collapsed == hidden) {
            return;
        }
        ui.set_collapsed(self.panes.side, hidden);
        // what is put away must not play or read on
        if hidden {
            ui.with(self, self.panes.side, |preview, cx| preview.clear(cx));
            self.previewing = None;
            // and keeps no keys
            if ui.focused() == Some(self.panes.side.into()) {
                match self.viewing {
                    Some(view) => ui.focus(view),
                    None => ui.focus(self.pane()),
                }
            }
        }
    }

    /// Makes the preview `by` cells larger, or smaller.
    fn resize_preview(&mut self, ui: &mut Ui<Self>, by: i32) {
        let Panes { content, halves, side, .. } = self.panes;
        let (folder, side) = (ui.rect(halves), ui.rect(side));
        let below = self.beside == settings::Preview::Below;
        let (now, other, least) =
            if below { (side.h, folder.h, LEAST_UNDER) } else { (side.w, folder.w, LEAST_BESIDE) };
        // put away, or folded for want of room
        if !self.side || now <= 0 {
            return;
        }
        let most = (now + other - least.0).max(least.1);
        // keys may come faster than frames, so the cells already asked for count
        let asked = ui.get(content).and_then(Split::held);
        let now = asked.map_or(now, |cells| cells.clamp(least.1, most));
        let cells = (now + by).clamp(least.1, most);
        Split::hold_second(ui, content, if below { BELOW } else { PREVIEW }, Some(cells));
        self.keep_preview_size(ui);
    }

    /// Remembers the size the preview's line was given.
    fn keep_preview_size(&mut self, ui: &mut Ui<Self>) {
        let cells = ui.get(self.panes.content).and_then(Split::held).unwrap_or(0);
        let cells = u32::try_from(cells).unwrap_or(0);
        if self.beside == settings::Preview::Below {
            self.settings.preview_height = cells;
        } else {
            self.settings.preview_width = cells;
        }
        self.save();
    }

    fn toggle_side(&mut self, ui: &mut Ui<Self>) {
        if self.in_gallery() {
            ui.toast("The gallery shows the file large already");
            return;
        }
        let side = !self.side;
        self.set_side(ui, side);
        self.settings.preview = if side { self.beside } else { settings::Preview::Off };
        self.save();
    }

    /// Has the preview follow the cursor. While the viewer is open it is the other way round.
    fn follow(&mut self, ui: &mut Ui<Self>) {
        if (!self.side || self.in_gallery()) && self.open.is_none() {
            return;
        }
        // of the folder that shows it shows the right one still
        if self.open.is_none() && self.stays() {
            return;
        }
        // what is in an archive is not on the disk to be shown
        let now = self.here().map(|(path, _)| (path, self.stamp())).filter(|_| !self.in_archive());
        let changed = matches!((&self.previewing, &now),
            (Some(was), Some(now)) if was.0 == now.0 && was.1 != now.1);
        let moved = self.previewing.as_ref().map(|was| &was.0) != now.as_ref().map(|is| &is.0);
        self.previewing = now.clone();
        if self.open.is_some() {
            if let Some((path, _)) = now.filter(|_| changed) {
                self.view_again(ui, &path);
            }
            return;
        }
        let near = moved.then(|| self.beside_cursor());
        ui.with(self, self.panes.side, |preview, cx| match now {
            None => preview.clear(cx),
            Some((path, _)) => {
                preview.show(cx, &path);
                if changed {
                    preview.look_again(cx);
                }
                if let Some(near) = near {
                    preview.ahead(cx, &near);
                }
            }
        });
    }

    /// The videos the cursor is likely to go to next, the likeliest first: they take long to
    /// start. Anything else ready early would flash by when the keys pass it.
    fn beside_cursor(&self) -> Vec<PathBuf> {
        let listing = self.listing();
        let (Some(at), Some(shown)) = (listing.cursor_row(), listing.shown.as_ref()) else {
            return Vec::new();
        };
        let near = [Some(at + 1), at.checked_sub(1), Some(at + 2)];
        let near = near.into_iter().flatten().filter_map(|at| listing.entry(at));
        let is_video = |entry: &Entry<'_>| Category::of(entry.kind, entry.name) == Category::Video;
        near.filter(is_video).map(|entry| shown.path_of(&entry)).collect()
    }

    fn previewed(&mut self, ui: &mut Ui<Self>, event: PreviewEvent) {
        match event {
            PreviewEvent::Step(by) => self.moving().step(by as isize, false),
            PreviewEvent::Close => ui.focus(self.pane()),
            PreviewEvent::Quit => self.quit(ui),
            PreviewEvent::Whole => {
                if let Some((path, _)) = self.here() {
                    self.view_file(ui, path);
                }
            }
            PreviewEvent::Shown(_)
            | PreviewEvent::Failed
            | PreviewEvent::Filled(_)
            | PreviewEvent::Light(_)
            | PreviewEvent::Left { .. } => {}
        }
    }

    /// Takes in what was found in a folder; the first pictures of one that shows without come up
    /// softly, unless the theme holds things still.
    fn peeked(&mut self, ui: &mut Ui<Self>, of: peek::Of, found: peek::Found) {
        let first = self.peeks.made(&of, found);
        if !first || self.before.is_some() || ui.theme().shapes.glide == 0 {
            return;
        }
        if let Some(held) = self.peeks.held.get_mut(&of.path) {
            held.rise = 0.0;
            let up = Transition { duration: RISE, easing: Easing::OutCubic, ..Default::default() };
            ui.animate(0.0, 1.0, up, move |up| Msg::Rise(of.path.clone(), up));
        }
    }

    /// How large the tile of a file is, by the half that shows its folder.
    fn tile_of(&self, path: &Path) -> Option<settings::GridSize> {
        let used = self.tabs[self.current].right;
        let halves = [used, !used].into_iter().map(|right| self.half(right));
        let tiles = halves.filter_map(|half| {
            Some((half.mode().tiles()?, path.parent() == Some(half.folder.path())))
        });
        // one that was found below it is in neither
        tiles.min_by_key(|&(_, own)| !own).map(|(tile, _)| tile)
    }

    /// Shows the small picture of a file; where there is none any more, the one from before the
    /// file changed stays a moment, for it may only be half written.
    fn pictured(&mut self, ui: &mut Ui<Self>, of: thumbs::Of, thumb: Option<Thumb>) {
        if let Some(thumb) = thumb {
            let size = thumb.size;
            let cells = self
                .tile_of(&of.0)
                .map_or(Size::new(0, 0), |tile| views::file_covers(size, tile, ui.cell_pixels()));
            let then = move |picture| Msg::Pictured(of, picture, size);
            ui.picture_then(thumb.still(), cells, then);
        } else if self.pictures.failed(of.clone()) {
            ui.after(UNPICTURED, move || Msg::Unpictured(of.clone()));
        }
    }

    /// Looks into a folder again a moment after something changed in it, so that a file being
    /// written doesn't have it read over and over.
    fn stirred(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        if self.peeks.held.contains_key(&path) {
            ui.after(AGAIN, move || Msg::Again(path.clone()));
        }
    }

    /// Puts the desktop's accents on, and says whether the folders' pictures are to go along: each
    /// is painted anew for that, so they get there in larger steps.
    fn wear(&mut self, ui: &mut Ui<Self>, news: desk::News) -> bool {
        self.wearer.take(ui, news, Msg::Desk);
        let now = shade::all(ui.theme()).map(Color::to_rgb);
        let channels = |all: [Color; 3]| all.into_iter().flat_map(|c| [c.r(), c.g(), c.b()]);
        let seen = channels(self.folder_accents.map(Color::to_rgb));
        let differ = seen.zip(channels(now)).map(|(a, b)| a.abs_diff(b));
        let near = if self.wearer.is_fading() { FOLDER_STEP } else { 0 };
        let goes = differ.max().is_some_and(|most| most > near);
        if goes {
            self.folder_accents = now;
        }
        goes
    }

    /// The colours of a folder's picture that is so far `open`, as they are for now.
    fn tones(&self, theme: &Theme, known: Option<PlaceKind>, open: f32) -> Tones {
        Tones::of(folder_art::holds(known).accent_of(self.folder_accents), theme, open)
    }

    /// Paints what the listing or the path changed.
    fn changed(&mut self, ui: &mut Ui<Self>) {
        self.settle(ui);
        self.fit_halves(ui);
        self.sync_writing(ui);
        self.sync_usage(ui);
        // a card stays with the graph it is of
        for (at, tab) in self.tabs.iter_mut().enumerate() {
            if at != self.current {
                let other = tab.other.as_deref_mut().and_then(|other| other.usage.as_mut());
                [tab.usage.as_mut(), other].into_iter().flatten().for_each(|u| u.close_card(ui));
            }
        }
        // a tab of one side may follow one of the other
        let other = self.panes.folder[usize::from(!self.sides().right)];
        if ui.focused() == Some(other.raw()) {
            ui.focus(self.pane());
        }
        self.fit_side(ui);
        self.show_large(ui);
        // the cursor of a list nobody sees has nothing to preview
        if self.tab().usage.is_none() {
            self.follow(ui);
        }
        self.status(ui);
        ui.invalidate_all();
    }

    fn status(&mut self, ui: &mut Ui<Self>) {
        // with the folder, when that shows
        if self.stays() {
            return;
        }
        let listing = self.listing();
        let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let usage = self.tab().usage.is_some();
        // the rings have no search and no rows of their own to count
        let found = self.find_said();
        let mut said =
            found.clone().unwrap_or_else(|| format!(" {}", count(listing.len(), "item")));
        if usage {
            said = " Disk use".to_owned();
            if let Some(at) = self.shows_old() {
                let when = format::date(at, SystemTime::now());
                said.push_str(&format!(" · as counted {when}, counting anew"));
            }
        }
        if let Some(shown) = listing.shown.as_ref().filter(|_| !usage) {
            if found.is_none() && matches!(shown.state, State::Reading) {
                said += " · reading…";
            }
            // the rows stay as they were last seen, so nothing else would tell
            if found.is_none() && matches!(shown.state, State::Gone) {
                said += " · this folder is gone, and comes back when it is there again";
            }
            if shown.filtered > 0 {
                said += &format!(" · “{}” leaves out {}", listing.look.filter, shown.filtered);
            }
            if shown.hidden > 0 {
                said += &format!(" · {} hidden", shown.hidden);
            }
        }
        let picked = listing.picked_count();
        if picked > 0 && !usage {
            said += &format!(" · {picked} selected");
            // folders alone have no size to tell
            let bytes = listing.picked_bytes();
            if bytes > 0 {
                said += &format!(", {}", format::size(bytes));
            }
        }
        for job in &self.jobs {
            said += &format!("   {}", job.said());
        }
        if let Some(says) = &self.says {
            said = format!(" {says}");
        }
        let details = self.details();
        if let Some(line) = ui.get_mut(self.status) {
            (line.said, line.details) = (said, details);
        }
    }

    /// What the bottom line says of the entry under the cursor, what matters most first.
    fn details(&self) -> Vec<String> {
        let listing = self.listing();
        let hides = !self.settings.cursor_details
            || self.tab().usage.is_some()
            || listing.picked_count() > 1;
        let entry = listing.cursor_row().filter(|_| !hides).and_then(|at| listing.entry(at));
        let Some(entry) = entry else { return Vec::new() };
        let mut said = Vec::new();
        if let Some(facts) = entry.facts {
            if !entry.is_folder() {
                said.push(format::size(facts.size));
            }
            if let Ok(since) = u64::try_from(facts.modified)
                && since > 0
            {
                let time = SystemTime::UNIX_EPOCH + Duration::from_nanos(since);
                said.push(format::date(time, SystemTime::now()));
            }
        }
        said.push(kind::Kind::of(entry.kind, entry.name).word().to_owned());
        if entry.link {
            said.push("Link".to_owned());
        }
        if let Some(facts) = entry.facts.filter(|facts| facts.mode & 0o777 != 0) {
            said.push(views::permissions(facts.mode));
        }
        said
    }

    /// The keys of QxFiles, with the arrows and the usual chords beside them.
    fn key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        if self.path_escape(ui, key) {
            return true;
        }
        // the arrow down leaves the words for what they found
        if key.key == Key::Down && ui.focused() == Some(self.bar.field.raw()) {
            self.pending = None;
            ui.focus(self.pane());
            let at = self.listing().cursor;
            if at < self.listing().len() {
                self.listing_mut().point(at);
            }
            return true;
        }
        self.command_key(ui, key)
    }

    fn turn_tab(&mut self, ui: &mut Ui<Self>, by: usize) {
        self.go_to_tab((self.current + by) % self.tabs.len());
        self.titles(ui);
    }

    fn go_to_tab(&mut self, at: usize) {
        if at != self.current {
            self.leave_all();
            self.current = at;
        }
    }
}

impl App for Files {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Tab(at) => self.go_to_tab(at.min(self.tabs.len() - 1)),
            Msg::CloseTab(at) => self.close_tab(ui, at),
            Msg::NewTab => {
                let path = self.home().to_owned();
                self.new_tab(ui, path);
            }
            Msg::MoveTab(from, to) => {
                if from < self.tabs.len() && to < self.tabs.len() {
                    let tab = self.tabs.remove(from);
                    self.tabs.insert(to, tab);
                    self.current = to;
                    self.titles(ui);
                }
            }
            Msg::Two => self.toggle_two(ui),
            Msg::Beside(path) => self.open_beside(ui, path),
            Msg::ToOther(moving) => self.send_across(ui, moving),
            Msg::HalvesSized => self.keep_halves_size(ui),
            Msg::Rested(path, side) => self.rested(ui, path, side),
            Msg::Dropped(sources, into, how, at, pasted) => {
                self.take_files(ui, sources, into, how, at, pasted);
            }
            Msg::Coming => self.coming_due(ui),
            Msg::Put(sources, into, how, at) => self.drop_carried(ui, sources, into, how, at),
            Msg::Rows(shown) => {
                // two halves on one folder each have their own reading of it
                let mut shown = Some(shown);
                self.each_half(|app, at| {
                    let tab = &mut app.tabs[at];
                    if let Some(shown) = shown.take_if(|shown| tab.folder.sent(shown)) {
                        // the trash or the list of recent files changed
                        if tab.shelf.is_some() {
                            app.load_shelf(ui, at);
                        } else {
                            tab.update(shown);
                            app.suit(at);
                        }
                    }
                });
                self.open_menu_due(ui);
                self.seek_neighbours(ui);
            }
            Msg::Walked(shown) => {
                let mut shown = Some(shown);
                self.each_half(|app, at| {
                    app.tabs[at].walk.iter_mut().for_each(|held| held.take(&mut shown));
                    app.unfolded(ui, at, &mut shown);
                });
            }
            Msg::Enter => self.enter(ui),
            Msg::OpenInTab => {
                if let Some((path, true)) = self.here() {
                    self.open_folder(ui, path, true);
                }
            }
            Msg::NewWindow(folders) => self.new_windows(ui, folders),
            Msg::NewWindows(asked, folders) => {
                ui.close(asked);
                self.start_windows(ui, &folders);
            }
            Msg::Back => self.back(ui),
            Msg::Cut => self.hold(ui, true),
            Msg::Copy => self.hold(ui, false),
            Msg::Paste => self.paste(ui),
            Msg::CopyPath => self.copy_path(ui),
            Msg::Rename => self.rename(ui),
            Msg::Trash => self.trash(ui),
            Msg::DeleteAsk => self.delete(ui),
            Msg::NewFolder => self.make(ui, true),
            Msg::NewFile => self.make(ui, false),
            Msg::Delete(modal, paths) => {
                if let Some(modal) = modal {
                    ui.close(modal);
                }
                self.listing_mut().clear();
                self.start(ui, ops::Op::Delete(paths));
            }
            Msg::Close(modal) => ui.close(modal),
            Msg::Renamed(from, new) => self.renamed(ui, from, new),
            Msg::Made(into, name, folder) => self.made(ui, &into, &name, folder),
            Msg::Filter(filter) => self.filter(filter),
            Msg::Found(number, found) => self.found(number, found),
            Msg::FindText(text) => self.find_text(text),
            Msg::FindEnter => {
                ui.focus(self.pane());
                if self.tab().find.as_ref().is_some_and(|find| find.done(self.listing())) {
                    self.enter(ui);
                }
            }
            Msg::FindWithin(within, by_key) => {
                self.open_find(ui, within);
                // a click hands the keyboard back to the field; the arrows go on choosing
                if by_key {
                    ui.focus(self.bar.within);
                }
                self.changed(ui);
            }
            Msg::Reveal => match self.here() {
                Some((path, _)) if self.tab().shelf.is_some() => self.reveal(ui, &path),
                _ => self.reveal_in_folder(ui),
            },
            Msg::Job(id, event) => self.job_news(ui, id, event),
            Msg::Done(id, summary) => self.job_done(ui, id, summary),
            Msg::Answer(id, chip) => self.answer(ui, id, chip),
            Msg::Side(msg) => self.side(ui, msg),
            Msg::Usage(at, usage) => {
                for drive in &mut self.drives {
                    if drive.0.mounted.as_ref() == Some(&at) {
                        drive.1 = Some(usage);
                    }
                }
                self.arrange_places();
            }
            Msg::Places(own, known, marks) => {
                (self.known, self.own, self.marks) = (known, own, marks);
                self.arrange_places();
            }
            Msg::CutOff(jobs) => {
                self.cut_off = jobs;
                // whoever looks at a picture is asked no questions about copies
                if !self.is_only_viewer() {
                    self.offer(ui);
                }
            }
            Msg::Offered(modal, chip) => self.offered(ui, modal, chip),
            Msg::Quit => ui.quit(),
            Msg::PathText(text) => self.path_text(ui, text),
            Msg::PathEnter => self.path_enter(ui),
            Msg::Led(from, path, in_tab) => {
                // unless another folder was opened meanwhile
                match self.tab().folder.path() == from {
                    true if in_tab => self.new_tab(ui, path),
                    true => self.open(ui, path),
                    false => {}
                }
            }
            Msg::Went(path, found) => self.went(ui, &path, found),
            Msg::Say(said) => ui.toast(said),
            Msg::OpenSettings => self.open_settings(ui),
            Msg::Commands(changing) => self.open_commands(ui, changing),
            Msg::CommandPicked(item) => self.command_picked(ui, item),
            Msg::CommandKey(ch, row) => self.command_list_key(ui, ch, row),
            Msg::KeyChip(chip) => self.key_chip(ui, chip),
            Msg::GroupMenu(at) => self.group_menu(ui, at),
            Msg::ViewMenu(at) => self.view_menu(ui, at),
            Msg::ShowAs(view) => self.set_view(view),
            Msg::Column(column) => {
                let at = settings::OPTIONS.iter().position(|option| option.name == "columns");
                let word = column.toggled(&self.settings.columns);
                if let Some(at) = at {
                    self.set(ui, at, &word);
                }
                let columns = &self.settings.columns;
                if column.is_in(columns) && !column.is_shown(columns, self.tab().width) {
                    ui.toast(format!("No room for the {} column here", column.title()));
                }
            }
            Msg::OpenWith(always) => self.open_with(ui, always),
            Msg::Programs(found) => self.pick_program(ui, found),
            Msg::Run(path, terminal) => self.run_file(ui, path, terminal),
            Msg::AskRun(asked) => self.ask_run(ui, asked),
            Msg::Allow(modal, asked) => {
                ui.close(modal);
                self.allowed(ui, asked);
            }
            Msg::RowMenu(at, path, looked) => {
                // the cursor may have left meanwhile
                if self.open.is_none() && self.here().is_some_and(|(here, _)| here == path) {
                    self.menu(ui, at, true, looked);
                }
            }
            Msg::OpenIn(program) => {
                let paths = self.listing().targets();
                self.open_in(ui, program, paths);
            }
            Msg::ViewedProgram(path, program) => self.viewed_program(ui, &path, program),
            Msg::With(paths, id, always) => self.with_program(ui, paths, id, always),
            Msg::Extract => self.extract_here(ui),
            Msg::Unlock(archive, into, only, word) => {
                let passphrase = Some(word.into());
                self.start(ui, crate::ops::Op::Extract { archive, into, only, passphrase });
            }
            Msg::Names(archive, word) => {
                self.keys.insert(archive, word.into());
                self.load_shelves(ui);
            }
            Msg::Unpack(archive, only, into) => self.unpack(ui, archive, only, into),
            Msg::AskCompress => self.ask_compress(ui),
            Msg::Compress(sources, folder, name) => self.compress(ui, sources, &folder, &name),
            Msg::Permissions => self.open_permissions(ui),
            Msg::AskProperties(folder) => self.open_properties(ui, folder),
            Msg::Properties(number, news) => self.properties_news(ui, number, news),
            Msg::PropertiesDone(window, chip) => self.properties_done(ui, window, chip),
            Msg::PropertiesGone => self.properties = None,
            Msg::TakenOut(Ok(path), true) => self.open_taken(ui, path),
            Msg::TakenOut(Ok(path), false) => self.view_file(ui, path),
            Msg::TakenOut(Err(error), _) => {
                ui.toast(error);
            }
            Msg::Permit(bit, on) => self.permit(ui, bit, on),
            Msg::Deep(deep) => self.set_deep(deep),
            Msg::Modes(modes) => self.modes_are(modes),
            Msg::RenameRule(field, text) => self.rename_rule(ui, field, text),
            Msg::RenameChip(chip) => self.rename_chip(ui, chip),
            Msg::RenamePlanned(serial, plan) => self.rename_planned(serial, plan),
            Msg::ShowUsage(path) => self.show_usage(ui, path),
            Msg::Counted(id, left) => self.counted(ui, id, left),
            Msg::Disk(view, event) => self.disk_event(ui, view, event),
            Msg::DiskOpen(path) => self.disk_open(ui, path),
            Msg::DiskTrash(path) => self.disk_trash(ui, path),
            Msg::DiskDelete(path) => self.disk_delete(ui, path),
            Msg::DiskLevels(levels) => self.disk_levels(ui, levels),
            Msg::ShowInList(path) => self.reveal(ui, &path),
            Msg::Set(at, word) => self.set(ui, at, &word),
            Msg::EditSetting(at) => self.edit_setting(ui, at),
            Msg::TrashNow(modal, paths) => {
                ui.close(modal);
                self.listing_mut().clear();
                self.start(ui, ops::Op::Trash(paths));
            }
            Msg::Preview(event) => self.previewed(ui, event),
            Msg::View(way) => self.view(ui, way),
            Msg::ViewedWay(way) => self.viewed_way(ui, way),
            Msg::GaveWay => self.gave_way(ui),
            Msg::ViewedKind(turn, kind) => self.viewed_kind(ui, turn, kind),
            Msg::Viewed(event) => self.viewed(ui, event),
            Msg::PreviewSized => self.keep_preview_size(ui),
            Msg::Search => self.open_find(ui, Within::Names),
            Msg::Thumb(of, thumb) => self.pictured(ui, of, thumb),
            Msg::Pictured(of, picture, size) => {
                self.pales.stale(&of.0);
                self.pictures.made(of, Some((picture, size)));
            }
            Msg::Unpictured(of) => self.pictures.gone(&of),
            Msg::Fetched if self.before.is_none() => return,
            Msg::Lettered => return,
            Msg::Paled(made) => return self.paled(ui, made),
            Msg::Pale(of, picture, size) => self.pale_came(&of, picture, size),
            Msg::Ajar(path, open) => self.swung(&path, open),
            Msg::Dressed(turn, made) => return self.dressed(ui, turn, made),
            Msg::Fetched => {}
            Msg::Late => self.go_over(ui),
            Msg::Peek(of, found) => self.peeked(ui, of, found),
            Msg::Stir(path) => self.stirred(ui, path),
            Msg::Again(path) => self.peeks.again(&path),
            Msg::Painted(path, look, image) => {
                let still = Still::pixels(look.size, Format::Rgba, image.rgba);
                let cells = views::folder_covers(look.size, ui.cell_pixels());
                let then = move |picture| Msg::Drawn(path.clone(), look, picture);
                ui.picture_then(still, cells, then);
            }
            Msg::Drawn(path, look, picture) => {
                self.peeks.painted(&path, look, picture, self.before.is_some());
            }
            Msg::Plain(look, picture) => {
                let now = self.tones(ui.theme(), look.known, look.opened());
                self.peeks.plain_came(look, picture, now);
            }
            Msg::Desk(news) => {
                if !self.wear(ui, news) {
                    return;
                }
            }
            Msg::Rise(path, up) => {
                if let Some(held) = self.peeks.held.get_mut(&path) {
                    held.rise = up;
                }
            }
        }
        self.band_anew(ui);
        self.changed(ui);
    }

    fn mouse_preview(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        // the side buttons go back and forward wherever the pointer is, and no widget hears
        // of them, so that none takes one for a click
        if matches!(event.button, 8 | 9) {
            if event.kind == MouseKind::Press {
                self.side_button(ui, event);
            }
            return true;
        }
        if event.kind != MouseKind::Press {
            return false;
        }
        self.path_pressed(ui, event);
        self.pressed_at(ui, event.x, event.y);
        self.pressed_large(ui, event)
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        if self.band_key(ui, key) {
            return true;
        }
        if self.capture_key(ui, key) {
            return true;
        }
        // a held Escape would run through the whole history; and the modifier keys, which come
        // with the asking for repeats, mean nothing alone
        if matches!(key.key, Key::Shift | Key::Ctrl | Key::Alt)
            || (key.key == Key::Escape && key.kind == KeyKind::Repeat)
        {
            return true;
        }
        self.path_key(ui, key);
        // the half not in use hears no key, and its card must not lie over what one brings up
        self.let_go_cards(ui);
        // a window made small folds the preview away, and what is not to be seen keeps no keys
        let side = ui.rect(self.panes.side);
        if ui.focused() == Some(self.panes.side.into()) && (side.w <= 0 || side.h <= 0) {
            ui.focus(self.pane());
        }
        // Tab goes over to the other half from the list or the rings, before it moves the keys
        // on as it does elsewhere
        let in_half =
            [Some(self.pane().into()), self.viewing.map(Into::into)].contains(&ui.focused());
        if matches!(key.key, Key::Tab | Key::BackTab) && self.tab().other.is_some() && in_half {
            self.turn_half(ui);
            self.changed(ui);
            return true;
        }
        self.rename_key(ui, key)
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if self.key(ui, key) {
            self.changed(ui);
        }
    }

    fn on_paste(&mut self, ui: &mut Ui<Self>, text: &str) -> bool {
        self.path_paste(ui, text)
    }

    fn focus_changed(&mut self, ui: &mut Ui<Self>, _to: Option<WidgetId>) {
        self.path_left(ui);
    }
}

/// The dialog or viewer that has the keys. A toast is an overlay too, and takes none.
fn asked_over(ui: &Ui<Files>) -> Option<WidgetId> {
    overlay_of(ui, ui.focused())
}

/// What over the window `at` lies in, if it is not in the window itself.
fn overlay_of(ui: &Ui<Files>, mut at: Option<WidgetId>) -> Option<WidgetId> {
    while let Some(id) = at {
        if (0..ui.overlay_count()).any(|n| ui.overlay_at(n) == Some(id)) {
            return at;
        }
        at = ui.parent(id);
    }
    None
}

/// What the sidebar can show without looking at the disk.
fn first_places(env: &Env) -> Vec<Item> {
    let home = env.desktop.home.clone();
    vec![
        Item::Head("PLACES"),
        place("Home".to_owned(), home, (Sign::Home, "⌂", |theme| theme.accent)),
        recent_place(&env.desktop),
        trash_place(&env.ops.data),
    ]
}

type PlaceLook = (Sign, &'static str, sidebar::Tint);

fn place(name: String, path: PathBuf, (sign, letter, tint): PlaceLook) -> Item {
    Item::Place { name, path, sign, letter, tint, full: None, role: Role::Folder }
}

fn recent_place(dirs: &desktop::Dirs) -> Item {
    Item::Place {
        name: "Recent".to_owned(),
        path: dirs.data_home.join("recently-used.xbel"),
        sign: Sign::Clock,
        letter: "◷",
        tint: sidebar::QUIET,
        full: None,
        role: Role::Recent,
    }
}

fn trash_place(data: &Path) -> Item {
    Item::Place {
        name: "Trash".to_owned(),
        path: data.join("Trash/files"),
        sign: Sign::Delete,
        letter: "×",
        tint: sidebar::QUIET,
        full: None,
        role: Role::Trash,
    }
}

/// How the user's own folders look beside the folder and in its list; `None` for the plain ones.
fn place_look(kind: PlaceKind) -> Option<PlaceLook> {
    Some(match kind {
        PlaceKind::Home => (Sign::Home, "⌂", |theme| theme.accent),
        PlaceKind::Documents => (Sign::Text, "≡", |theme| Kind::Text.colour(theme)),
        PlaceKind::Downloads => (Sign::Download, "↓", |theme| match shade::several(theme) {
            true => theme.accent,
            false => theme.success,
        }),
        PlaceKind::Pictures => (Sign::Picture, "▨", |theme| Kind::Picture.colour(theme)),
        PlaceKind::Music => (Sign::Music, "♪", |theme| Kind::Sound.colour(theme)),
        PlaceKind::Videos => (Sign::Film, "▶", |theme| match shade::several(theme) {
            true => Kind::Video.colour(theme),
            false => theme.danger,
        }),
        _ => return None,
    })
}

/// The user's folders. Looks at each, and one may be on a mount that is gone.
fn places(dirs: &desktop::Dirs, data: &Path) -> Vec<Item> {
    let folder = (Sign::Folder, "■", sidebar::QUIET);
    let mut items = vec![Item::Head("PLACES")];
    for found in desktop::places::places(dirs) {
        let look = place_look(found.kind).unwrap_or(folder);
        let name = found.name.to_string_lossy().into_owned();
        items.push(place(name, found.path, look));
    }
    items.push(recent_place(dirs));
    items.push(trash_place(data));
    items
}

/// The user's folders that carry a sign.
fn known(dirs: &desktop::Dirs) -> HashMap<PathBuf, PlaceKind> {
    let places = desktop::places::places(dirs).into_iter();
    let signed = places.filter(|place| folder_art::signed(place.kind));
    signed.map(|place| (place.path, place.kind)).collect()
}

/// Under a previewed file's name: "3.0 kB · Today 12:44 · Picture".
fn detail(facts: &crate::preview::Facts) -> String {
    // a folder's size is its list's, and its name's ending says nothing
    let folder = facts.mime == "inode/directory";
    let mut said = Vec::new();
    if !folder {
        said.push(format::size(facts.size));
    }
    if let Some(time) = facts.modified {
        said.push(format::date(time, std::time::SystemTime::now()));
    }
    let of = if folder { crate::read::Kind::Folder } else { crate::read::Kind::File };
    let kind = facts.path.file_name().map(|name| kind::Kind::of(of, name));
    said.extend(kind.map(|kind| kind.word().to_owned()));
    said.join(" · ")
}

/// From a change in a shown folder to looking into it again.
const AGAIN: Duration = Duration::from_secs(1);

/// By how much of 255 the accent changes before the folders' pictures are painted in it again.
const FOLDER_STEP: u8 = 6;

/// How long a file that has changed may be without a picture before it loses the one it had.
const UNPICTURED: Duration = Duration::from_secs(1);

/// How long what is found in a folder takes to come up.
const RISE: Duration = Duration::from_millis(280);

type MimeDb = Arc<OnceLock<desktop::mime::MimeDb>>;

/// Tells a file's type; the database is read by whoever asks first, off the window's thread.
fn types(dirs: &desktop::Dirs, db: &MimeDb) -> Types {
    let (dirs, db) = (dirs.clone(), Arc::clone(db));
    Arc::new(move |path: &Path| db.get_or_init(|| desktop::mime::MimeDb::load(&dirs)).of(path))
}

/// Tells a file's type by its name alone: for looking through a folder, where opening each file
/// whose name says nothing would take long.
fn types_by_name(dirs: &desktop::Dirs, db: &MimeDb) -> Types {
    let (dirs, db) = (dirs.clone(), Arc::clone(db));
    Arc::new(move |path: &Path| {
        let db = db.get_or_init(|| desktop::mime::MimeDb::load(&dirs));
        let name = path.file_name().and_then(|name| db.of_name(name));
        name.unwrap_or("application/octet-stream").to_owned()
    })
}

/// Puts the preview under the folder or beside it, at the size its line was left there. Until it
/// is dragged they get half each, so that a small window keeps its names; a large one gives the
/// folder the rest.
fn place_preview(ui: &mut Ui<Files>, panes: Panes, said: &Settings, at: settings::Preview) {
    let below = at == settings::Preview::Below;
    let (least, usual, chosen) = if below {
        (LEAST_UNDER, BELOW, said.preview_height)
    } else {
        (LEAST_BESIDE, PREVIEW, said.preview_width)
    };
    if let Some(split) = ui.get_mut(panes.content) {
        (split.min_first, split.min_second) = least;
    }
    Split::set_stacked(ui, panes.content, below);
    let chosen = i32::try_from(chosen).ok().filter(|&cells| cells > 0);
    Split::hold_second(ui, panes.content, usual, chosen);
}

/// Whether pictures and videos are what a folder is for, by a few hundred of its rows.
fn mostly_pictures(shown: &Shown) -> bool {
    let rows = shown.iter().step_by(shown.len() / 500 + 1);
    let seen = rows.len();
    let kinds = rows.map(|entry| kind::Kind::of(entry.kind, entry.name));
    let pictures = kinds.filter(|kind| matches!(kind, kind::Kind::Picture | kind::Kind::Video));
    let pictures = pictures.count();
    pictures >= 4 && pictures * 3 >= seen * 2
}

/// `name` without its ending, where that is what tells the `kind`.
fn without_ending(name: Cow<'_, str>, kind: kind::Kind) -> Cow<'_, str> {
    use kind::Kind::{Broken, File, Folder, Special};
    if matches!(kind, Broken | File | Folder | Special) {
        return name;
    }
    let Some(at) = name.rfind('.').filter(|&at| at > 0) else { return name };
    // "x.tar.gz" has two of them
    let at = name[..at].strip_suffix(".tar").filter(|left| !left.is_empty()).map_or(at, str::len);
    match name {
        Cow::Borrowed(name) => Cow::Borrowed(&name[..at]),
        Cow::Owned(mut name) => {
            name.truncate(at);
            Cow::Owned(name)
        }
    }
}

/// The rows a path has over a folder: the second keeps the folder's own head off it.
fn path_rows(rows: settings::Rows) -> i32 {
    if rows == settings::Rows::Tight { 1 } else { 2 }
}

/// The window, without a terminal yet.
fn build(ui: &mut Ui<Files>, env: Env, begin: impl Into<Begin>) -> Files {
    // repeats are told apart only where releases are asked for
    ui.key_releases(true);
    let loaded = Settings::load(&env.settings);
    let said = loaded.settings;
    format::set_style(said.sizes, said.dates);
    if let Some(problem) = loaded.problems.first() {
        ui.toast(format!("Settings: {problem}"));
    }
    ui.accept_drops(true);
    ui.offer_file_drags(true);
    let page = ui.root(Container::column());
    let mut tabs = TabStrip::new(Vec::<String>::new());
    (tabs.closable, tabs.addable, tabs.movable) = (true, true, true);
    let posts = ui.sender();
    let looks = ui.sender();
    let over = move |app: &Files, drag: &Drag, tab| {
        let effect = app.over_tab(drag, tab);
        // the strip is told nothing it could say this with
        if effect != DropEffect::None && drag.offer().is_some() {
            looks.post(Msg::Coming);
        }
        effect
    };
    let tabs = tabs.takes_on_tabs(over, move |app: &mut Files, drag, tab, _| {
        if let Some(msg) = app.tab_drop(drag, tab) {
            posts.post(msg);
        }
    });
    let strip = ui.add(page, tabs.height(1));
    let path_rows = path_rows(said.rows);
    let page_path = ui.add(page, PathBar::default().height(path_rows));
    let bar = find::Bar::new(ui, page);
    let split = ui.add(page, Split::new(0.2).grow(1.0));
    let (_, content) = Split::panes(ui, split, Sidebar::default(), Split::new(0.5));
    let db = MimeDb::default();
    let by_name = types_by_name(&env.desktop, &db);
    let names = by_name.clone();
    let types = types(&env.desktop, &db);
    let thumbs = Thumbs::new(&env.cache);
    let mut preview = Preview::new(Arc::clone(&types), thumbs.clone());
    preview.detail = Some(detail);
    let (halves, side) = Split::panes(ui, content, Split::new(0.5), preview);
    let (left, right) = Split::panes(ui, halves, Container::column(), Container::column());
    let column = [left, right];
    let path = column.map(|column| {
        let right = column == right;
        ui.add(column, PathBar::of(right).height(path_rows))
    });
    let holder = column.map(|column| ui.add(column, Container::column()));
    let folder = [false, true].map(|right| ui.add(holder[usize::from(right)], Pane::on(right)));
    let large = folder.map(|pane| {
        let mut preview = Preview::new(Arc::clone(&types), thumbs.clone());
        preview.detail = Some(detail);
        preview.sign = Some(gallery::sign);
        let large = ui.add(pane, preview);
        ui.on(large, |event| Some(Msg::Preview(event)));
        ui.detach(large);
        large
    });
    let panes = Panes { content, folder, holder, column, path, page_path, halves, side, large };
    for id in [folder[0].raw(), folder[1].raw(), holder[0].raw(), holder[1].raw()] {
        if let Some(style) = ui.style_mut(id) {
            style.grow = 1.0;
        }
    }
    // nor does what a pane holds say how much of it there is
    for id in [holder[0].raw(), holder[1].raw(), folder[0].raw(), folder[1].raw()] {
        if let Some(style) = ui.style_mut(id) {
            style.basis = Some(0.0);
        }
    }
    if let Some(split) = ui.get_mut(halves) {
        (split.min_first, split.min_second) = (LEAST_BESIDE.0, LEAST_BESIDE.0);
    }
    let kept = i32::try_from(said.split_width).ok().filter(|&cells| cells > 0);
    Split::hold_second(ui, halves, i32::MAX, kept);
    ui.on(halves, |SplitEvent::Moved(_)| Some(Msg::HalvesSized));
    // the sidebar's split sizes it, whatever its two panes would like
    if let Some(style) = ui.style_mut(content) {
        style.basis = Some(0.0);
    }
    ui.on(content, |SplitEvent::Moved(_)| Some(Msg::PreviewSized));
    ui.on(side, |event| Some(Msg::Preview(event)));
    let shows = said.preview != settings::Preview::Off;
    place_preview(ui, panes, &said, said.preview);
    ui.set_collapsed(side, !shows);
    let pictures = Pictures::default();
    let sender = ui.sender();
    let fetched = ui.sender();
    let tell = move |of, thumb| sender.post(Msg::Thumb(of, thumb));
    pictures.start(&thumbs, &types, tell, move || fetched.post(Msg::Fetched));
    let peeks = Peeks::default();
    let sender = ui.sender();
    peeks.start(&thumbs, &by_name, move |news| {
        sender.post(match news {
            News::Found(of, found) => Msg::Peek(of, found),
            News::Fetched => Msg::Fetched,
            News::Stirred(path) => Msg::Stir(path),
            News::Painted(path, look, image) => Msg::Painted(path, look, image),
        })
    });
    let status = ui.add(page, StatusLine::default().height(1));
    ui.on(strip, |event| match event {
        TabsEvent::Selected(at) => Some(Msg::Tab(at)),
        TabsEvent::Closed(at) => Some(Msg::CloseTab(at)),
        TabsEvent::Added => Some(Msg::NewTab),
        TabsEvent::Moved { from, to } => Some(Msg::MoveTab(from, to)),
    });
    let width = ui.size().w.max(1);
    Split::set_ratio(ui, split, (SIDEBAR as f32 / width as f32).min(0.4));
    let cache = env.cache.clone();
    let kept_tabs = Tabs::load(&env.settings);
    let mut files = Files {
        places: first_places(&env),
        own: first_places(&env),
        marks: Vec::new(),
        shares: Vec::new(),
        drives: Vec::new(),
        cut_off: Vec::new(),
        saver: Saver::start(env.settings.clone(), ui.sender()),
        beside: match said.preview {
            settings::Preview::Off => settings::Preview::Right,
            at => at,
        },
        folders: Folders::load(&env.settings),
        written: (said.clone(), Folders::load(&env.settings)),
        env,
        tabs: Vec::new(),
        current: 0,
        before: None,
        bar,
        writing: None,
        searches: 0,
        strip,
        status,
        page: None,
        asked: false,
        kept_tabs,
        pending: None,
        keymap: Arc::default(),
        command_list: None,
        capture: None,
        jobs: Vec::new(),
        last_job: 0,
        history: ops::History::default(),
        held: HashSet::new(),
        cut: false,
        hidden: said.hidden,
        settings: said,
        panes,
        side: shows,
        pictures,
        pales: Default::default(),
        peeks,
        ajar: Vec::new(),
        known: HashMap::new(),
        previewing: None,
        larger: [None, None],
        open: None,
        asks_to_run: None,
        turn: 0,
        types,
        names,
        thumbs,
        permissions: Default::default(),
        properties: None,
        properties_opened: 0,
        listed: Default::default(),
        keys: HashMap::new(),
        held_inside: None,
        mode_changes: VecDeque::new(),
        renaming: None,
        aside: Default::default(),
        menu_due: None,
        counts: disk::Counts::default(),
        cache,
        viewing: None,
        spot: Default::default(),
        real: Default::default(),
        #[cfg(test)]
        made_mounts: None,
        says: None,
        looking: None,
        band: None,
        rest: None,
        taken: Default::default(),
        wearer: Default::default(),
        folder_accents: shade::all(ui.theme()),
        #[cfg(test)]
        asked_to_quit: 0,
    };
    files.begin(ui, begin.into());
    files.fit_halves(ui);
    // what is pasted or dropped before the first key goes to the folder that has the keyboard
    files.focus_folder(ui);
    files.titles(ui);
    files.status(ui);
    files.read_keys(ui);
    let (desktop, ops, sender) = (files.env.desktop.clone(), files.env.ops.clone(), ui.sender());
    std::thread::spawn(move || {
        let marks = bookmarks::load(&desktop).unwrap_or_default();
        sender.post(Msg::Places(places(&desktop, &ops.data), known(&desktop), marks));
        let cut_off = ops::unfinished(&ops);
        if !cut_off.is_empty() {
            sender.post(Msg::CutOff(cut_off));
        }
    });
    files.load_drives(ui);
    files
}

/// The path without its `..`: what stands above a link is above the folder it leads to, so only
/// the disk can say. May wait for a disk.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.components().any(|part| part == Component::ParentDir) {
        path.canonicalize()
    } else {
        Ok(path.components().collect())
    }
}

/// Settings and folder views, as they were and as they are now.
type Kept = (Settings, Folders);

enum Write {
    Changes(Box<(Kept, Kept)>),
    Tabs(Tabs),
}

/// Writes settings on a thread of its own, one after another; the last are written before the
/// program ends.
struct Saver {
    send: Option<mpsc::Sender<Write>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Saver {
    fn start(config: PathBuf, sender: Sender<Files>) -> Saver {
        let (send, got) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            for write in got {
                let (what, done) = match write {
                    Write::Changes(kept) => ("Settings", keep(&config, &kept.0, &kept.1)),
                    Write::Tabs(tabs) => ("Tabs", tabs.save(&config)),
                };
                if let Err(error) = done {
                    sender.post(Msg::Say(format!("{what} not kept: {error}")));
                }
            }
        });
        Saver { send: Some(send), thread: Some(thread) }
    }

    fn save(&self, before: Kept, now: Kept) {
        self.write(Write::Changes(Box::new((before, now))));
    }

    fn write(&self, what: Write) {
        if let Some(send) = &self.send {
            let _ = send.send(what);
        }
    }
}

/// Puts what differs between `before` and `now` into the files as they are on the disk.
fn keep(config: &Path, before: &Kept, now: &Kept) -> io::Result<()> {
    std::fs::create_dir_all(config)?;
    let mut settings = Settings::load(config).settings;
    for option in settings::OPTIONS {
        let new = (option.get)(&now.0);
        if new != (option.get)(&before.0) {
            (option.set)(&mut settings, &new);
        }
    }
    let (new, old) = (&now.0.bound, &before.0.bound);
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        settings.bound.remove(name);
    }
    for (name, keys) in new.iter().filter(|(name, keys)| old.get(*name) != Some(*keys)) {
        settings.bound.insert(name.clone(), keys.clone());
    }
    settings.save(config)?;
    let mut folders = Folders::load(config);
    folders.take(&before.1, &now.1);
    folders.save(config)
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.send = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the command line asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Start {
    pub folder: Option<PathBuf>,
    /// More folders, each in a tab of its own.
    pub beside: Vec<PathBuf>,
    /// Picked in `folder` once it is read.
    pub select: Vec<OsString>,
    /// Files to be looked at, with the folder only behind them.
    pub view: Vec<PathBuf>,
}

/// Opens the window and runs it until it is closed.
pub fn run(start: Start) -> io::Result<()> {
    let title = desk::Title::new("files")?;
    let mut ui = Ui::<Files>::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let desktop = desktop::Dirs::from_env(|n| std::env::var_os(n));
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|at| !at.is_empty())
        .map_or_else(|| desktop.home.join(".cache"), PathBuf::from);
    let settings = desktop.config_home.join("files");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(PathBuf::new, PathBuf::from);
    let program = std::env::current_exe()?;
    let env = Env { desktop, ops: ops::Dirs::from_env(), cache, settings, runtime, program };
    let begin = match start.folder {
        Some(folder) => Begin::Asked(folder),
        None => start::begin(&env, std::env::current_dir().ok()),
    };
    let mut files = build(&mut ui, env, begin);
    files.listing_mut().seek(start.select);
    files.open_beside_it(&mut ui, start.beside);
    files.view_alone(&mut ui, start.view);
    // Shift+click takes a range; a terminal that keeps Shift leaves v and Shift+arrows
    ui.shift_mouse(true);
    let watch = files.watch_drives(&ui);
    desk::follow(&ui, &title, Msg::Desk)?;
    ui.run(&mut files);
    if let Some(mut watch) = watch {
        let _ = watch.kill();
        let _ = watch.wait();
    }
    // a preview that goes tells the last place in its file
    let shelf = files.thumbs.shelf().clone();
    drop(files);
    drop(ui);
    shelf.finish();
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use qxtui::terminal::{MouseEvent, MouseKind};
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::settings::GridSize;
    use qxtui::Size;
    use qxtui::terminal::{HeadlessHandle, HeadlessTerminal, Terminal, Waker};
    use qxtui::widgets::button_width;

    /// The window on a home of the test's own, with no terminal.
    pub fn window(test: &str) -> (Ui<Files>, Files, PathBuf) {
        window_with(test, "")
    }

    /// A window that starts with `settings` in its file.
    pub fn window_with(test: &str, settings: &str) -> (Ui<Files>, Files, PathBuf) {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(test);
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(at.join("home/box")).unwrap();
        std::fs::write(at.join("home/note"), "x").unwrap();
        if !settings.is_empty() {
            std::fs::create_dir_all(at.join("config/files")).unwrap();
            std::fs::write(at.join("config/files/settings"), settings).unwrap();
        }
        let mut ui = Ui::new(100, 30);
        let app = build(&mut ui, env_at(&at), at.join("home"));
        (ui, app, at.join("home"))
    }

    /// The folders a window works with, all of them below `at`.
    pub fn env_at(at: &Path) -> Env {
        Env {
            desktop: desktop::Dirs {
                home: at.join("home"),
                config_home: at.join("config"),
                data_home: at.join("data"),
                ..desktop::Dirs::default()
            },
            ops: ops::Dirs { data: at.join("data"), mounts: Vec::new() },
            cache: at.join("cache"),
            settings: at.join("config/files"),
            runtime: at.join("run"),
            program: at.join("files"),
        }
    }

    /// Draws frames, which takes in the news, until `done` says so.
    pub fn until(ui: &mut Ui<Files>, app: &mut Files, done: impl Fn(&Files) -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        loop {
            ui.frame(app, &mut Vec::new());
            if done(app) {
                return;
            }
            assert!(Instant::now() < limit, "nothing came of it");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn press(ui: &mut Ui<Files>, app: &mut Files, ch: char, ctrl: bool) {
        let key = KeyEvent { ch, ctrl, ..KeyEvent::of(Key::Char) };
        ui.dispatch_key(app, &key);
    }

    fn press_alt(ui: &mut Ui<Files>, app: &mut Files, key: Key) {
        let key = KeyEvent { alt: true, ..KeyEvent::of(key) };
        ui.dispatch_key(app, &key);
    }

    /// Writes `path` over the one on the path bar, and Enter.
    fn go(ui: &mut Ui<Files>, app: &mut Files, path: &str) {
        press(ui, app, 'l', true);
        typed(ui, app, path);
        key(ui, app, Key::Enter);
    }

    pub fn key(ui: &mut Ui<Files>, app: &mut Files, key: Key) {
        ui.dispatch_key(app, &KeyEvent::of(key));
        ui.frame(app, &mut Vec::new());
    }

    fn typed(ui: &mut Ui<Files>, app: &mut Files, text: &str) {
        for ch in text.chars() {
            press(ui, app, ch, false);
            ui.frame(app, &mut Vec::new());
        }
    }

    fn found(app: &Files) -> bool {
        app.tab().find.as_ref().is_some_and(|find| find.done(app.listing()))
    }

    /// The rows of the column `at` from the left beside the folder in use.
    fn column(app: &Files, at: usize) -> Vec<String> {
        let shown = app.tab().walk.get(at).and_then(|held| held.pillar.shown.as_ref());
        let names = shown.into_iter().flat_map(|shown| shown.iter());
        names.map(|entry| entry.name.to_string_lossy().into_owned()).collect()
    }

    fn click_at(ui: &mut Ui<Files>, app: &mut Files, x: i32, y: i32) {
        let at = ui.rect(app.panes.folder[0]);
        click(ui, app, at.x + x, at.y + y);
    }

    #[test]
    fn columns_show_the_folders_above_and_the_one_under_the_cursor() {
        let (mut ui, mut app, home) = window("app-columns");
        std::fs::create_dir_all(home.join("box/deep")).unwrap();
        std::fs::write(home.join("box/deep/pin"), "x").unwrap();
        std::fs::write(home.join("box/hat"), "x").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.set_view(ViewKind::Columns);
        app.changed(&mut ui);
        // home has folders above it, and the cursor is on the box
        until(&mut ui, &mut app, |app| {
            app.tab().walk.last().is_some_and(|held| *held.pillar.path == home.join("box"))
                && column(app, app.tab().walk.len() - 1) == ["deep", "hat"]
        });

        // entering keeps the columns, and the folder left is the one the way goes on through
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == home.join("box") && app.listing().len() == 2
        });
        assert_eq!(app.tab().view.view, ViewKind::Columns);
        let parents = app.tab().walk.len() - 1;
        until(&mut ui, &mut app, |app| {
            column(app, parents - 1) == ["box", "note"] && column(app, parents) == ["pin"]
        });
        // the cursor alone, as in the grid: nothing is picked yet
        assert!(app.listing().targets().is_empty());
        // and yet it has a band of its own, which stands out from the way that leads to it
        ui.frame(&mut app, &mut Vec::new());
        let pane = ui.rect(app.panes.folder[0]);
        let wide = pane.w / (pane.w / 20).clamp(2, 6);
        let ground = |column: usize, row: i32| {
            let x = pane.x + column as i32 * wide + 2;
            ui.screen().get(x, pane.y + row).unwrap().bg
        };
        let empty = ground(parents, 5);
        // "box" in the column of home
        let way = ground(parents - 1, 0);
        assert!(ground(parents, 0) != empty && ground(parents, 0) != way);
        key(&mut ui, &mut app, Key::Down);
        until(&mut ui, &mut app, |app| app.tab().walk.len() == parents);
        key(&mut ui, &mut app, Key::Left);
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == home && app.listing().targets() == [home.join("box")]
        });

        // the menu offers the others, on a key every terminal sends
        press(&mut ui, &mut app, 'w', false);
        ui.frame(&mut app, &mut Vec::new());
        assert!((0..30).any(|y| ui.screen().row_text(y).contains("✓ Columns")));
        key(&mut ui, &mut app, Key::Escape);

        // back as the grid, which was never asked for this folder
        press(&mut ui, &mut app, '2', true);
        ui.frame(&mut app, &mut Vec::new());
        assert!(app.tab().walk.is_empty());
    }

    #[test]
    fn a_click_in_another_column_takes_its_folder_into_use() {
        let (mut ui, mut app, home) = window("app-columns-click");
        std::fs::create_dir_all(home.join("box/deep")).unwrap();
        std::fs::write(home.join("box/hat"), "x").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.set_view(ViewKind::Columns);
        app.changed(&mut ui);
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == home.join("box") && app.listing().len() == 2
        });
        // the folder under the cursor, at the right
        until(&mut ui, &mut app, |app| {
            app.tab().walk.last().is_some_and(|held| *held.pillar.path == home.join("box/deep"))
        });
        let parents = app.tab().walk.len() - 1;
        // and shown: until then the folder left is still on the screen
        until(&mut ui, &mut app, |app| !app.stays() && column(app, parents - 1) == ["box", "note"]);
        let width = ui.rect(app.panes.folder[0]).w;
        let wide = width / (width / 20).clamp(2, 6);
        // "note" in the folder above
        click_at(&mut ui, &mut app, (parents as i32 - 1) * wide + 5, 1);
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == home && app.listing().targets() == [home.join("note")]
        });
        assert_eq!(app.tab().view.view, ViewKind::Columns);
    }

    /// A window in columns on `home/box`, which lies beside `home/other`, and the screen's place
    /// of a line in the column of home.
    fn in_box(name: &str) -> (Ui<Files>, Files, PathBuf, i32) {
        let (mut ui, mut app, home) = window(name);
        std::fs::create_dir_all(home.join("box")).unwrap();
        std::fs::create_dir_all(home.join("other")).unwrap();
        std::fs::write(home.join("box/hat"), "x").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        app.set_view(ViewKind::Columns);
        app.changed(&mut ui);
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == home.join("box") && app.listing().len() == 1
        });
        let parents = app.tab().walk.len();
        until(&mut ui, &mut app, |app| {
            !app.stays() && column(app, parents - 1) == ["box", "other", "note"]
        });
        let width = ui.rect(app.panes.folder[0]).w;
        let x = (parents as i32 - 1) * (width / (width / 20).clamp(2, 6)) + 5;
        (ui, app, home, x)
    }

    /// The name that the column of the folder above marks as the way here.
    fn way(app: &Files) -> Option<String> {
        let path = app.tab().folder.path();
        let at =
            app.tab().walk.iter().position(|held| Some(&*held.pillar.path) == path.parent())?;
        column(app, at).get(app.tab().walk[at].pillar.on?).cloned()
    }

    #[test]
    fn the_column_above_marks_the_folder_one_is_in_now() {
        let (mut ui, mut app, home, _) = in_box("app-columns-way");
        assert_eq!(way(&app).as_deref(), Some("box"));
        app.open(&mut ui, home.join("other"));
        until(&mut ui, &mut app, |app| !app.stays() && way(app).as_deref() == Some("other"));
        app.back(&mut ui);
        until(&mut ui, &mut app, |app| !app.stays() && way(app).as_deref() == Some("box"));
    }

    #[test]
    fn a_right_click_in_another_column_opens_the_menu_of_that_row() {
        let (mut ui, mut app, home, x) = in_box("app-columns-menu");
        // "other" in the folder above
        let at = (x, 1);
        let pane = ui.rect(app.panes.folder[0]);
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (x, y, button) = (pane.x + at.0, pane.y + at.1, 2);
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(&mut app, &event);
            ui.turn(&mut app);
        }
        until(&mut ui, &mut app, |app| app.listing().targets() == [home.join("other")]);
        until(&mut ui, &mut app, |app| app.menu_due.is_none());
        frames(&mut ui, &mut app);
        assert!((0..30).any(|y| ui.screen().row_text(y).contains("Open in new tab")));
    }

    #[test]
    fn the_sort_chosen_reaches_the_columns_beside() {
        let (mut ui, mut app, home) = window("app-columns-sort");
        std::fs::create_dir_all(home.join("box/one")).unwrap();
        std::fs::create_dir_all(home.join("box/two")).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.set_view(ViewKind::Columns);
        app.changed(&mut ui);
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| !app.stays() && app.listing().len() == 2);
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| app.tab().folder.path() == home.join("box/one"));
        // box keeps no view of its own, so it goes by the settings
        let above = app.tab().walk.len() - 1;
        until(&mut ui, &mut app, |app| column(app, above) == ["one", "two"]);
        let option = crate::settings::OPTIONS.iter().position(|o| o.name == "descending");
        app.update(&mut ui, Msg::Set(option.unwrap(), "on".to_owned()));
        until(&mut ui, &mut app, |app| column(app, above) == ["two", "one"]);
        assert_eq!(app.tab().view.view, ViewKind::Columns);
    }

    #[test]
    fn a_search_finds_below_and_acts_on_the_true_path() {
        let (mut ui, mut app, home) = window("app-find");
        std::fs::create_dir_all(home.join("box/deep")).unwrap();
        std::fs::write(home.join("box/deep/needle.txt"), "one\nhay and a Pin here\n").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);

        press(&mut ui, &mut app, 's', false);
        ui.frame(&mut app, &mut Vec::new());
        typed(&mut ui, &mut app, "needle");
        until(&mut ui, &mut app, |app| found(app) && app.listing().len() == 1);
        // the arrow down leaves the words for the first hit, and then letters are keys again
        key(&mut ui, &mut app, Key::Down);
        assert_eq!(app.listing().targets(), [home.join("box/deep/needle.txt")]);
        press(&mut ui, &mut app, 'x', true);
        assert_eq!(app.held, HashSet::from([home.join("box/deep/needle.txt")]));
        app.renamed(&mut ui, home.join("box/deep/needle.txt"), "needle2.txt".to_owned());
        until(&mut ui, &mut app, |app| {
            app.jobs.is_empty()
                && found(app)
                && app.listing().targets() == [home.join("box/deep/needle2.txt")]
        });

        press(&mut ui, &mut app, 'L', false);
        until(&mut ui, &mut app, |app| {
            app.tab().find.is_none()
                && app.listing().targets() == [home.join("box/deep/needle2.txt")]
        });
        assert_eq!(app.tab().folder.path(), home.join("box/deep"));
    }

    /// A test terminal that shares this machine's files, as the user's own does.
    struct Local(HeadlessTerminal);

    impl Terminal for Local {
        fn pointed_cell(&self, cell: (u16, u16)) -> Option<qxtui::Point> {
            self.0.pointed_cell(cell)
        }
        fn is_local(&self) -> bool {
            true
        }
        fn size(&self) -> Size {
            self.0.size()
        }
        fn enter(&mut self) -> io::Result<()> {
            self.0.enter()
        }
        fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
            self.0.exit(keep_screen)
        }
        fn writer(&self) -> Box<dyn io::Write + Send> {
            self.0.writer()
        }
        fn read(&mut self, into: &mut [u8]) -> usize {
            self.0.read(into)
        }
        fn wait(&mut self, limit: Option<Duration>) {
            self.0.wait(limit);
        }
        fn waker(&self) -> Waker {
            self.0.waker()
        }
        fn take_resize(&mut self) -> bool {
            self.0.take_resize()
        }
        fn resize_pending(&self) -> bool {
            self.0.resize_pending()
        }
    }

    /// A window with the folder `from` beside its home, holding a file of each name, and a
    /// terminal to drop them through.
    pub fn dropping(test: &str) -> (Ui<Files>, Files, PathBuf, PathBuf, HeadlessHandle) {
        let (mut ui, mut app, home) = window_with(test, "view = details\n");
        let from = home.parent().unwrap().join("from");
        std::fs::create_dir_all(&from).unwrap();
        for name in ["a b", "c"] {
            std::fs::write(from.join(name), name).unwrap();
        }
        let terminal = HeadlessTerminal::new(Size::new(100, 30)).unwrap();
        let input = terminal.handle();
        ui.connect(Local(terminal)).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.settings.ask_trash = false;
        (ui, app, home, from, input)
    }

    /// The cell where `text` first shows.
    pub fn cell_of(ui: &mut Ui<Files>, app: &mut Files, text: &str) -> (usize, usize) {
        ui.turn(app);
        ui.frame(app, &mut Vec::new());
        ui.turn(app);
        let screen: Vec<String> = (0..30).map(|y| ui.screen().row_text(y)).collect();
        let y = screen.iter().position(|line| line.contains(text));
        let y = y.unwrap_or_else(|| panic!("no {text} in:\n{}", screen.join("\n")));
        (screen[y][..screen[y].find(text).unwrap()].chars().count(), y)
    }

    #[test]
    fn the_pointer_is_a_hand_over_the_bar_s_buttons_and_the_search_choice() {
        let (mut ui, mut app, _, _, terminal) = dropping("app-hand");
        let shape_at = |ui: &mut Ui<Files>, app: &mut Files, (x, y): (usize, usize)| {
            // from a bare cell, so that the shape is said again
            for (x, y) in [(99, 29), (x, y)] {
                terminal.take_output();
                terminal.input(format!("\x1b[<35;{};{}M", x + 1, y + 1).as_bytes());
                ui.turn(app);
                ui.drain();
            }
            let out = String::from_utf8_lossy(&terminal.take_output()).into_owned();
            let said = out.rsplit_once("\x1b]22;").map(|(_, rest)| rest.split('\x1b').next());
            said.flatten().unwrap_or("").to_owned()
        };
        let up = cell_of(&mut ui, &mut app, "↑");
        assert_eq!(shape_at(&mut ui, &mut app, up), "pointer");
        // between it and the path
        assert_eq!(shape_at(&mut ui, &mut app, (up.0 + 2, up.1)), "");
        let place = cell_of(&mut ui, &mut app, "Trash");
        assert_eq!(shape_at(&mut ui, &mut app, place), "pointer", "a place of the sidebar");

        app.open_find(&mut ui, Within::Names);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        let names = cell_of(&mut ui, &mut app, "Names");
        assert_eq!(shape_at(&mut ui, &mut app, names), "pointer");
        app.sort_by(Sort::Name);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        let best = cell_of(&mut ui, &mut app, "Best first");
        assert_eq!(shape_at(&mut ui, &mut app, best), "pointer");
    }

    fn base64(bytes: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut said = String::new();
        for chunk in bytes.chunks(3) {
            let mut three = [0; 3];
            three[..chunk.len()].copy_from_slice(chunk);
            let all = u32::from_be_bytes([0, three[0], three[1], three[2]]);
            for at in 0..4 {
                let digit = ABC[(all >> (18 - 6 * at) & 63) as usize];
                said.push(if at <= chunk.len() { char::from(digit) } else { '=' });
            }
        }
        said
    }

    /// Drops `path` on the row that shows `text`, as a terminal with the drag protocol does.
    fn drop_on(
        ui: &mut Ui<Files>,
        app: &mut Files,
        input: &HeadlessHandle,
        text: &str,
        path: &Path,
    ) {
        let (x, y) = cell_of(ui, app, text);
        let list = base64(format!("file://{}\r\n", path.display()).as_bytes());
        for said in [
            format!("t=M:x={x}:y={y}:o=3;text/uri-list"),
            format!("t=r:x=1:m=1;{list}"),
            "t=r:x=1:m=0".to_owned(),
        ] {
            input.input(format!("\x1b]72;{said}\x1b\\").as_bytes());
            ui.turn(app);
        }
    }

    /// Pastes `path` with the pointer last seen on the row that shows `text`.
    fn paste_on(
        ui: &mut Ui<Files>,
        app: &mut Files,
        input: &HeadlessHandle,
        text: &str,
        path: &Path,
    ) {
        let (x, y) = cell_of(ui, app, text);
        input.input(format!("\x1b[<35;{};{}M", x + 1, y + 1).as_bytes());
        input.input(format!("\x1b[200~'{}'\x1b[201~", path.display()).as_bytes());
        ui.turn(app);
    }

    #[test]
    fn files_dropped_on_a_folder_a_place_or_the_view_are_copied_there() {
        let (mut ui, mut app, home, from, input) = dropping("app-drop");
        drop_on(&mut ui, &mut app, &input, "box", &from.join("a b"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/a b").exists());
        drop_on(&mut ui, &mut app, &input, "note", &from.join("c"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("c").exists());
        // copied, never moved
        assert!(from.join("a b").exists() && from.join("c").exists());
        assert!(!home.join("a b").exists());

        std::fs::write(from.join("d"), "d").unwrap();
        drop_on(&mut ui, &mut app, &input, "Trash", &from.join("d"));
        let trashed = home.parent().unwrap().join("data/Trash/files/d");
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && trashed.exists());
        assert!(!from.join("d").exists());
    }

    /// The kinds of a drag another files window marked with `mark`.
    fn marked(mark: &str) -> String {
        format!(
            "text/uri-list application/x-drag-mark.copy.{mark} application/x-drag-mark.move.{mark}"
        )
    }

    /// Tells the window of another window's drag: `what` is `m` as it comes over the row
    /// that shows `text`, `M` as it is let go there.
    fn window_drag(
        ui: &mut Ui<Files>,
        app: &mut Files,
        input: &HeadlessHandle,
        (what, text): (char, &str),
        mark: &str,
    ) {
        let (x, y) = cell_of(ui, app, text);
        let said = format!("\x1b]72;t={what}:x={x}:y={y}:o=1;{}\x1b\\", marked(mark));
        input.input(said.as_bytes());
        ui.turn(app);
    }

    /// Another files window's `path` comes over the row that shows `text`, with the keys of
    /// the mouse report's `held` down, and is let go.
    fn window_drop(
        ui: &mut Ui<Files>,
        app: &mut Files,
        input: &HeadlessHandle,
        (text, held): (&str, u8),
        (path, mark): (&Path, &str),
    ) {
        window_drag(ui, app, input, ('m', text), mark);
        if held != 0 {
            let (x, y) = cell_of(ui, app, text);
            input.input(format!("\x1b[<{};{};{}M", 32 + held, x + 1, y + 1).as_bytes());
            ui.turn(app);
        }
        window_drag(ui, app, input, ('M', text), mark);
        let list = base64(format!("file://{}\r\n", path.display()).as_bytes());
        for said in [format!("t=r:x=1:m=1;{list}"), "t=r:x=1:m=0".to_owned()] {
            input.input(format!("\x1b]72;{said}\x1b\\").as_bytes());
            ui.turn(app);
        }
    }

    /// How many files lie in `folder`.
    fn files_in(folder: &Path) -> usize {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.filter(|entry| !entry.path().is_dir()).count()
    }

    #[test]
    fn another_files_window_s_drag_moves_on_a_disk_and_copies_across() {
        const SHIFT: u8 = 4;
        const CTRL: u8 = 16;
        // what is held, whether the files lie on this disk, what the setting is, and whether
        // the file has left its folder afterwards
        let cases = [
            (0, true, settings::Drag::Disk, true),
            (0, false, settings::Drag::Disk, false),
            (CTRL, true, settings::Drag::Disk, false),
            (SHIFT, false, settings::Drag::Disk, true),
            (0, false, settings::Drag::Move, true),
            (0, true, settings::Drag::Copy, false),
        ];
        for (n, (held, same, rule, moved)) in cases.into_iter().enumerate() {
            let test = format!("app-window-drop-{n}");
            let (mut ui, mut app, home, from, input) = dropping(&test);
            app.settings.drag = rule;
            let path = from.join("c");
            let mark = match same {
                true => app.mark_here(std::slice::from_ref(&path)),
                false => "files.9-9".to_owned(),
            };
            let into = home.join("box");
            window_drop(&mut ui, &mut app, &input, ("box", held), (&path, &mark));
            until(&mut ui, &mut app, |app| app.jobs.is_empty() && into.join("c").exists());
            assert_eq!((files_in(&from), files_in(&into)), (2 - usize::from(moved), 1), "{n}");
        }
    }

    #[test]
    fn another_window_s_drag_says_what_it_will_do_and_the_trash_and_its_own_folder_hold() {
        let (mut ui, mut app, home, from, input) = dropping("app-window-says");
        let here = app.mark_here(&[from.join("c")]);
        for (mark, says) in
            [(here.as_str(), "Move files to box"), ("files.9-9", "Copy files to box")]
        {
            window_drag(&mut ui, &mut app, &input, ('m', "box"), mark);
            cell_of(&mut ui, &mut app, says);
            input.input(b"\x1b]72;t=m:x=-1:y=-1\x1b\\");
            ui.turn(&mut app);
            assert!(app.says.is_none(), "{mark}");
        }
        // the trash moves from another disk too
        window_drop(&mut ui, &mut app, &input, ("Trash", 0), (&from.join("c"), "files.9-9"));
        let trashed = home.parent().unwrap().join("data/Trash/files/c");
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && trashed.exists());
        assert_eq!(files_in(&from), 1);

        // into the folder it lies in already
        std::fs::write(home.join("own"), "own").unwrap();
        let before = files_in(&home);
        let mark = app.mark_here(&[home.join("own")]);
        window_drop(&mut ui, &mut app, &input, ("note", 0), (&home.join("own"), &mark));
        ui.turn(&mut app);
        assert!(app.jobs.is_empty() && app.says.is_none());
        assert_eq!(files_in(&home), before);
    }

    #[test]
    fn a_link_to_another_disk_is_that_disk_whichever_side_it_is_on() {
        let (mut ui, mut app, home, from, input) = dropping("app-window-link");
        let far = home.parent().unwrap().join("far");
        std::fs::create_dir_all(&far).unwrap();
        std::fs::write(far.join("x"), "x").unwrap();
        let link = home.join("link");
        std::os::unix::fs::symlink(&far, &link).unwrap();
        std::os::unix::fs::symlink(home.join("gone"), home.join("dead")).unwrap();
        let here = far.canonicalize().unwrap();
        let mounts = format!("1 0 8:1 / / rw\n2 1 8:2 / {} rw\n", here.display()).into_bytes();
        app.made_mounts = Some(mounts.clone());
        until(&mut ui, &mut app, |app| app.listing().len() == 4);

        let near = from.join("c");
        let through = link.join("x");
        let cases = [
            (&near, home.join("box"), true),
            (&near, link.clone(), false),
            (&through, home.join("box"), false),
            (&through, far.clone(), true),
            // what can't be told is copied
            (&near, home.join("dead"), false),
            (&home.join("dead/x"), home.join("dead"), false),
        ];
        for (n, (source, into, one)) in cases.into_iter().enumerate() {
            let sources = std::slice::from_ref(source);
            assert_eq!(app.on_one_disk(&mounts, sources, &into), one, "{n}");
        }
        assert_eq!(app.mark_here(std::slice::from_ref(&through)), "files.8-2");
        assert_eq!(app.mark_here(&[home.join("dead/x")]), "files.");

        let mark = app.mark_here(std::slice::from_ref(&near));
        for (row, says) in [("box", "Move files to box"), ("link", "Copy files to link")] {
            window_drag(&mut ui, &mut app, &input, ('m', row), &mark);
            cell_of(&mut ui, &mut app, says);
            input.input(b"\x1b]72;t=m:x=-1:y=-1\x1b\\");
            ui.turn(&mut app);
        }
        // the link leads elsewhere by the next drag
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(home.join("box"), &link).unwrap();
        cell_of(&mut ui, &mut app, "link");
        window_drag(&mut ui, &mut app, &input, ('m', "link"), &mark);
        cell_of(&mut ui, &mut app, "Move files to link");
    }

    #[test]
    fn a_drag_out_and_back_is_one_drag_and_esc_calls_it_off_wherever_it_is() {
        let (mut ui, mut app, home, _, input) = dropping("app-window-esc");
        let count = |app_home: &Path| (files_in(app_home), files_in(&app_home.join("box")));
        let before = count(&home);
        let say = |ui: &mut Ui<Files>, app: &mut Files, said: &[u8]| {
            input.input(said);
            ui.turn(app);
        };
        let over = |x: usize, y: usize| {
            format!("\x1b]72;t=m:x={x}:y={y}:o=1;{}\x1b\\", marked("files.9-9"))
        };
        for esc_at in ["away", "over", "home"] {
            let (x, y) = cell_of(&mut ui, &mut app, "note");
            let (bx, by) = cell_of(&mut ui, &mut app, "box");
            say(&mut ui, &mut app, format!("\x1b[<0;{};{}M", x + 1, y + 1).as_bytes());
            say(&mut ui, &mut app, format!("\x1b[<32;{};{}M", bx + 1, by + 1).as_bytes());
            say(&mut ui, &mut app, b"\x1b]72;t=o:x=2:y=1:X=20:Y=20\x1b\\");
            say(&mut ui, &mut app, b"\x1b]72;t=E;OK\x1b\\");
            say(&mut ui, &mut app, b"\x1b]72;t=e:x=2:o=1\x1b\\");
            // out and in three times
            for _ in 0..3 {
                say(&mut ui, &mut app, over(bx, by).as_bytes());
                say(&mut ui, &mut app, b"\x1b]72;t=m:x=-1:y=-1\x1b\\");
            }
            if esc_at == "home" {
                say(&mut ui, &mut app, over(bx, by).as_bytes());
            }
            // another files window says that it would move them
            if esc_at == "over" {
                say(&mut ui, &mut app, b"\x1b]72;t=e:x=1:y=2\x1b\\");
            }
            input.take_output();
            say(&mut ui, &mut app, b"\x1b[27u");
            frames(&mut ui, &mut app);
            let said = String::from_utf8_lossy(&input.take_output()).into_owned();
            assert!(said.contains("t=E:y=-1"), "{esc_at}: {said:?}");
            say(&mut ui, &mut app, b"\x1b]72;t=e:x=4:y=1\x1b\\");
            frames(&mut ui, &mut app);
            assert!(ui.drag().is_none() && app.jobs.is_empty(), "{esc_at}");
            assert_eq!(count(&home), before, "{esc_at}");
        }
    }

    #[test]
    fn a_pasted_path_goes_to_the_open_folder_wherever_the_pointer_was_seen() {
        let (mut ui, mut app, home, from, input) = dropping("app-paste-drop");
        paste_on(&mut ui, &mut app, &input, "box", &from.join("a b"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("a b").exists());
        paste_on(&mut ui, &mut app, &input, "Trash", &from.join("c"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("c").exists());
        assert!(from.join("c").exists() && !home.join("box/a b").exists());
        // with the pointer never seen, as after a start
        let (mut ui, mut app, home, from, input) = dropping("app-paste-unseen");
        cell_of(&mut ui, &mut app, "box");
        input.input(format!("\x1b[200~'{}'\x1b[201~", from.join("c").display()).as_bytes());
        ui.turn(&mut app);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("c").exists());
    }

    #[test]
    fn a_pasted_path_goes_where_the_desktop_says_the_pointer_is() {
        let (mut ui, mut app, home, from, input) = dropping("app-paste-placed");
        let (x, y) = cell_of(&mut ui, &mut app, "box");
        // the pointer was elsewhere when the terminal last told of it
        input.input(b"\x1b[<35;100;30M");
        ui.turn(&mut app);
        input.point_at(Some(qxtui::Point::new(x as i32, y as i32)));
        input.input(format!("\x1b[200~'{}'\x1b[201~", from.join("c").display()).as_bytes());
        ui.turn(&mut app);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/c").exists());
        assert!(!home.join("c").exists() && from.join("c").exists());
    }

    #[test]
    fn nothing_is_dropped_into_a_place_that_is_no_folder() {
        let (mut ui, mut app, home, from, input) = dropping("app-drop-nowhere");
        let list = home.parent().unwrap().join("data/recently-used.xbel");
        for place in ["Recent", "Connect to"] {
            drop_on(&mut ui, &mut app, &input, place, &from.join("c"));
            assert!(app.jobs.is_empty(), "{place}");
        }
        cell_of(&mut ui, &mut app, "Recent");
        app.open(&mut ui, list.clone());
        drop_on(&mut ui, &mut app, &input, "Name", &from.join("c"));
        cell_of(&mut ui, &mut app, "Drop into a folder");
        assert!(app.jobs.is_empty() && from.join("c").exists() && !list.exists());
        // a terminal that only pastes: one that has reported a drag is not asked twice
        let (mut ui, mut app, home, from, input) = dropping("app-paste-nowhere");
        let list = home.parent().unwrap().join("data/recently-used.xbel");
        app.open(&mut ui, list.clone());
        paste_on(&mut ui, &mut app, &input, "PLACES", &from.join("c"));
        cell_of(&mut ui, &mut app, "Paste into a folder");
        assert!(app.jobs.is_empty() && from.join("c").exists() && !list.exists());
    }

    #[test]
    fn a_drop_on_the_scrolled_sidebar_goes_to_the_place_under_it() {
        let (mut ui, mut app, home, from, input) = dropping("app-drop-scrolled");
        // more folders than the window has rows, so that it scrolls
        for n in 0..30 {
            let folder = home.join(format!("m{n:02}"));
            std::fs::create_dir(&folder).unwrap();
            app.side(&mut ui, places::Act::Mark(folder));
        }
        cell_of(&mut ui, &mut app, "m05");
        let (x, y) = cell_of(&mut ui, &mut app, "PLACES");
        for _ in 0..4 {
            input.input(format!("\x1b[<65;{};{}M", x + 1, y + 1).as_bytes());
            ui.turn(&mut app);
        }
        drop_on(&mut ui, &mut app, &input, "m20", &from.join("c"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("m20/c").exists());
    }

    #[test]
    fn a_pasted_path_with_the_pointer_on_a_tab_goes_to_the_folder_shown() {
        let (mut ui, mut app, home, from, input) = dropping("app-paste-tab");
        press(&mut ui, &mut app, 't', true);
        until(&mut ui, &mut app, |app| app.tabs.len() == 2);
        app.open(&mut ui, home.join("box"));
        until(&mut ui, &mut app, |app| app.listing().len() == 0);
        app.go_to_tab(0);
        app.titles(&mut ui);
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        drawn_tab(&mut ui, &mut app, "box");
        assert_eq!(cell_of(&mut ui, &mut app, "box").1, 0, "the tab is what the pointer is on");
        paste_on(&mut ui, &mut app, &input, "box", &from.join("c"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("c").exists());
        assert!(!home.join("box/c").exists());

        // where the desktop says the pointer is on the tab, the tab is what is meant: a cell
        // beside the one the terminal last told of, so that the pointer has been away
        let (x, y) = cell_of(&mut ui, &mut app, "box");
        input.point_at(Some(qxtui::Point::new(x as i32 + 1, y as i32)));
        input.input(format!("\x1b[200~'{}'\x1b[201~", from.join("a b").display()).as_bytes());
        ui.turn(&mut app);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/a b").exists());
        assert!(!home.join("a b").exists());
    }

    #[test]
    fn a_pasted_path_is_trashed_from_the_open_trash_only_after_a_question() {
        let (mut ui, mut app, home, from, input) = dropping("app-paste-trash");
        let trash = home.parent().unwrap().join("data/Trash/files");
        std::fs::create_dir_all(&trash).unwrap();
        app.open(&mut ui, trash.clone());
        until(&mut ui, &mut app, |app| app.tab().folder.path() == trash);
        ui.turn(&mut app);
        input.input(format!("\x1b[200~'{}'\x1b[201~", from.join("c").display()).as_bytes());
        ui.turn(&mut app);
        let asked = (0..30).any(|y| ui.screen().row_text(y).contains("to the trash?"));
        let screen: String = (0..30).map(|y| ui.screen().row_text(y) + "\n").collect();
        assert!(asked && app.jobs.is_empty() && from.join("c").exists(), "{screen}");
    }

    #[test]
    fn a_folder_dropped_onto_itself_is_said_and_left() {
        let (mut ui, mut app, home, _, input) = dropping("app-drop-self");
        drop_on(&mut ui, &mut app, &input, "box", &home.join("box"));
        let said = (0..30).any(|y| ui.screen().row_text(y).contains("into itself"));
        assert!(said && app.jobs.is_empty());
        assert!(!home.join("box/box").exists());
    }

    #[test]
    fn reading_again_searches_again() {
        let (mut ui, mut app, home) = window("app-find-again");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 's', false);
        ui.frame(&mut app, &mut Vec::new());
        typed(&mut ui, &mut app, "late");
        until(&mut ui, &mut app, |app| found(app) && app.listing().len() == 0);

        std::fs::write(home.join("box/late"), "x").unwrap();
        key(&mut ui, &mut app, Key::F5);
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        key(&mut ui, &mut app, Key::Down);
        assert_eq!(app.listing().targets(), [home.join("box/late")]);
    }

    #[test]
    fn other_words_after_a_change_do_not_keep_the_old_hits() {
        let (mut ui, mut app, _) = window("app-find-stale");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 's', false);
        typed(&mut ui, &mut app, "note");
        until(&mut ui, &mut app, |app| {
            app.listing().len() == 1 && app.tab().find.as_ref().unwrap().done(app.listing())
        });
        app.find_changed(&ui, &[]);
        app.find_text("zzz".to_owned());
        let number = app.tab().find.as_ref().unwrap().number;
        let query = crate::read::Query { text: "zzz".to_owned(), within: Within::Names };
        let hits = Arc::default();
        let (total, seen, unreadable, done) = (0, 1, 0, false);
        app.found(number, crate::read::Found { query, hits, total, seen, unreadable, done });
        assert_eq!(app.listing().len(), 0, "the first news of the new words is taken");
    }

    #[test]
    fn a_narrow_window_and_a_long_folder_name_leave_the_search_field_its_room() {
        let (mut ui, mut app, home) = window("app-find-narrow");
        let long = home.join("Quarterly reports and invoices of the whole year 2026");
        std::fs::create_dir(&long).unwrap();
        ui.resize(51, 20);
        app.open(&mut ui, long);
        app.open_find(&mut ui, Within::Names);
        for _ in 0..3 {
            ui.frame(&mut app, &mut Vec::new());
        }
        assert!(ui.rect(app.bar.field).w >= 16, "{:?}", ui.rect(app.bar.field));
        app.sort_by(Sort::Name);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        let bar = ui.screen().row_text(3);
        assert!(bar.contains("Best first"), "{bar}");
        // the field gives way before the button loses a column
        for wide in [51, 49, 46] {
            ui.resize(wide, 20);
            for _ in 0..3 {
                ui.frame(&mut app, &mut Vec::new());
            }
            let best = ui.rect(app.bar.within).right() + button_width("Best first") + 2;
            assert!(best <= wide, "{wide}: ends at {best}, {:?}", ui.rect(app.bar.field));
            assert!(ui.rect(app.bar.field).w >= 8, "{wide}: {:?}", ui.rect(app.bar.field));
        }
    }

    #[test]
    fn a_search_in_contents_shows_the_line_and_escape_gives_the_folder_back() {
        let (mut ui, mut app, home) = window_with("app-find-in", "view = details\n");
        std::fs::write(home.join("box/a.txt"), "one\nhay and a Pin here\n").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);

        press(&mut ui, &mut app, 'S', false);
        ui.frame(&mut app, &mut Vec::new());
        typed(&mut ui, &mut app, "pin");
        until(&mut ui, &mut app, |app| found(app) && app.listing().len() == 1);
        ui.invalidate_all();
        ui.frame(&mut app, &mut Vec::new());
        let screen: Vec<String> = (0..30).map(|y| ui.screen().row_text(y)).collect();
        let screen = screen.join("\n");
        assert!(screen.contains("2: hay and a Pin here"), "{screen}");

        key(&mut ui, &mut app, Key::Escape);
        assert!(app.tab().find.is_none());
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
    }

    #[test]
    fn contents_is_pressed_in_the_search_bar_and_the_field_keeps_the_keyboard() {
        let (mut ui, mut app, _) = window("app-find-bar");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'S', false);
        frames(&mut ui, &mut app);
        let strip = ui.rect(app.bar.within);
        assert_eq!(strip.w, 19, "both words and their caps");
        click(&mut ui, &mut app, strip.right() - 4, strip.y);
        assert!(app.tab().find.as_ref().is_some_and(|find| find.within == Within::Contents));
        assert_eq!(ui.focused(), Some(app.bar.field.raw()));
        click(&mut ui, &mut app, strip.x + 2, strip.y);
        assert!(app.tab().find.as_ref().is_some_and(|find| find.within == Within::Names));
        // chosen by the arrows, the keyboard stays with the choice and the next one goes on
        ui.focus(app.bar.within);
        for (arrow, within) in [(Key::Right, Within::Contents), (Key::Left, Within::Names)] {
            key(&mut ui, &mut app, arrow);
            frames(&mut ui, &mut app);
            assert!(app.tab().find.as_ref().is_some_and(|find| find.within == within));
        }
        // sorted, the way back to the best first stands beside them and is pressed
        app.sort_by(Sort::Name);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        let strip = ui.rect(app.bar.within);
        let row = ui.screen().row_text(strip.y);
        assert!(row.contains("Best first"), "{row}");
        click(&mut ui, &mut app, strip.right() + 4, strip.y);
        assert!(app.listing().look.sort == Sort::Found);
    }

    #[test]
    fn a_hit_in_the_grid_tells_its_folder_and_line_under_the_pointer() {
        let (mut ui, mut app, home) = window("app-find-hint");
        std::fs::write(home.join("box/a.txt"), "one\nhay and a Pin here\n").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'S', false);
        ui.frame(&mut app, &mut Vec::new());
        typed(&mut ui, &mut app, "pin");
        until(&mut ui, &mut app, |app| found(app) && app.listing().len() == 1);
        ui.frame(&mut app, &mut Vec::new());
        let said = app.hit_hint(0, 80).unwrap();
        assert_eq!(said, "box\n2: hay and a Pin here");
        let pane = ui.rect(app.pane());
        let at = (0..pane.h)
            .flat_map(|y| (0..pane.w).map(move |x| (x, y)))
            .find(|&(x, y)| Pane::index(&app, pane.w, x, y) == Some(0))
            .unwrap();
        ui.set_default_tooltip_delay(Duration::from_millis(1));
        let motion = MouseEvent {
            x: pane.x + at.0,
            y: pane.y + at.1,
            button: 3,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        ui.dispatch_mouse(&mut app, &motion);
        until(&mut ui, &mut app, |_| true);
        std::thread::sleep(Duration::from_millis(5));
        ui.frame(&mut app, &mut Vec::new());
        ui.invalidate_all();
        ui.frame(&mut app, &mut Vec::new());
        let screen: Vec<String> = (0..30).map(|y| ui.screen().row_text(y)).collect();
        assert!(screen.join("\n").contains("2: hay and a Pin here"), "{screen:#?}");
        // below the tile, so that the name under the pointer stays readable
        let tile = (0..pane.h).filter(|&y| Pane::index(&app, pane.w, at.0, y) == Some(0));
        let under = pane.y + tile.last().unwrap();
        let said = screen.iter().position(|row| row.contains("2: hay")).unwrap();
        assert!(said as i32 > under, "{said} by {under}: {screen:#?}");
        assert!(screen.join("\n").contains("a.txt"), "{screen:#?}");
    }

    #[test]
    fn a_long_folder_keeps_its_end_in_a_hint() {
        assert_eq!(super::find::end_of("abcdefgh/ijkl", 8), "…gh/ijkl");
        assert_eq!(super::find::end_of("ab/cd", 8), "ab/cd");
    }

    #[test]
    fn a_start_without_settings_shows_the_grid_and_the_list_is_kept_where_chosen() {
        let (mut ui, mut app, _) = window("app-start-grid");
        // the columns are known once the listing has been laid out
        until(&mut ui, &mut app, |app| app.tab().across > 1);
        assert!(app.is_grid());
        press(&mut ui, &mut app, 'v', false);
        assert!(!app.is_grid());

        let (mut ui, mut app, _) = window_with("app-start-list", "view = details\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.frame(&mut app, &mut Vec::new());
        assert!(!app.is_grid() && app.tab().across == 1);
    }

    #[test]
    fn narrow_halves_still_name_their_folders() {
        let (mut ui, mut app, home) = window("app-two-narrow");
        std::fs::create_dir_all(home.join("box/quite-a-folder")).unwrap();
        go(&mut ui, &mut app, "box/quite-a-folder");
        until(&mut ui, &mut app, |app| app.tab().folder.path().ends_with("quite-a-folder"));
        app.toggle_two(&mut ui);
        app.changed(&mut ui);
        ui.resize(72, 30);
        frames(&mut ui, &mut app);
        ui.invalidate_all();
        ui.frame(&mut app, &mut Vec::new());
        let top = ui.screen().row_text(1);
        assert_eq!(top.matches("quite-a-folder").count(), 2, "{top}");
    }

    #[test]
    fn a_file_is_cut_pasted_and_put_back() {
        let (mut ui, mut app, home) = window("app-cut");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'j', false);
        press(&mut ui, &mut app, 'x', true);
        press(&mut ui, &mut app, 'k', false);
        press(&mut ui, &mut app, 'l', false);
        until(&mut ui, &mut app, |app| app.tab().folder.path().ends_with("box"));
        press(&mut ui, &mut app, 'v', true);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 1);
        assert!(home.join("box/note").exists() && !home.join("note").exists());
        assert_eq!(app.listing().targets(), [home.join("box/note")]);
        press(&mut ui, &mut app, 'u', false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 0);
        assert!(home.join("note").exists());
    }

    #[test]
    fn delete_goes_to_the_trash_of_the_given_folder() {
        let (mut ui, mut app, home) = window("app-trash");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'j', false);
        press(&mut ui, &mut app, 'D', false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 1);
        assert!(home.parent().unwrap().join("data/Trash/files/note").exists());
    }

    #[test]
    fn a_job_that_ends_leaves_the_marks_made_while_it_ran() {
        let (mut ui, mut app, home) = window("app-marks-kept");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        std::fs::write(home.join("box/more"), "x").unwrap();
        app.start(
            &mut ui,
            ops::Op::Copy { sources: vec![home.join("box/more")], into: home.clone() },
        );
        press(&mut ui, &mut app, 'j', false);
        press(&mut ui, &mut app, 'u', false);
        assert_eq!(app.jobs.len(), 1);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 3);
        assert_eq!(app.listing().targets(), [home.join("note")]);
    }

    #[test]
    fn a_folder_keeps_its_grid_and_size() {
        let (mut ui, mut app, home) = window_with("app-grid", "view = details\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'v', false);
        until(&mut ui, &mut app, |app| app.tab().across > 1);
        press(&mut ui, &mut app, '+', false);
        assert_eq!(app.tab().view.grid_size, GridSize::Large);
        press(&mut ui, &mut app, 'l', false);
        until(&mut ui, &mut app, |app| app.tab().folder.path().ends_with("box"));
        assert!(!app.is_grid());
        drop(app);
        let config = home.parent().unwrap().join("config/files");
        let settings = Settings::load(&config).settings;
        let own = Folders::load(&config).view(&home, &settings);
        assert_eq!((own.view, own.grid_size), (ViewKind::Grid, GridSize::Large));
    }

    #[test]
    fn a_typed_path_goes_to_a_file_in_its_folder() {
        let (mut ui, mut app, home) = window("app-path");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        std::fs::write(home.join("box/deep"), "x").unwrap();
        go(&mut ui, &mut app, "box/deep");
        until(&mut ui, &mut app, |app| app.listing().targets() == [home.join("box/deep")]);
    }

    #[test]
    fn a_typed_path_with_two_dots_names_the_folder_above() {
        let (mut ui, mut app, home) = window("app-dots");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        go(&mut ui, &mut app, "box");
        until(&mut ui, &mut app, |app| app.tab().folder.path().ends_with("box"));
        go(&mut ui, &mut app, "..");
        let above = home.canonicalize().unwrap();
        until(&mut ui, &mut app, |app| app.tab().folder.path() == above);
    }

    #[test]
    fn a_setting_is_done_and_written_down() {
        let (mut ui, mut app, home) = window("app-settings");
        std::fs::write(home.join(".dot"), "x").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let at = settings::OPTIONS.iter().position(|option| option.name == "hidden").unwrap();
        app.update(&mut ui, Msg::Set(at, "on".to_owned()));
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        let folder = app.env.settings.clone();
        until(&mut ui, &mut app, |_| Settings::load(&folder).settings.hidden);
        let at = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
        app.update(&mut ui, Msg::Set(at, "grid".to_owned()));
        app.changed(&mut ui);
        until(&mut ui, &mut app, |app| app.tab().across > 1);
        press(&mut ui, &mut app, ',', false);
        ui.frame(&mut app, &mut Vec::new());
    }

    #[test]
    fn several_are_renamed_at_once_and_an_archive_is_made_and_unpacked() {
        let (mut ui, mut app, home) = window("app-actions");
        for name in ["one.txt", "two.txt"] {
            std::fs::write(home.join(name), name).unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 4);
        let pair = vec![home.join("one.txt"), home.join("two.txt")];
        app.rename_many(&mut ui, pair.clone());
        app.rename_rule(&mut ui, rename_many::Field::Template, "n{n}{ext}".into());
        until(&mut ui, &mut app, |app| app.rename_chip_ready());
        app.rename_chip(&mut ui, 0);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("n2.txt").exists());
        assert!(!home.join("one.txt").exists());
        let pair = vec![home.join("n1.txt"), home.join("n2.txt")];
        app.compress(&mut ui, pair, &home, "both.zip");
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("both.zip").exists());
        app.extract(&mut ui, home.join("both.zip"), home.join("box"), None);
        until(&mut ui, &mut app, |app| {
            app.jobs.is_empty() && home.join("box/both/n1.txt").exists()
        });
    }

    #[test]
    fn a_grouped_folder_heads_its_sections_and_the_keys_step_over_them() {
        let (mut ui, mut app, home) = window_with("app-grouped", "view = details\n");
        std::fs::write(home.join("a.png"), "x").unwrap();
        std::fs::write(home.join("b.png"), "x").unwrap();
        app.settings.group = crate::read::Group::Kind;
        app.look_again(true);
        until(&mut ui, &mut app, |app| {
            app.listing().len() == 4
                && app.listing().shown.as_ref().is_some_and(|shown| shown.sections().len() == 3)
        });
        let shown = app.listing().shown.clone().unwrap();
        let sections: Vec<_> =
            shown.sections().map(|(row, name)| (row, name.into_owned())).collect();
        let said = |row, name: &str| (row, name.to_owned());
        assert_eq!(sections, [said(0, "Folders"), said(1, "Pictures"), said(3, "Other files")]);
        key(&mut ui, &mut app, Key::Home);
        for at in [1, 2, 3] {
            key(&mut ui, &mut app, Key::Down);
            assert_eq!(app.listing().cursor, at);
        }
    }

    #[test]
    fn rename_many_is_worked_with_the_keyboard_alone() {
        let (mut ui, mut app, home) = window("app-rename-keys");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.rename_many(&mut ui, vec![home.join("note")]);
        ui.frame(&mut app, &mut Vec::new());
        let find = ui.focused();
        key(&mut ui, &mut app, Key::Tab);
        press(&mut ui, &mut app, 'x', false);
        assert!(ui.focused() != find);
        key(&mut ui, &mut app, Key::Up);
        assert_eq!(ui.focused(), find);
        // past the last field a digit presses a button: 4 is Cancel
        for _ in 0..3 {
            key(&mut ui, &mut app, Key::Tab);
        }
        press(&mut ui, &mut app, '4', false);
        assert!(app.renaming.is_none());
    }

    #[test]
    fn a_locked_archive_asks_for_its_passphrase_at_once() {
        let (mut ui, mut app, home) = window("app-locked");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let made = std::process::Command::new("7z")
            .args(["a", "-psecret", "enc.zip", "note"])
            .current_dir(&home)
            .output()
            .unwrap();
        assert!(made.status.success());
        app.extract(&mut ui, home.join("enc.zip"), home.join("box"), None);
        until(&mut ui, &mut app, |app| app.jobs.is_empty());
        ui.frame(&mut app, &mut Vec::new());
        for ch in "guess".chars() {
            press(&mut ui, &mut app, ch, false);
        }
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.jobs.is_empty());
        ui.frame(&mut app, &mut Vec::new());
        let rows = (0..30)
            .map(|y| (0..100).map(|x| ui.screen().get(x, y).unwrap().ch()).collect::<String>());
        assert!(rows.collect::<String>().contains("Wrong passphrase for"));
        for ch in "secret".chars() {
            press(&mut ui, &mut app, ch, false);
        }
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
    }

    #[test]
    fn permissions_asked_for_in_a_burst_end_as_the_switches_say() {
        let (mut ui, mut app, home) = window("app-burst");
        std::fs::create_dir(home.join("pack.zip")).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        press(&mut ui, &mut app, 'a', true);
        assert!(app.archives().is_empty(), "a folder is no archive");
        app.open_permissions(&mut ui);
        for (bit, on) in [(0o400, false), (0o040, false), (0o400, true), (0o100, false)] {
            app.permit(&mut ui, bit, on);
        }
        until(&mut ui, &mut app, |app| app.jobs.is_empty());
        let mode =
            |name: &str| std::fs::metadata(home.join(name)).unwrap().permissions().mode() & 0o540;
        assert_eq!((mode("note"), mode("box")), (0o400, 0o400));
        for name in ["box", "pack.zip"] {
            std::fs::set_permissions(home.join(name), PermissionsExt::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn changes_still_waiting_outlive_the_dialog_that_asked_for_them() {
        let (mut ui, mut app, home) = window("app-waiting");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let mode = |name: &str| std::fs::metadata(home.join(name)).unwrap().permissions().mode();
        for name in ["note", "box"] {
            std::fs::set_permissions(home.join(name), PermissionsExt::from_mode(0o700)).unwrap();
        }
        until(&mut ui, &mut app, |app| {
            let shown = app.listing().shown.as_ref();
            shown.is_some_and(|shown| {
                shown.iter().all(|entry| entry.facts.is_some_and(|f| f.mode & 0o777 == 0o700))
            })
        });
        press(&mut ui, &mut app, 'j', false);
        app.open_permissions(&mut ui);
        app.permit(&mut ui, 0o004, true);
        app.permit(&mut ui, 0o040, true);
        press(&mut ui, &mut app, 'k', false);
        app.open_permissions(&mut ui);
        until(&mut ui, &mut app, |app| app.jobs.is_empty());
        assert_eq!(mode("note") & 0o044, 0o044);
        assert_eq!(mode("box") & 0o044, 0);
    }

    #[test]
    fn large_and_back_gives_the_keyboard_to_the_folder() {
        let (mut ui, mut app, _) = window("app-focus");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        for leave in [Key::Space, Key::Escape] {
            key(&mut ui, &mut app, Key::Space);
            until(&mut ui, &mut app, |app| app.open.is_some());
            press(&mut ui, &mut app, 'w', true);
            assert_eq!(app.tabs.len(), 1, "the list has no keys while it is covered");
            key(&mut ui, &mut app, leave);
            until(&mut ui, &mut app, |app| app.open.is_none());
            let row = app.listing().cursor;
            key(&mut ui, &mut app, if row == 0 { Key::Down } else { Key::Up });
            assert_ne!(app.listing().cursor, row);
        }
    }

    #[test]
    fn the_preview_beside_is_put_away_while_the_large_one_covers_it() {
        let (mut ui, mut app, _) = window("app-covered");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'j', false);
        press(&mut ui, &mut app, 'i', false);
        ui.frame(&mut app, &mut Vec::new());
        assert!(app.side);
        let side = |ui: &mut Ui<Files>, app: &Files| {
            ui.get_mut(app.panes.side).and_then(|preview| preview.path().map(Path::to_owned))
        };
        let shown = side(&mut ui, &app);
        assert!(shown.is_some());
        key(&mut ui, &mut app, Key::Space);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(side(&mut ui, &app), None);
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(side(&mut ui, &app), shown);
    }

    #[test]
    fn the_preview_beside_reads_the_videos_next_to_the_cursor_ahead() {
        let (mut ui, mut app, home) = window("app-ahead");
        for name in ["o1.mp4", "o2.mp4", "o3.mp4", "o4.txt"] {
            std::fs::write(home.join(name), name).unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 6);
        press(&mut ui, &mut app, 'i', false);
        for _ in 0..3 {
            key(&mut ui, &mut app, Key::Right);
        }
        ui.frame(&mut app, &mut Vec::new());
        let side = ui.get_mut(app.panes.side).unwrap();
        let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
        let shown = side.path().map(name).unwrap();
        let expected: Vec<String> = side.expected().iter().map(|path| name(path)).collect();
        assert_eq!((shown.as_str(), expected), ("o2.mp4", vec!["o3.mp4".into(), "o1.mp4".into()]));
    }

    #[test]
    fn a_file_written_anew_stays_where_it_was_read() {
        let (mut ui, mut app, home) = window("app-anew");
        let lines = |word: &str| (1..=200).map(|n| format!("{word} {n}.\n")).collect::<String>();
        std::fs::write(home.join("note"), lines("old")).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let seen = |ui: &mut Ui<Files>, app: &mut Files, words: &str| {
            let limit = Instant::now() + Duration::from_secs(5);
            loop {
                ui.frame(app, &mut Vec::new());
                let all: String = (0..30).map(|y| ui.screen().row_text(y)).collect();
                if all.contains(words) {
                    return all;
                }
                assert!(Instant::now() < limit, "no {words:?} in {all}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        press(&mut ui, &mut app, 'j', false);
        for side in [true, false] {
            if side {
                press(&mut ui, &mut app, 'i', false);
            } else {
                key(&mut ui, &mut app, Key::Space);
            }
            let (word, next) = if side { ("old", "newer") } else { ("newer", "newest") };
            seen(&mut ui, &mut app, &format!("{word} 1."));
            // the viewer lies over all of the window, and its text around the middle
            let at = if side { ui.rect(app.panes.side) } else { qxtui::Rect::new(0, 0, 100, 30) };
            let (x, y, px, py) = (at.x + at.w / 2, at.y + at.h / 2, -1, -1);
            let (kind, button) = (MouseKind::WheelDown, 0);
            let (shift, ctrl, alt) = (false, false, false);
            for _ in 0..14 {
                let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
                ui.dispatch_mouse(&mut app, &event);
            }
            seen(&mut ui, &mut app, &format!("{word} 50."));
            std::fs::write(home.join("note"), lines(next)).unwrap();
            let all = seen(&mut ui, &mut app, &format!("{next} 50."));
            assert!(!all.contains(&format!("{next} 1.")), "{all}");
        }
    }

    #[test]
    fn the_preview_goes_below_and_comes_back_there() {
        let (mut ui, mut app, _) = window("app-below");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let at = settings::OPTIONS.iter().position(|option| option.name == "preview").unwrap();
        app.update(&mut ui, Msg::Set(at, "below".to_owned()));
        for _ in 0..2 {
            ui.frame(&mut app, &mut Vec::new());
            let (folder, side) = (ui.rect(app.pane()), ui.rect(app.panes.side));
            assert!(side.y >= folder.y + folder.h && side.w == folder.w, "{folder:?} {side:?}");
            press(&mut ui, &mut app, 'i', false);
            ui.frame(&mut app, &mut Vec::new());
            press(&mut ui, &mut app, 'i', false);
        }
    }

    #[test]
    fn q_quits_from_wherever_the_keys_are() {
        let (mut ui, mut app, _) = window("app-q");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.frame(&mut app, &mut Vec::new());
        let q = |ui: &mut Ui<Files>, app: &mut Files, place: &str| {
            let before = app.asked_to_quit;
            press(ui, app, 'q', false);
            ui.frame(app, &mut Vec::new());
            assert_eq!(app.asked_to_quit, before + 1, "{place}");
        };
        let click = |ui: &mut Ui<Files>, app: &mut Files, x: i32, y: i32| {
            for kind in [MouseKind::Press, MouseKind::Release] {
                let (px, py, button, shift, ctrl, alt) = (-1, -1, 0, false, false, false);
                let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
                ui.dispatch_mouse(app, &event);
            }
            ui.frame(app, &mut Vec::new());
        };
        q(&mut ui, &mut app, "the list");
        app.set_view(ViewKind::Grid);
        ui.frame(&mut app, &mut Vec::new());
        q(&mut ui, &mut app, "the grid");
        app.set_view(ViewKind::Details);
        // an empty row of each
        click(&mut ui, &mut app, 2, 18);
        ui.focus(app.panes.side);
        ui.frame(&mut app, &mut Vec::new());
        assert_ne!(ui.focused(), Some(app.pane().into()));
        q(&mut ui, &mut app, "the sidebar");
        // there it is a letter, until the path is left
        click(&mut ui, &mut app, 49, 1);
        press(&mut ui, &mut app, 'q', false);
        assert!(app.writing.is_some() && app.asked_to_quit == 3);
        key(&mut ui, &mut app, Key::Escape);
        q(&mut ui, &mut app, "the path");
        let setting = settings::OPTIONS.iter().position(|option| option.name == "preview").unwrap();
        for place in ["right", "below"] {
            app.set(&mut ui, setting, place);
            if !app.side {
                press(&mut ui, &mut app, 'i', false);
            }
            for _ in 0..3 {
                ui.frame(&mut app, &mut Vec::new());
            }
            ui.focus(app.panes.side);
            q(&mut ui, &mut app, place);
            assert!(app.side, "q leaves it standing");
            key(&mut ui, &mut app, Key::Escape);
            assert!(app.side && ui.focused() == Some(app.pane().into()), "{place}");
            ui.focus(app.panes.side);
            press(&mut ui, &mut app, 'i', false);
            ui.frame(&mut app, &mut Vec::new());
            assert!(!app.side && ui.focused() == Some(app.pane().into()), "{place}");
        }
        for close in [Key::Char, Key::Escape] {
            key(&mut ui, &mut app, Key::Space);
            until(&mut ui, &mut app, |app| app.open.is_some());
            let before = app.asked_to_quit;
            match close {
                Key::Char => press(&mut ui, &mut app, 'q', false),
                _ => key(&mut ui, &mut app, close),
            }
            until(&mut ui, &mut app, |app| app.open.is_none());
            assert_eq!(app.asked_to_quit, before, "{close:?} closes the viewer");
        }
        q(&mut ui, &mut app, "after the viewer");
        press(&mut ui, &mut app, 's', false);
        ui.frame(&mut app, &mut Vec::new());
        let before = app.asked_to_quit;
        typed(&mut ui, &mut app, "no");
        typed(&mut ui, &mut app, "q");
        assert_eq!(app.asked_to_quit, before, "a letter where one types");
        key(&mut ui, &mut app, Key::Backspace);
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        ui.focus(app.pane());
        q(&mut ui, &mut app, "the hits");
        let here = app.tab().folder.path().to_owned();
        app.update(&mut ui, Msg::ShowUsage(here));
        ui.frame(&mut app, &mut Vec::new());
        assert!(app.tab().usage.is_some());
        q(&mut ui, &mut app, "disk use");
    }

    #[test]
    fn a_preview_folded_by_a_small_window_keeps_no_keys() {
        let (mut ui, mut app, _) = window("app-folded");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        for _ in 0..3 {
            ui.frame(&mut app, &mut Vec::new());
        }
        ui.focus(app.panes.side);
        ui.resize(40, 30);
        for _ in 0..3 {
            ui.frame(&mut app, &mut Vec::new());
        }
        key(&mut ui, &mut app, Key::Space);
        // the folder's Space, at the first press
        until(&mut ui, &mut app, |app| app.open.is_some());
    }

    /// Until what was asked for shows and is laid out.
    pub fn frames(ui: &mut Ui<Files>, app: &mut Files) {
        until(ui, app, |app| app.before.is_none());
        for _ in 0..3 {
            ui.frame(app, &mut Vec::new());
        }
    }

    /// Draws until the tab strip names `title`, which follows the folder's opening.
    fn drawn_tab(ui: &mut Ui<Files>, app: &mut Files, title: &str) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !ui.screen().row_text(0).contains(title) {
            assert!(Instant::now() < limit, "no tab {title}: {}", ui.screen().row_text(0));
            ui.turn(app);
            ui.frame(app, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_smaller_window_keeps_the_chosen_row_in_sight() {
        let (mut ui, mut app, home) = window("app-squeezed");
        for n in 0..60 {
            std::fs::write(home.join(format!("file{n:02}")), "y").unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 62);
        let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
        for mode in ["details", "grid"] {
            app.set(&mut ui, view, mode);
            app.changed(&mut ui);
            ui.resize(100, 40);
            frames(&mut ui, &mut app);
            key(&mut ui, &mut app, Key::Home);
            for _ in 0..3 {
                key(&mut ui, &mut app, Key::Down);
            }
            frames(&mut ui, &mut app);
            let entry = app.listing().entry(app.listing().cursor).unwrap();
            let name = entry.name.to_str().unwrap().to_owned();
            let shows = |ui: &Ui<Files>, h| (0..h).any(|y| ui.screen().row_text(y).contains(&name));
            assert!(shows(&ui, 40), "{mode}: {name}");
            ui.resize(100, 14);
            frames(&mut ui, &mut app);
            assert!(shows(&ui, 14), "{mode}: {name}");
        }
    }

    pub fn click(ui: &mut Ui<Files>, app: &mut Files, x: i32, y: i32) {
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (px, py, button, shift, ctrl, alt) = (-1, -1, 0, false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(app, &event);
        }
        frames(ui, app);
    }

    /// Two halves, the right one in `box`, which holds `inner`, and in use.
    pub(super) fn two_halves(test: &str) -> (Ui<Files>, Files, PathBuf) {
        let (mut ui, mut app, home) = window(test);
        std::fs::write(home.join("box/inner"), "y").unwrap();
        app.settings.ask_trash = false;
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        key(&mut ui, &mut app, Key::F3);
        key(&mut ui, &mut app, Key::Tab);
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.open(&mut ui, home.join("box"));
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        frames(&mut ui, &mut app);
        app.listing_mut().pick_all();
        (ui, app, home)
    }

    fn other(app: &Files) -> &Tab {
        app.tabs[app.current].other.as_deref().unwrap()
    }

    #[test]
    fn no_key_acts_on_the_half_not_in_use() {
        let (mut ui, mut app, home) = two_halves("app-two-keys");
        // the other half has `note` chosen
        key(&mut ui, &mut app, Key::Tab);
        app.listing_mut().pick_all();
        key(&mut ui, &mut app, Key::Tab);
        assert_eq!(app.tab().folder.path(), home.join("box"));
        let inner = home.join("box/inner");
        press(&mut ui, &mut app, 'x', true);
        assert_eq!(app.held, HashSet::from([inner.clone()]), "cut");
        press(&mut ui, &mut app, 'r', false);
        frames(&mut ui, &mut app);
        typed(&mut ui, &mut app, "2");
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && !inner.exists());
        assert!(home.join("note").exists() && home.join("box").is_dir(), "rename");
        // the list is read anew, and then Del is for the new name
        let renamed = [home.join("box/inner2")];
        until(&mut ui, &mut app, |app| app.listing().targets() == renamed);
        key(&mut ui, &mut app, Key::Delete);
        for _ in 0..200 {
            frames(&mut ui, &mut app);
            std::thread::sleep(Duration::from_millis(2));
        }
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && app.listing().len() == 0);
        assert!(home.join("note").exists() && home.join("box").is_dir(), "Del");
    }

    #[test]
    fn what_is_chosen_is_copied_and_moved_to_the_other_side() {
        let (mut ui, mut app, home) = two_halves("app-two-copy");
        press(&mut ui, &mut app, 'C', false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("inner").exists());
        assert!(home.join("box/inner").exists());
        // what lands shows in the half that was not asked
        until(&mut ui, &mut app, |app| other(app).listing.len() == 3);
        std::fs::remove_file(home.join("inner")).unwrap();
        press(&mut ui, &mut app, 'M', false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("inner").exists());
        assert!(!home.join("box/inner").exists());
    }

    #[test]
    fn a_click_takes_a_half_into_use_and_each_keeps_its_own() {
        let (mut ui, mut app, home) = two_halves("app-two-click");
        let [left, right] = app.panes.folder;
        let (l, r) = (ui.rect(left), ui.rect(right));
        assert!(l.w > 20 && r.w > 20 && l.right() < r.x, "{l:?} {r:?}");
        // a search stays where it was made
        press(&mut ui, &mut app, 's', false);
        frames(&mut ui, &mut app);
        typed(&mut ui, &mut app, "inner");
        until(&mut ui, &mut app, found);
        // on the empty ground of the left
        click(&mut ui, &mut app, l.x + 3, l.bottom() - 2);
        assert!(app.tab().find.is_none() && app.tab().folder.path() == home);
        assert_eq!(ui.focused(), Some(left.into()));
        assert!(other(&app).find.is_some());
        // disk use is a view of one half
        let here = app.tab().folder.path().to_owned();
        app.update(&mut ui, Msg::ShowUsage(here));
        frames(&mut ui, &mut app);
        key(&mut ui, &mut app, Key::Tab);
        assert!(app.tab().usage.is_none() && app.tab().find.is_some());
        assert!(other(&app).usage.is_some());
        assert!(ui.rect(right).w > 20 && ui.rect(left).w == 0, "rings in the left");
        key(&mut ui, &mut app, Key::Tab);
        assert!(app.tab().usage.is_some());
        key(&mut ui, &mut app, Key::Tab);
        // closing keeps the half in use, here the right one, and F3 gives it a partner again
        key(&mut ui, &mut app, Key::F3);
        frames(&mut ui, &mut app);
        assert!(app.tab().other.is_none() && app.tab().find.is_some());
        assert!(ui.rect(right).w > 70, "{:?}", ui.rect(right));
        key(&mut ui, &mut app, Key::F3);
        frames(&mut ui, &mut app);
        assert!(ui.rect(left).w > 20 && ui.rect(right).w > 20);
        // too narrow for two: the half in use alone, and the other comes back with the room
        ui.resize(60, 30);
        frames(&mut ui, &mut app);
        assert!(ui.rect(right).w > 30 && ui.rect(left).w == 0, "{:?}", ui.rect(left));
        ui.resize(100, 30);
        frames(&mut ui, &mut app);
        assert!(ui.rect(left).w > 20 && ui.rect(right).w > 20);
    }

    #[test]
    fn new_tabs_start_with_two_when_set() {
        let (mut ui, mut app, _) = window("app-two-set");
        let split = settings::OPTIONS.iter().position(|option| option.name == "split").unwrap();
        app.set(&mut ui, split, "on");
        assert!(app.tab().other.is_some());
        press(&mut ui, &mut app, 't', true);
        frames(&mut ui, &mut app);
        assert!(app.tabs.len() == 2 && app.tab().other.is_some());
        app.set(&mut ui, split, "off");
        assert!(app.tab().other.is_none());
    }

    /// The folder's and the preview's rects once all is laid out.
    fn pair(ui: &mut Ui<Files>, app: &mut Files) -> (qxtui::Rect, qxtui::Rect) {
        for _ in 0..3 {
            ui.frame(app, &mut Vec::new());
        }
        (ui.rect(app.pane()), ui.rect(app.panes.side))
    }

    fn drag(ui: &mut Ui<Files>, app: &mut Files, from: (i32, i32), to: (i32, i32)) {
        for (kind, (x, y)) in
            [(MouseKind::Press, from), (MouseKind::Motion, to), (MouseKind::Release, to)]
        {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(app, &event);
            ui.frame(app, &mut Vec::new());
        }
    }

    #[test]
    fn the_preview_keeps_the_size_its_line_was_given_beside_and_under() {
        let (mut ui, mut app, _) = window("app-resize");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'i', false);
        let (folder, side) = pair(&mut ui, &mut app);
        let usual = side.w;
        assert!(
            (folder.w - usual).abs() <= 2 && usual <= PREVIEW,
            "half each: {folder:?} {side:?}"
        );
        let line = (folder.right(), folder.y + 2);
        drag(&mut ui, &mut app, line, (line.0 + 8, line.1));
        assert_eq!(pair(&mut ui, &mut app).1.w, usual - 8);
        assert_eq!(app.settings.preview_width, usual as u32 - 8);
        press(&mut ui, &mut app, '>', false);
        assert_eq!(pair(&mut ui, &mut app).1.w, usual - 6);
        press(&mut ui, &mut app, '<', false);
        press(&mut ui, &mut app, '<', false);
        assert_eq!(pair(&mut ui, &mut app).1.w, usual - 10);

        let at = settings::OPTIONS.iter().position(|option| option.name == "preview").unwrap();
        app.set(&mut ui, at, "below");
        let (folder, side) = pair(&mut ui, &mut app);
        assert!(side.w == folder.w && side.y == folder.bottom() + 1, "{folder:?} {side:?}");
        let tall = side.h;
        press(&mut ui, &mut app, '>', false);
        assert_eq!(pair(&mut ui, &mut app).1.h, tall + 2);
        assert_eq!(app.settings.preview_height, tall as u32 + 2);
        app.set(&mut ui, at, "right");
        assert_eq!(pair(&mut ui, &mut app).1.w, usual - 10, "each keeps its own");

        // put away, the folder has all of it
        press(&mut ui, &mut app, 'i', false);
        let wide = pair(&mut ui, &mut app).0.w;
        press(&mut ui, &mut app, 'i', false);
        let (folder, side) = pair(&mut ui, &mut app);
        assert_eq!((wide, side.w), (folder.w + 1 + side.w, usual - 10));

        // too small for both, it folds away, and comes back
        ui.resize(50, 30);
        assert_eq!(pair(&mut ui, &mut app).1.w, 0);
        ui.resize(100, 30);
        assert_eq!(pair(&mut ui, &mut app).1.w, usual - 10);

        // two clicks on the line put it back
        let folder = pair(&mut ui, &mut app).0;
        let line = (folder.right(), folder.y + 2);
        for _ in 0..2 {
            drag(&mut ui, &mut app, line, line);
        }
        assert_eq!(pair(&mut ui, &mut app).1.w, usual);
        assert_eq!(app.settings.preview_width, 0);
    }

    #[test]
    fn one_click_or_two_open_a_folder_and_the_middle_one_opens_a_tab() {
        let (mut ui, mut app, home) = window("app-clicks");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.frame(&mut app, &mut Vec::new());
        let pane = ui.rect(app.pane());
        // the folder "box" is the first row under the head
        let row = (pane.y..pane.y + pane.h)
            .find(|&y| Pane::index(&app, pane.w, 4, y - pane.y) == Some(0))
            .unwrap();
        let click = |ui: &mut Ui<Files>, app: &mut Files, button| {
            for kind in [MouseKind::Press, MouseKind::Release] {
                let (x, y, px, py) = (pane.x + 4, row, -1, -1);
                let (shift, ctrl, alt) = (false, false, false);
                let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
                ui.dispatch_mouse(app, &event);
            }
            ui.frame(app, &mut Vec::new());
        };
        click(&mut ui, &mut app, 0);
        assert_eq!(app.tab().folder.path(), home);
        click(&mut ui, &mut app, 1);
        assert_eq!((app.tabs.len(), app.tab().folder.path()), (2, home.join("box").as_path()));
        app.close_tab(&mut ui, 1);
        ui.frame(&mut app, &mut Vec::new());
        let at = settings::OPTIONS.iter().position(|option| option.name == "open").unwrap();
        app.update(&mut ui, Msg::Set(at, "single".to_owned()));
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.frame(&mut app, &mut Vec::new());
        click(&mut ui, &mut app, 0);
        until(&mut ui, &mut app, |app| app.tab().folder.path() == home.join("box"));
    }

    /// What the large preview of the half `at` shows.
    fn large(ui: &mut Ui<Files>, app: &Files, at: usize) -> Option<PathBuf> {
        ui.get_mut(app.panes.large[at]).and_then(|preview| preview.path().map(Path::to_owned))
    }

    #[test]
    fn a_gallery_shows_the_cursor_large_over_a_strip_that_the_arrows_walk() {
        let (mut ui, mut app, home) = window_with("app-gallery", "view = gallery\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        press(&mut ui, &mut app, 'i', false);
        frames(&mut ui, &mut app);

        // the folder comes first, and stands as its sign and what it is
        let at = usize::from(app.sides().right);
        assert_eq!(large(&mut ui, &app, at), Some(home.join("box")));
        until(&mut ui, &mut app, |_| true);
        let limit = Instant::now() + Duration::from_secs(5);
        while !screen(&ui).contains("A folder") {
            assert!(Instant::now() < limit, "{}", screen(&ui));
            until(&mut ui, &mut app, |_| true);
        }
        // the file is not shown a second time beside
        assert!(ui.style(app.panes.side).unwrap().collapsed);

        let pane = ui.rect(app.pane());
        let large_at = ui.rect(app.panes.large[at]);
        assert!(large_at.h > pane.h / 2 && large_at.bottom() < pane.bottom(), "{large_at:?}");
        key(&mut ui, &mut app, Key::Right);
        frames(&mut ui, &mut app);
        assert_eq!(large(&mut ui, &app, at), Some(home.join("note")));
        key(&mut ui, &mut app, Key::Left);
        assert_eq!(app.listing().cursor, 0);

        // the strip is clicked as any view is
        let (x, y) = (0..pane.h)
            .flat_map(|y| (0..pane.w).map(move |x| (x, y)))
            .find(|&(x, y)| Pane::index(&app, pane.w, x, y) == Some(1))
            .unwrap();
        assert!(y > large_at.h, "{y} in {large_at:?}");
        click(&mut ui, &mut app, pane.x + x, pane.y + y);
        assert_eq!(app.listing().cursor, 1);
        assert_eq!(large(&mut ui, &app, at), Some(home.join("note")));

        // the other views have no large preview, and the side one is back
        press(&mut ui, &mut app, '1', true);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        assert_eq!(ui.parent(app.panes.large[at]), None);
        assert_eq!(large(&mut ui, &app, at), None);
    }

    #[test]
    fn a_gallery_of_many_files_wants_only_the_pictures_in_view() {
        let (mut ui, mut app, home) = window_with("app-gallery-many", "view = gallery\n");
        for at in 0..400 {
            std::fs::write(home.join(format!("p{at:03}.png")), "x").unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 402);
        frames(&mut ui, &mut app);
        let shown = app.arrange(&mut ui);
        let shown = shown[usize::from(app.sides().right)].clone().unwrap();
        assert!(shown.start == 0 && shown.len() < 20, "{shown:?}");

        // the end comes into view with the cursor, and nothing of the middle
        key(&mut ui, &mut app, Key::End);
        frames(&mut ui, &mut app);
        let shown = app.arrange(&mut ui);
        let shown = shown[usize::from(app.sides().right)].clone().unwrap();
        assert!(shown.end == 402 && shown.len() < 20, "{shown:?}");
    }

    #[test]
    fn a_strip_too_low_for_pictures_is_one_of_names() {
        let (mut ui, mut app, _) = window_with("app-gallery-low", "view = gallery\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.resize(80, 14);
        frames(&mut ui, &mut app);
        let pane = ui.rect(app.pane());
        let row = ui.screen().row_text(pane.bottom() - 1);
        assert!(row.contains("box") && row.contains("note"), "{}", screen(&ui));
    }

    /// A window that shows `n000` and on, so many of them, after a box and a note, by `settings`.
    pub(super) fn numbered(test: &str, settings: &str, many: usize) -> (Ui<Files>, Files, PathBuf) {
        let (mut ui, mut app, home) = window_with(test, settings);
        for at in 0..many {
            std::fs::write(home.join(format!("n{at:03}")), "x").unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == many + 2);
        frames(&mut ui, &mut app);
        (ui, app, home)
    }

    fn wheel(ui: &mut Ui<Files>, app: &mut Files, at: Point, kind: MouseKind) {
        let (px, py, button, shift, ctrl, alt) = (-1, -1, 0, false, false, false);
        let event = MouseEvent { x: at.x, y: at.y, button, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
        frames(ui, app);
    }

    #[test]
    fn compact_fills_columns_downwards_and_the_arrows_go_between_them() {
        let (mut ui, mut app, _) = numbered("app-compact", "view = compact\n", 300);
        let pane = ui.rect(app.pane());
        let first = ui.screen().row_text(pane.y);
        // the first row holds the box and the names that many rows further on
        let rows = pane.h as usize - 1;
        let named = |at: usize| format!("n{:03}", at - 1);
        assert!(first.contains("box") && first.contains(&named(rows)), "{first}");
        assert!(first.contains(&named(2 * rows)), "{first}");

        for (press, cursor) in [(Key::Down, 1), (Key::Right, rows + 1), (Key::Down, rows + 2)] {
            key(&mut ui, &mut app, press);
            assert_eq!(app.listing().cursor, cursor);
        }
        key(&mut ui, &mut app, Key::Left);
        assert_eq!(app.listing().cursor, 2);
        // the end is in view, and no column before it is cut
        key(&mut ui, &mut app, Key::End);
        frames(&mut ui, &mut app);
        assert!(app.listing().offset > 0 && screen(&ui).contains("n299"), "{}", screen(&ui));
        let end = app.listing().offset;

        // the wheel goes by columns, either way it is turned
        let middle = Point::new(pane.x + 9, pane.y + 3);
        wheel(&mut ui, &mut app, middle, MouseKind::WheelUp);
        assert_eq!(app.listing().offset, end - 1);
        wheel(&mut ui, &mut app, middle, MouseKind::WheelLeft);
        assert_eq!(app.listing().offset, end - 2);
        wheel(&mut ui, &mut app, middle, MouseKind::WheelRight);
        assert_eq!(app.listing().offset, end - 1);

        // so does the bar below them, which is on no entry
        click(&mut ui, &mut app, pane.x, pane.bottom() - 1);
        frames(&mut ui, &mut app);
        assert_eq!((app.listing().offset, app.listing().cursor), (0, 301));
        click(&mut ui, &mut app, pane.right() - 1, pane.bottom() - 1);
        frames(&mut ui, &mut app);
        assert_eq!(app.listing().offset, end);

        let offset = app.listing().offset as usize;
        click(&mut ui, &mut app, pane.x + 6, pane.y + 4);
        assert_eq!(app.listing().cursor, offset * rows + 4);
        assert!(app.listing().is_selected(offset * rows + 4));
    }

    #[test]
    fn compact_names_its_groups_over_their_columns() {
        let settings = "view = compact\ngroup = letter\n";
        let (mut ui, mut app, home) = numbered("app-compact-groups", settings, 3);
        std::fs::write(home.join("apple"), "x").unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 6);
        frames(&mut ui, &mut app);
        let pane = ui.rect(app.pane());
        let (heads, names) = (ui.screen().row_text(pane.y), ui.screen().row_text(pane.y + 1));
        let at = |row: &str, text: &str| row.find(text).map(|at| row[..at].chars().count());
        // each group begins a column: what it is called, and its first name below that
        assert!(at(&heads, "N").is_some() && at(&names, "n000").is_some(), "{}", screen(&ui));
        assert!(at(&heads, "N").unwrap().abs_diff(at(&names, "n000").unwrap()) < 5, "{heads}");
        assert!(at(&heads, "A").unwrap() < at(&heads, "N").unwrap(), "{heads}");
        // sideways from the last group is the one before it
        key(&mut ui, &mut app, Key::End);
        key(&mut ui, &mut app, Key::Left);
        let on = app.listing().entry(app.listing().cursor).unwrap();
        assert_eq!(on.name, "apple");
    }

    #[test]
    fn what_is_dropped_on_a_folder_in_compact_goes_into_it() {
        let (mut ui, mut app, home, from, input) = dropping("app-compact-drop");
        app.set_view(ViewKind::Compact);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        drop_on(&mut ui, &mut app, &input, "box", &from.join("c"));
        until(&mut ui, &mut app, |_| home.join("box/c").exists());
        // the view is remembered as any is
        assert_eq!(app.look_at(&home, Look::default()).0.view, ViewKind::Compact);
    }

    #[test]
    fn roomy_rows_leave_air_and_are_still_clicked() {
        let (mut ui, mut app, _) = window_with("app-roomy", "view = details\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        ui.frame(&mut app, &mut Vec::new());
        let pane = ui.rect(app.pane());
        let rows = |app: &Files, at| {
            (0..pane.h).filter(|&y| Pane::index(app, pane.w, 4, y) == Some(at)).count()
        };
        assert_eq!((rows(&app, 0), rows(&app, 1)), (1, 1));
        let at = settings::OPTIONS.iter().position(|option| option.name == "rows").unwrap();
        app.update(&mut ui, Msg::Set(at, "roomy".to_owned()));
        frames(&mut ui, &mut app);
        assert_eq!((rows(&app, 0), rows(&app, 1)), (2, 2));
    }

    /// The window on a folder with something to count, in disk use and counted.
    fn counted(test: &str) -> (Ui<Files>, Files, PathBuf) {
        let (mut ui, mut app, home) = window(test);
        std::fs::write(home.join("box/big"), vec![1; 300_000]).unwrap();
        std::fs::write(home.join("box/small"), vec![1; 5_000]).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.update(&mut ui, Msg::ShowUsage(home.clone()));
        until(&mut ui, &mut app, |app| app.viewing.is_some());
        settle(&mut ui, &mut app);
        (ui, app, home)
    }

    /// Draws until the count's news has come in.
    pub(super) fn settle(ui: &mut Ui<Files>, app: &mut Files) {
        for _ in 0..50 {
            ui.frame(app, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn on(ui: &mut Ui<Files>, app: &mut Files) -> Option<PathBuf> {
        let usage = app.tab().usage.as_ref()?;
        let keys = ui.get_mut(app.viewing?)?.on()?;
        usage.path(&keys)
    }

    #[test]
    fn disk_use_is_gone_into_and_out_of_by_the_keys_of_the_history() {
        let (mut ui, mut app, home) = counted("disk_history");
        // End with nothing chosen is the last row, the smallest
        key(&mut ui, &mut app, Key::End);
        assert_eq!(on(&mut ui, &mut app), Some(home.join("note")));
        key(&mut ui, &mut app, Key::Home);
        key(&mut ui, &mut app, Key::Enter);
        assert_eq!(app.tab().folder.path(), home.join("box"));
        assert!(app.tab().usage.is_some());
        key(&mut ui, &mut app, Key::Backspace);
        assert_eq!(app.tab().folder.path(), home);
        assert!(app.tab().usage.is_some());
        // two steps back: into box again, then out of it to where disk use was entered
        press_alt(&mut ui, &mut app, Key::Left);
        press_alt(&mut ui, &mut app, Key::Left);
        assert_eq!(app.tab().folder.path(), home);
        assert!(app.tab().usage.is_some());
        press_alt(&mut ui, &mut app, Key::Left);
        assert!(app.tab().usage.is_none());
        press_alt(&mut ui, &mut app, Key::Right);
        assert!(app.tab().usage.is_some());
    }

    #[test]
    fn the_picture_of_disk_use_is_the_settings_one_while_open_and_after() {
        let (mut ui, mut app, _) = counted("disk_pictured");
        let choice =
            |ui: &mut Ui<Files>, app: &Files| ui.get_mut(app.viewing.unwrap()).unwrap().choice();
        assert_eq!(choice(&mut ui, &app), ("rings", 2));
        let set = |name| settings::OPTIONS.iter().position(|option| option.name == name).unwrap();
        app.update(&mut ui, Msg::Set(set("disk-look"), "graph".to_owned()));
        app.update(&mut ui, Msg::Set(set("disk-levels"), "3".to_owned()));
        assert_eq!(choice(&mut ui, &app), ("graph", 3));
        press(&mut ui, &mut app, '[', false);
        assert_eq!(choice(&mut ui, &app), ("graph", 2));
        assert_eq!(app.settings.disk_levels, 2);
    }

    #[test]
    fn leaving_disk_use_and_coming_back_counts_once() {
        let (mut ui, mut app, home) = counted("disk_once");
        key(&mut ui, &mut app, Key::Escape);
        assert!(app.tab().usage.is_none());
        app.open(&mut ui, home.join("box"));
        app.show_usage(&mut ui, home.join("box"));
        app.changed(&mut ui);
        assert_eq!(app.counts.made(), 1);
        // above what was counted a new count begins
        app.open(&mut ui, home.parent().unwrap().to_owned());
        assert!(app.tab().usage.is_none());
        app.show_usage(&mut ui, home.parent().unwrap().to_owned());
        assert_eq!(app.counts.made(), 2);
    }

    #[test]
    fn what_is_trashed_from_disk_use_leaves_the_picture_and_can_be_brought_back() {
        let (mut ui, mut app, home) = counted("disk_trash");
        app.settings.ask_trash = false;
        key(&mut ui, &mut app, Key::Enter);
        key(&mut ui, &mut app, Key::Home);
        assert_eq!(on(&mut ui, &mut app), Some(home.join("box/big")));
        key(&mut ui, &mut app, Key::Delete);
        let gone = home.join("box/big");
        until(&mut ui, &mut app, |_| !gone.exists());
        settle(&mut ui, &mut app);
        key(&mut ui, &mut app, Key::Home);
        assert_eq!(on(&mut ui, &mut app), Some(home.join("box/small")));
        press(&mut ui, &mut app, 'u', false);
        until(&mut ui, &mut app, |_| gone.exists());
        settle(&mut ui, &mut app);
        key(&mut ui, &mut app, Key::Home);
        assert_eq!(on(&mut ui, &mut app), Some(gone));
    }

    fn screen(ui: &Ui<Files>) -> String {
        (0..30).map(|y| ui.screen().row_text(y) + "\n").collect()
    }

    #[test]
    fn a_dot_the_keys_rest_on_gets_a_card_which_the_next_key_takes_away() {
        let (mut ui, mut app, _) = counted("disk_card");
        let card = |app: &Files| app.tab().usage.as_ref().and_then(|usage| usage.card);
        // tiles, then the graph, where the folder is the first and largest; the key is there
        // before the graph was ever painted, and no dot has a place yet
        press(&mut ui, &mut app, 't', false);
        key(&mut ui, &mut app, Key::Home);
        assert!(card(&app).is_none(), "{}", screen(&ui));
        // one wait and no other key: a graph at rest is not looked over again
        frames(&mut ui, &mut app);
        std::thread::sleep(Duration::from_millis(450));
        frames(&mut ui, &mut app);
        assert!(card(&app).is_some(), "{}", screen(&ui));
        settle(&mut ui, &mut app);
        let said = screen(&ui);
        for words in ["315 kB", "big", "303 kB", "%", "Today"] {
            assert!(said.contains(words), "{words}: {said}");
        }
        let at = app.tab().usage.as_ref().and_then(|usage| usage.card);
        let dot = at.and_then(|card| ui.get_mut(card)).map(|card| card.dot()).unwrap();
        press(&mut ui, &mut app, '0', false);
        frames(&mut ui, &mut app);
        assert!(card(&app).is_none());
        assert!(!screen(&ui).contains("Today"), "{}", screen(&ui));

        let point = |ui: &mut Ui<Files>, app: &mut Files, x, y| {
            let (kind, button, px, py) = (MouseKind::Motion, 0, -1, -1);
            let (shift, ctrl, alt) = (false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(app, &event);
            frames(ui, app);
        };
        point(&mut ui, &mut app, dot.x + dot.w / 2, dot.y + dot.h / 2);
        until(&mut ui, &mut app, |app| card(app).is_some());
        point(&mut ui, &mut app, 0, 29);
        assert!(card(&app).is_none());
    }

    fn card_of(app: &Files) -> Option<Id<card::Card>> {
        app.tab().usage.as_ref().and_then(|usage| usage.card)
    }

    /// The graph with the keys on its largest folder and the wait over.
    fn rest_keys(ui: &mut Ui<Files>, app: &mut Files) {
        // the look chosen last is the one a graph opens in
        if crate::settings::Choice::word(app.settings.disk_look) != "graph" {
            press(ui, app, 't', false);
        }
        key(ui, app, Key::Home);
        frames(ui, app);
        std::thread::sleep(Duration::from_millis(450));
        frames(ui, app);
    }

    #[test]
    fn pointing_at_a_names_frame_brings_the_card_which_covers_neither_it_nor_the_dot() {
        let (mut ui, mut app, home) = two_halves("disk_card_frame");
        ui.resize(200, 30);
        std::fs::write(home.join("box/big"), vec![1; 300_000]).unwrap();
        app.update(&mut ui, Msg::ShowUsage(home));
        until(&mut ui, &mut app, |app| app.viewing.is_some());
        settle(&mut ui, &mut app);
        rest_keys(&mut ui, &mut app);
        let id = card_of(&app).unwrap();
        let screen = qxtui::Rect::new(0, 0, 200, 30);
        let card = ui.get_mut(id).unwrap();
        let (dot, (frame, shown)) = (card.dot(), card.frame_and_box(screen));
        assert!(!frame.is_empty());
        assert!(shown.intersect(frame).is_empty() && shown.intersect(dot).is_empty());

        app.let_go_cards(&mut ui);
        frames(&mut ui, &mut app);
        assert!(card_of(&app).is_none());
        let event = MouseEvent {
            x: frame.x + frame.w / 2,
            y: frame.y + frame.h / 2,
            button: 0,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        ui.dispatch_mouse(&mut app, &event);
        frames(&mut ui, &mut app);
        until(&mut ui, &mut app, |app| card_of(app).is_some());
        let card = ui.get_mut(card_of(&app).unwrap()).unwrap();
        assert_eq!(card.dot(), dot);
    }

    #[test]
    fn the_pointer_brings_a_card_in_the_half_not_in_use_and_there_is_one_at_a_time() {
        let (mut ui, mut app, home) = two_halves("disk_card_halves");
        // room for a graph in each half
        ui.resize(200, 30);
        std::fs::write(home.join("box/big"), vec![1; 300_000]).unwrap();
        app.update(&mut ui, Msg::ShowUsage(home.clone()));
        until(&mut ui, &mut app, |app| app.viewing.is_some());
        settle(&mut ui, &mut app);
        let view = app.viewing.unwrap();
        rest_keys(&mut ui, &mut app);
        let id = card_of(&app).unwrap();
        let dot = ui.get_mut(id).unwrap().dot();
        // over to the other half, which takes the keys and their card with it
        key(&mut ui, &mut app, Key::Tab);
        assert_ne!(app.viewing, Some(view));
        assert!(app.usage_of(view).unwrap().card.is_none());
        let event = MouseEvent {
            x: dot.x + dot.w / 2,
            y: dot.y + dot.h / 2,
            button: 0,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        ui.dispatch_mouse(&mut app, &event);
        frames(&mut ui, &mut app);
        until(&mut ui, &mut app, |app| other(app).usage.as_ref().is_some_and(|u| u.card.is_some()));
        assert!(app.viewing.is_none(), "the half in use stays the list");

        // a graph in this half too: its keys' card gives way to the one the pointer brings
        ui.dispatch_mouse(&mut app, &MouseEvent { x: 0, y: 29, ..event });
        app.update(&mut ui, Msg::ShowUsage(home));
        until(&mut ui, &mut app, |app| app.viewing.is_some());
        settle(&mut ui, &mut app);
        rest_keys(&mut ui, &mut app);
        assert!(card_of(&app).is_some());
        ui.dispatch_mouse(&mut app, &event);
        until(&mut ui, &mut app, |app| other(app).usage.as_ref().is_some_and(|u| u.card.is_some()));
        assert!(card_of(&app).is_none());

        // that half hears no key, yet what one brings up is not to be covered
        press(&mut ui, &mut app, 'f', true);
        frames(&mut ui, &mut app);
        assert!(app.usages().all(|usage| usage.card.is_none()));
    }

    #[test]
    fn a_card_whose_sizes_change_stays_the_same_card() {
        let (mut ui, mut app, _) = counted("disk_card_grows");
        rest_keys(&mut ui, &mut app);
        let id = card_of(&app).unwrap();
        let card = ui.get_mut(id).unwrap();
        let (mut rested, path) = (card.rested.clone(), card.path.clone());
        rested.size = "9 TB".into();
        rested.inside = vec![("new.bin".into(), "9 TB".into())];
        let view = app.viewing.unwrap();
        app.show_card(&mut ui, view, Some((path, rested)));
        settle(&mut ui, &mut app);
        assert_eq!(card_of(&app), Some(id));
        assert!(screen(&ui).contains("new.bin"), "{}", screen(&ui));
    }

    #[test]
    fn a_dot_with_no_place_when_the_wait_ends_gets_its_card_later() {
        let (mut ui, mut app, _) = counted("disk_card_later");
        press(&mut ui, &mut app, 't', false);
        key(&mut ui, &mut app, Key::Home);
        frames(&mut ui, &mut app);
        // too small for the chart to have any cells
        ui.resize(8, 4);
        frames(&mut ui, &mut app);
        std::thread::sleep(Duration::from_millis(450));
        frames(&mut ui, &mut app);
        assert!(card_of(&app).is_none());
        ui.resize(100, 30);
        frames(&mut ui, &mut app);
        std::thread::sleep(Duration::from_millis(450));
        frames(&mut ui, &mut app);
        assert!(card_of(&app).is_some(), "{}", screen(&ui));
    }

    pub(super) fn right_click(ui: &mut Ui<Files>, app: &mut Files, x: i32, y: i32) {
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (px, py, button, shift, ctrl, alt) = (-1, -1, 2, false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(app, &event);
        }
        frames(ui, app);
    }

    fn delete_key(ui: &mut Ui<Files>, app: &mut Files) {
        ui.dispatch_key(app, &KeyEvent { shift: true, ..KeyEvent::of(Key::Delete) });
        frames(ui, app);
    }

    #[test]
    fn a_right_click_on_a_tile_or_a_row_beside_offers_to_delete_for_good() {
        let (mut ui, mut app, home) = counted("disk_menu");
        app.settings.ask_trash = true;
        // the tile and the row both name the folder; the path above the view does too
        let at: Vec<(i32, i32)> = (4..28)
            .flat_map(|y| {
                let row = ui.screen().row_text(y);
                let places: Vec<usize> = row.match_indices("box").map(|(n, _)| n).collect();
                places.into_iter().map(move |n| (row[..n].chars().count() as i32, y))
            })
            .collect();
        assert!(at.len() >= 2, "{}", screen(&ui));
        for (x, y) in [at[0], *at.last().unwrap()] {
            right_click(&mut ui, &mut app, x, y);
            assert!(screen(&ui).contains("Delete for good"), "({x}, {y})\n{}", screen(&ui));
            // the menu has taken the pointer, and the piece it is about stays marked
            assert_eq!(on(&mut ui, &mut app), Some(home.join("box")));
            key(&mut ui, &mut app, Key::Escape);
            frames(&mut ui, &mut app);
            assert!(!screen(&ui).contains("Delete for good"));
            assert_eq!(on(&mut ui, &mut app), None);
        }
        // and through the question the menu leads to
        for (item, question) in [(3, "to the trash?"), (4, "for good?")] {
            right_click(&mut ui, &mut app, at[0].0, at[0].1);
            for _ in 1..item {
                key(&mut ui, &mut app, Key::Down);
            }
            key(&mut ui, &mut app, Key::Enter);
            frames(&mut ui, &mut app);
            assert!(screen(&ui).contains(question), "{}", screen(&ui));
            assert_eq!(on(&mut ui, &mut app), Some(home.join("box")));
            key(&mut ui, &mut app, Key::Escape);
            frames(&mut ui, &mut app);
            assert_eq!(on(&mut ui, &mut app), None);
        }
    }

    #[test]
    fn a_folder_is_deleted_from_disk_use_only_after_the_question() {
        let (mut ui, mut app, home) = counted("disk_delete");
        app.settings.ask_trash = false;
        let drive = crate::desktop::drives::Volume {
            device: "/dev/none".into(),
            disk: "/dev/none".into(),
            name: "made".into(),
            fstype: "ext4".into(),
            size: 0,
            mounted: Some(home.clone()),
            kind: crate::desktop::drives::DriveKind::Internal,
            read_only: false,
            locked: false,
            lock: None,
        };
        app.drives.push((drive, None));
        let gone = home.join("box");
        key(&mut ui, &mut app, Key::Home);
        assert_eq!(on(&mut ui, &mut app), Some(gone.clone()));
        delete_key(&mut ui, &mut app);
        let asked = screen(&ui);
        assert!(asked.contains("Delete “box” for good?"), "{asked}");
        assert!(asked.contains("in 2 files."), "{asked}");
        assert!(asked.contains("This cannot be undone."), "{asked}");
        // the first chip is the one a bare Enter takes, and it keeps
        key(&mut ui, &mut app, Key::Enter);
        frames(&mut ui, &mut app);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!screen(&ui).contains("for good?") && gone.join("big").exists());
        delete_key(&mut ui, &mut app);
        key(&mut ui, &mut app, Key::Right);
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| !gone.exists() && app.drives[0].1.is_some());
        settle(&mut ui, &mut app);
        key(&mut ui, &mut app, Key::Home);
        assert_eq!(on(&mut ui, &mut app), Some(home.join("note")));
        assert!(app.tab().usage.is_some());
        assert_eq!(app.tab().folder.path(), home);
    }

    #[test]
    fn a_file_is_marked_and_its_size_said_in_the_question_about_it() {
        use std::os::unix::fs::MetadataExt;
        let (mut ui, mut app, home) = counted("disk_file");
        let cache = app.cache.clone();
        until(&mut ui, &mut app, |_| crate::usage::Saved::read(&cache, &home).is_some());
        let file = home.join("box/big");
        let size = format::size(file.metadata().unwrap().blocks() * 512);
        key(&mut ui, &mut app, Key::Home);
        key(&mut ui, &mut app, Key::Enter);
        frames(&mut ui, &mut app);
        let (x, y) = (4..28)
            .find_map(|y| {
                let row = ui.screen().row_text(y);
                Some((row[..row.find("big")?].chars().count() as i32, y))
            })
            .unwrap();
        right_click(&mut ui, &mut app, x, y);
        assert_eq!(on(&mut ui, &mut app), Some(file.clone()), "{}", screen(&ui));
        for _ in 1..4 {
            key(&mut ui, &mut app, Key::Down);
        }
        key(&mut ui, &mut app, Key::Enter);
        frames(&mut ui, &mut app);
        let asked = screen(&ui);
        assert!(asked.contains("Delete “big” for good?"), "{asked}");
        assert!(asked.contains(&format!("Holds {size}.")), "{asked}");
        assert_eq!(on(&mut ui, &mut app), Some(file.clone()));
        key(&mut ui, &mut app, Key::Escape);
        // and by the count of another day, before the new one has it
        key(&mut ui, &mut app, Key::Escape);
        app.counts.forget();
        app.update(&mut ui, Msg::ShowUsage(home.clone()));
        assert!(app.shows_old().is_some());
        app.disk_delete(&mut ui, file.clone());
        frames(&mut ui, &mut app);
        let asked = screen(&ui);
        assert!(asked.contains(&format!("Holds {size}, as counted")), "{asked}");
        assert!(file.exists());
    }

    #[test]
    fn nothing_is_asked_about_deleting_what_is_gone_or_what_the_view_stands_in() {
        let (mut ui, mut app, home) = counted("disk_guard");
        app.disk_delete(&mut ui, home.join("none"));
        app.disk_delete(&mut ui, home.clone());
        frames(&mut ui, &mut app);
        assert!(!screen(&ui).contains("for good?"), "{}", screen(&ui));
        assert!(home.join("box/big").exists());
    }

    #[test]
    fn disk_use_has_a_view_for_each_tab_and_its_keys_leave_the_list_alone() {
        let (mut ui, mut app, home) = counted("disk_tabs");
        let first = app.viewing;
        press(&mut ui, &mut app, 't', true);
        assert!(app.tab().usage.is_none());
        // the rings go once there is something in their place
        until(&mut ui, &mut app, |app| app.viewing.is_none());
        app.update(&mut ui, Msg::Tab(0));
        assert_eq!(app.viewing, first);
        // keys of the list do nothing here
        for ch in ['j', ' ', 'D', 'x', 'r'] {
            press(&mut ui, &mut app, ch, false);
        }
        assert!(home.join("box").exists() && home.join("note").exists());
        assert!(app.tab().usage.is_some());
        app.reveal(&mut ui, &home.join("note"));
        app.changed(&mut ui);
        assert!(app.tab().usage.is_none());
        until(&mut ui, &mut app, |app| app.here().is_some_and(|(p, _)| p.ends_with("note")));
    }

    #[test]
    fn the_last_count_shows_at_once_and_the_new_one_takes_over_where_one_is() {
        let (mut ui, mut app, home) = counted("disk_saved");
        let cache = app.cache.clone();
        until(&mut ui, &mut app, |_| crate::usage::Saved::read(&cache, &home).is_some());
        key(&mut ui, &mut app, Key::Escape);
        app.counts.forget();
        std::fs::remove_file(home.join("box/big")).unwrap();
        std::fs::write(home.join("box/newer"), vec![1; 600_000]).unwrap();
        app.update(&mut ui, Msg::ShowUsage(home.clone()));
        // nothing of the new count is taken in before the next frame
        assert!(app.shows_old().is_some());
        app.settings.ask_trash = false;
        app.disk_trash(&mut ui, home.join("note"));
        // the question is there to be turned down
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Escape));
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Home));
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Enter));
        until(&mut ui, &mut app, |app| app.shows_old().is_none());
        settle(&mut ui, &mut app);
        // the question was asked, and nothing done without an answer
        assert!(home.join("note").exists());
        assert_eq!(app.tab().folder.path(), home.join("box"));
        let view = app.viewing.unwrap();
        let keys = ui.get_mut(view).unwrap().way();
        assert_eq!(app.tab().usage.as_ref().unwrap().path(&keys), Some(home.join("box")));
    }

    #[test]
    fn what_is_shown_in_the_list_has_the_cursor_also_when_the_list_would_leave_it_out() {
        let (mut ui, mut app, home) = window("disk_reveal");
        std::fs::create_dir(home.join(".hidden")).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.filter("note".to_owned());
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        app.show_usage(&mut ui, home.clone());
        app.reveal(&mut ui, &home.join(".hidden"));
        // the rows from before are still there, and a key here must not act on one of them
        assert_eq!((app.here(), app.listing().targets()), (None, Vec::new()));
        app.changed(&mut ui);
        until(&mut ui, &mut app, |app| app.here().is_some_and(|(p, _)| p.ends_with(".hidden")));
    }

    #[test]
    fn a_hand_edit_outlives_the_next_save() {
        let (mut ui, mut app, _) = window("app-hand-edit");
        let config = app.env.settings.clone();
        std::fs::create_dir_all(&config).unwrap();
        let mut hand = Settings::load(&config).settings;
        hand.ask_trash = false;
        hand.save(&config).unwrap();
        let at = settings::OPTIONS.iter().position(|option| option.name == "hidden").unwrap();
        app.update(&mut ui, Msg::Set(at, "on".to_owned()));
        drop(app);
        let kept = Settings::load(&config).settings;
        assert!(kept.hidden && !kept.ask_trash);
    }

    pub(super) fn mouse(
        ui: &mut Ui<Files>,
        app: &mut Files,
        kind: MouseKind,
        at: (i32, i32),
        ctrl: bool,
    ) {
        let (px, py, button, shift, alt) = (-1, -1, 0, false, false);
        let event = MouseEvent { x: at.0, y: at.1, button, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
        ui.turn(app);
        frames(ui, app);
    }

    pub(super) fn at(ui: &mut Ui<Files>, app: &mut Files, text: &str) -> (i32, i32) {
        let (x, y) = cell_of(ui, app, text);
        (x as i32, y as i32)
    }

    /// Presses on `from` and carries it to `to`, without letting go.
    pub(super) fn carry(
        ui: &mut Ui<Files>,
        app: &mut Files,
        from: &str,
        to: (i32, i32),
        ctrl: bool,
    ) {
        let from = at(ui, app, from);
        mouse(ui, app, MouseKind::Press, from, false);
        mouse(ui, app, MouseKind::Motion, (from.0 + 1, from.1), ctrl);
        mouse(ui, app, MouseKind::Motion, to, ctrl);
    }

    /// A window over `box`, `note` and `other`, in a list.
    pub(super) fn carrying(test: &str) -> (Ui<Files>, Files, PathBuf) {
        let (mut ui, mut app, home) = window_with(test, "view = details\n");
        std::fs::write(home.join("other"), "y").unwrap();
        app.settings.ask_trash = false;
        ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        (ui, app, home)
    }

    #[test]
    fn a_file_dragged_onto_a_folder_is_moved_there_and_comes_back_with_u() {
        let (mut ui, mut app, home) = carrying("app-carry");
        let onto = at(&mut ui, &mut app, "box");
        carry(&mut ui, &mut app, "note", onto, false);
        assert!(ui.screen().row_text(29).contains("Move note to box"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
        assert!(!home.join("note").exists());
        press(&mut ui, &mut app, 'u', false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("note").exists());
    }

    #[test]
    fn all_marked_files_are_carried_and_ctrl_copies_them() {
        let (mut ui, mut app, home) = carrying("app-carry-marked");
        let (note, other) = (at(&mut ui, &mut app, "note"), at(&mut ui, &mut app, "other"));
        for (at, ctrl) in [(note, false), (other, true)] {
            mouse(&mut ui, &mut app, MouseKind::Press, at, ctrl);
            mouse(&mut ui, &mut app, MouseKind::Release, at, ctrl);
        }
        assert_eq!(app.listing().targets().len(), 2);
        let onto = at(&mut ui, &mut app, "box");
        carry(&mut ui, &mut app, "note", onto, true);
        assert!(ui.screen().row_text(29).contains("Copy 2 files to box"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, true);
        let done = || home.join("box/note").exists() && home.join("box/other").exists();
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && done());
        assert!(home.join("note").exists() && home.join("other").exists());
    }

    #[test]
    fn a_drag_let_go_where_it_began_or_ended_with_escape_does_nothing() {
        let (mut ui, mut app, home) = carrying("app-carry-not");
        carry(&mut ui, &mut app, "note", (60, 20), false);
        mouse(&mut ui, &mut app, MouseKind::Release, (60, 20), false);
        assert!(app.jobs.is_empty() && home.join("note").exists());
        let onto = at(&mut ui, &mut app, "box");
        carry(&mut ui, &mut app, "note", onto, false);
        key(&mut ui, &mut app, Key::Escape);
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        assert!(app.jobs.is_empty() && home.join("note").exists());
        assert!(!ui.screen().row_text(29).contains("Move"));
    }

    #[test]
    fn in_columns_entries_are_carried_out_of_and_into_any_of_them() {
        let (mut ui, mut app, home, from, input) = dropping("app-columns-carry");
        std::fs::create_dir_all(home.join("box/deep")).unwrap();
        std::fs::write(home.join("box/deep/pin"), "x").unwrap();
        std::fs::write(home.join("box/hat"), "x").unwrap();
        app.settings.ask_trash = false;
        ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        app.set_view(ViewKind::Columns);
        app.changed(&mut ui);
        key(&mut ui, &mut app, Key::Right);
        until(&mut ui, &mut app, |app| {
            app.tab().walk.last().is_some_and(|held| *held.pillar.path == home.join("box/deep"))
        });
        let parents = app.tab().walk.len() - 1;
        until(&mut ui, &mut app, |app| {
            !app.stays()
                && column(app, parents - 1) == ["box", "note"]
                && column(app, parents) == ["pin"]
        });
        let pane = ui.rect(app.panes.folder[0]);
        let wide = pane.w / (pane.w / 20).clamp(2, 6);
        // the empty part of the folder above
        let above = (pane.x + (parents as i32 - 1) * wide + 5, pane.y + 10);

        carry(&mut ui, &mut app, "pin", above, false);
        assert!(ui.screen().row_text(29).contains("Move pin to home"));
        mouse(&mut ui, &mut app, MouseKind::Release, above, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("pin").exists());
        assert!(!home.join("box/deep/pin").exists());

        // from the folder in use into one above
        carry(&mut ui, &mut app, "hat", above, false);
        mouse(&mut ui, &mut app, MouseKind::Release, above, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("hat").exists());

        // and from another program
        drop_on(&mut ui, &mut app, &input, "note", &from.join("c"));
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("c").exists());
        assert!(!home.join("box/c").exists());
    }

    #[test]
    fn a_drag_dropped_on_the_trash_in_the_sidebar_trashes() {
        let (mut ui, mut app, home) = carrying("app-carry-trash");
        let onto = at(&mut ui, &mut app, "Trash");
        carry(&mut ui, &mut app, "note", onto, false);
        assert!(ui.screen().row_text(29).contains("Move note to the Trash"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && !home.join("note").exists());
        assert!(home.parent().unwrap().join("data/Trash/files/note").exists());
    }

    #[test]
    fn a_folder_rested_on_opens_and_takes_the_drop() {
        let (mut ui, mut app, home) = carrying("app-carry-rest");
        let onto = at(&mut ui, &mut app, "box");
        carry(&mut ui, &mut app, "note", onto, false);
        ui.clock_mut().advance(Duration::from_secs(1));
        until(&mut ui, &mut app, |app| app.tab().folder.path() == home.join("box"));
        mouse(&mut ui, &mut app, MouseKind::Motion, (60, 20), false);
        mouse(&mut ui, &mut app, MouseKind::Release, (60, 20), false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
    }

    #[test]
    fn a_drag_goes_across_to_the_other_half_and_onto_a_part_of_the_path() {
        let (mut ui, mut app, home) = two_halves("app-carry-across");
        let halves = (at(&mut ui, &mut app, "inner"), at(&mut ui, &mut app, "note"));
        // beside the names of the left half: its folder
        let onto = (halves.1.0, 20);
        carry(&mut ui, &mut app, "inner", onto, false);
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("inner").exists());
        assert!(!home.join("box/inner").exists());
        press(&mut ui, &mut app, 'u', false);
        until(&mut ui, &mut app, |app| {
            app.jobs.is_empty() && app.listing().len() == 1 && home.join("box/inner").exists()
        });
        // the right half's path bar says home › box
        frames(&mut ui, &mut app);
        let row: Vec<String> = (0..30).map(|y| ui.screen().row_text(y)).collect();
        let found = row
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, line)| line.contains("Home") && line.contains("box"));
        let (y, line) = found.unwrap_or_else(|| panic!("no path in:\n{}", row.join("\n")));
        let x = line.rfind("Home").map(|at| line[..at].chars().count()).unwrap();
        let onto = (x as i32, y as i32);
        carry(&mut ui, &mut app, "inner", onto, false);
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("inner").exists());
    }

    #[test]
    fn the_first_bookmark_is_made_by_dragging_a_folder_under_the_places() {
        let (mut ui, mut app, home) = carrying("app-carry-first-mark");
        frames(&mut ui, &mut app);
        let shows = |ui: &Ui<Files>| (0..30).any(|y| ui.screen().row_text(y).contains("BOOKMARKS"));
        assert!(app.marks.is_empty() && !shows(&ui));
        // a row that takes nothing keeps no word behind it
        let nothing = at(&mut ui, &mut app, "NETWORK");
        let list = at(&mut ui, &mut app, "note");
        for end in [list, nothing] {
            carry(&mut ui, &mut app, "box", nothing, false);
            mouse(&mut ui, &mut app, MouseKind::Motion, end, false);
            mouse(&mut ui, &mut app, MouseKind::Release, end, false);
            frames(&mut ui, &mut app);
            assert!(ui.drag().is_none() && !shows(&ui), "let go at {end:?}");
        }
        let trash = at(&mut ui, &mut app, "Trash");
        // said where a drop is taken, and gone again on a row that takes nothing
        carry(&mut ui, &mut app, "box", (trash.0, trash.1 + 1), false);
        ui.frame(&mut app, &mut Vec::new());
        assert!(shows(&ui));
        mouse(&mut ui, &mut app, MouseKind::Motion, nothing, false);
        ui.frame(&mut app, &mut Vec::new());
        assert!(!shows(&ui));
        mouse(&mut ui, &mut app, MouseKind::Release, nothing, false);
        let under = (trash.0, trash.1 + 1);
        carry(&mut ui, &mut app, "box", under, false);
        ui.frame(&mut app, &mut Vec::new());
        assert!(shows(&ui), "it says what the row is for");
        assert!(ui.screen().row_text(29).contains("Add box to the sidebar"));
        mouse(&mut ui, &mut app, MouseKind::Release, under, false);
        frames(&mut ui, &mut app);
        let marks: Vec<PathBuf> = app.marks.iter().filter_map(|mark| mark.path()).collect();
        assert_eq!(marks, [home.join("box")]);
    }

    #[test]
    fn folders_are_dragged_into_the_sidebar_and_bookmarks_up_and_down_it() {
        let (mut ui, mut app, home) = carrying("app-carry-marks");
        for name in ["tools", "more"] {
            std::fs::create_dir(home.join(name)).unwrap();
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 5);
        app.mark(&mut ui, &home.join("tools"));
        app.changed(&mut ui);
        let kept = |app: &Files| -> Vec<String> {
            let name = |path: PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
            app.marks.iter().filter_map(|mark| mark.path()).map(name).collect()
        };
        let head = at(&mut ui, &mut app, "BOOKMARKS");
        carry(&mut ui, &mut app, "box", head, false);
        assert!(ui.screen().row_text(29).contains("Add box to the sidebar"));
        mouse(&mut ui, &mut app, MouseKind::Release, head, false);
        assert_eq!(kept(&app), ["box", "tools"]);
        assert!(home.join("box").is_dir() && app.jobs.is_empty(), "nothing moves");

        // the blank row under the last one
        let last = (head.0, head.1 + 3);
        carry(&mut ui, &mut app, "more", last, false);
        mouse(&mut ui, &mut app, MouseKind::Release, last, false);
        assert_eq!(kept(&app), ["box", "tools", "more"]);

        // a file is nothing to keep there
        carry(&mut ui, &mut app, "note", head, false);
        mouse(&mut ui, &mut app, MouseKind::Release, head, false);
        assert_eq!(kept(&app).len(), 3);

        // a bookmark takes the place of the one it is let go on
        let (first, third) = ((head.0 + 4, head.1 + 1), (head.0 + 4, head.1 + 3));
        mouse(&mut ui, &mut app, MouseKind::Press, third, false);
        mouse(&mut ui, &mut app, MouseKind::Motion, first, false);
        mouse(&mut ui, &mut app, MouseKind::Release, first, false);
        assert_eq!(kept(&app), ["more", "box", "tools"]);
        assert_eq!(app.tab().folder.path(), home, "a drag is no click");
        // and downwards, ahead of the one it is let go above
        mouse(&mut ui, &mut app, MouseKind::Press, first, false);
        mouse(&mut ui, &mut app, MouseKind::Motion, third, false);
        mouse(&mut ui, &mut app, MouseKind::Release, third, false);
        assert_eq!(kept(&app), ["box", "tools", "more"]);
        mouse(&mut ui, &mut app, MouseKind::Press, third, false);
        mouse(&mut ui, &mut app, MouseKind::Motion, first, false);
        mouse(&mut ui, &mut app, MouseKind::Release, first, false);
        mouse(&mut ui, &mut app, MouseKind::Press, first, false);
        mouse(&mut ui, &mut app, MouseKind::Release, first, false);
        assert_eq!(app.tab().folder.path(), home.join("more"));
    }

    #[test]
    fn nothing_is_dragged_out_of_a_drives_trash() {
        let (mut ui, mut app, home) = carrying("app-carry-drive-trash");
        let uid = rustix::process::getuid().as_raw();
        let files = home.join(format!(".Trash-{uid}/files"));
        std::fs::create_dir_all(files.join("kept")).unwrap();
        std::fs::write(files.join("thrown"), "x").unwrap();
        app.open(&mut ui, files.clone());
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        let onto = at(&mut ui, &mut app, "kept");
        carry(&mut ui, &mut app, "thrown", onto, false);
        assert!(ui.drag().is_none());
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        assert!(files.join("thrown").exists() && app.jobs.is_empty());
    }

    #[test]
    fn a_drag_dropped_on_a_tab_goes_into_its_folder_and_resting_shows_it() {
        let (mut ui, mut app, home) = carrying("app-carry-tab");
        press(&mut ui, &mut app, 't', true);
        until(&mut ui, &mut app, |app| app.tabs.len() == 2 && app.listing().len() == 3);
        app.open(&mut ui, home.join("box"));
        until(&mut ui, &mut app, |app| app.listing().len() == 0);
        press(&mut ui, &mut app, '1', true);
        app.go_to_tab(0);
        app.titles(&mut ui);
        until(&mut ui, &mut app, |app| app.current == 0 && app.listing().len() == 3);
        frames(&mut ui, &mut app);
        drawn_tab(&mut ui, &mut app, "box");
        let onto = {
            let row = ui.screen().row_text(0);
            (row[..row.rfind("box").unwrap()].chars().count() as i32, 0)
        };
        carry(&mut ui, &mut app, "note", onto, false);
        assert!(ui.screen().row_text(29).contains("Move note to box"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
        assert_eq!(app.current, 0);
        carry(&mut ui, &mut app, "other", onto, false);
        ui.clock_mut().advance(Duration::from_secs(1));
        until(&mut ui, &mut app, |app| app.current == 1);
        key(&mut ui, &mut app, Key::Escape);
        assert!(home.join("other").exists());
    }

    #[test]
    fn a_click_on_one_of_the_marked_still_leaves_only_that_one() {
        let (mut ui, mut app, _) = carrying("app-carry-click");
        app.listing_mut().pick_all();
        let note = at(&mut ui, &mut app, "note");
        mouse(&mut ui, &mut app, MouseKind::Press, note, false);
        assert_eq!(app.listing().targets().len(), 3);
        // a hand that shook without leaving the cell drags nothing
        mouse(&mut ui, &mut app, MouseKind::Motion, note, false);
        assert!(ui.drag().is_none());
        mouse(&mut ui, &mut app, MouseKind::Release, note, false);
        assert_eq!(app.listing().targets().len(), 1);
    }

    #[test]
    fn the_dragging_setting_and_the_held_keys_say_what_a_drag_does() {
        use crate::settings::Drag as Rule;
        let (mut ui, mut app, home) = carrying("app-carry-setting");
        let onto = at(&mut ui, &mut app, "box");
        app.settings.drag = Rule::Copy;
        carry(&mut ui, &mut app, "note", onto, false);
        assert!(ui.screen().row_text(29).contains("Copy note to box"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
        assert!(home.join("note").exists());

        app.settings.drag = Rule::Ask;
        carry(&mut ui, &mut app, "other", onto, false);
        assert!(ui.screen().row_text(29).contains("Move or copy other to box"));
        mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
        assert!(app.jobs.is_empty() && !home.join("box/other").exists());
        let choice = at(&mut ui, &mut app, "Move here");
        click(&mut ui, &mut app, choice.0, choice.1);
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/other").exists());
        assert!(!home.join("other").exists());
    }

    #[test]
    fn nothing_is_dragged_out_of_the_trash_by_hand() {
        let (mut ui, mut app, home) = carrying("app-carry-from-trash");
        app.put(
            &mut ui,
            vec![home.join("note")],
            home.parent().unwrap().join("data/Trash/files"),
            true,
            false,
        );
        until(&mut ui, &mut app, |app| app.jobs.is_empty() && !home.join("note").exists());
        app.open(&mut ui, home.parent().unwrap().join("data/Trash/files"));
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        carry(&mut ui, &mut app, "note", (60, 20), false);
        assert!(ui.drag().is_none());
    }
}
