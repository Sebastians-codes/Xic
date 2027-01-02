//! Opening a file: in the viewer where the preview can show its kind, else with the program the
//! desktop has for it. A file the viewer shows can be handed to that program from there.
//!
//! Where files is itself the desktop's program for a kind, its window is the viewer and nothing
//! around it. Such a one never starts another by itself: two that hand on what neither can show
//! would do so for ever.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use std::time::SystemTime;

use qxtui::Point;
use qxtui::core::{Id, Sender, Ui};
use qxtui::widgets::{Modal, ModalEvent};

use super::places::ShelfKind;
use super::{Files, Msg, jobs};
use crate::desktop::apps::{self, App, Apps, Target};
use crate::desktop::launch;
use crate::desktop::mime::MimeDb;
use crate::desktop::runs;
use crate::desktop::{self, recent, run};
use crate::ops::Op;
use crate::preview::{self, Preview, Types, Viewer, ViewerEvent};
use crate::read::{self, Category, Entry, Shown, State};
use crate::settings::OpenFiles;

/// Opens the file with the desktop's program for it, which may be files itself if `may_be_us`.
fn start(dirs: &desktop::Dirs, path: PathBuf, may_be_us: bool) -> Result<(), String> {
    let types = MimeDb::load(dirs);
    let programs = Apps::load(dirs);
    let mime = types.of(&path);
    let able = programs.for_mime(&types, &mime);
    let program = able
        .into_iter()
        .find(|app| may_be_us || !is_us(app))
        .ok_or_else(|| format!("No program opens {mime}"))?;
    let path_kept = path.clone();
    let commands = apps::commands(dirs, program, &[Target::Path(path)])
        .ok_or_else(|| "No terminal found".to_owned())?;
    for command in &commands {
        run::detached(dirs, command).map_err(|e| e.to_string())?;
    }
    note(dirs, &types, &path_kept);
    Ok(())
}

fn is_us(app: &App) -> bool {
    app.id == launch::ENTRY
}

/// Puts the file among the recent ones; that it opened matters more than that it is listed.
fn note(dirs: &desktop::Dirs, types: &MimeDb, path: &Path) {
    if path.is_file() {
        let now = SystemTime::now();
        let _ = recent::add(dirs, path, &types.of(path), "files", "files %u", now);
    }
}

/// Opens the files with one program, by its id.
pub fn with(dirs: &desktop::Dirs, id: &str, paths: Vec<PathBuf>) -> Result<(), String> {
    let programs = Apps::load(dirs);
    let program = programs.get(id).ok_or_else(|| format!("{id} is gone"))?;
    let kept = paths.clone();
    let targets: Vec<_> = paths.into_iter().map(Target::Path).collect();
    let commands =
        apps::commands(dirs, program, &targets).ok_or_else(|| "No terminal found".to_owned())?;
    for command in &commands {
        run::detached(dirs, command).map_err(|e| e.to_string())?;
    }
    let types = MimeDb::load(dirs);
    for path in &kept {
        note(dirs, &types, path);
    }
    Ok(())
}

/// The desktop's program for a file, and the next one where that is files: its id and its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    id: String,
    pub name: String,
}

fn program_for(dirs: &desktop::Dirs, path: &Path) -> Option<Program> {
    let types = MimeDb::load(dirs);
    let programs = Apps::load(dirs);
    let able = programs.for_mime(&types, &types.of(path));
    let program = able.into_iter().find(|app| !is_us(app))?;
    Some(Program { id: program.id.clone(), name: program.name.clone() })
}

/// What a look into the row's file found for its menu.
#[derive(Debug, Default)]
pub struct RowLooked {
    pub program: Option<Program>,
    pub runs: Option<runs::Found>,
}

/// What the viewer goes through from the file it is opened on.
#[derive(Debug, Default, PartialEq)]
pub struct Way {
    paths: Vec<PathBuf>,
    /// Whose rows these are in the list; empty for a file that is in none.
    ids: Vec<read::Id>,
    at: usize,
    /// Whether they are all shown small under the one on the screen.
    has_strip: bool,
    /// Whether the desktop's program takes the first file if it can't be read after all.
    hands_on: bool,
    /// Which opening it belongs to.
    turn: u64,
}

/// The viewer that is open.
pub struct Open {
    pub(super) viewer: Id<Viewer>,
    ids: Vec<read::Id>,
    /// The file that goes to the desktop's program if it can't be read after all.
    hands_on: Option<PathBuf>,
    /// The desktop's program for the file on the screen.
    program: Option<Program>,
    turn: u64,
    /// There is nothing else of this window to be seen, and it goes with the viewer.
    is_alone: bool,
    /// What the files of its folder are still looked for to.
    seeks: Option<Seeks>,
}

/// What a viewer that is alone is to know of the folder, once that is read.
#[derive(Clone, Copy, PartialEq)]
enum Seeks {
    /// The files to go to from the one that was opened.
    Neighbours { is_media: bool },
    /// Which rows the files have that were opened together.
    Rows,
}

/// A program to be run only after a yes.
#[derive(Clone, Debug)]
pub struct Asked {
    path: PathBuf,
    /// The file a link leads to: the one that gets the mark.
    real: PathBuf,
    in_terminal: bool,
    kind: runs::Kind,
    /// It lacks the execute bit.
    unmarked: bool,
    /// Its name says it is something else.
    disguised: bool,
}

/// What came before this look at a file that is to run.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    /// A yes to [`Files::ask_run`].
    Agreed,
    /// That yes, and the change that was to mark the file.
    Marked,
}

/// Runs the file, or asks first. Reads it, so call it off the main thread.
fn run_or_ask(
    dirs: &desktop::Dirs,
    names: &Types,
    sender: &Sender<Files>,
    path: PathBuf,
    in_terminal: bool,
    before: Before,
) {
    let found = runs::look(dirs, &path);
    let unmarked = found.is_some_and(|found| !found.executable);
    if unmarked && before == Before::Marked {
        let name = jobs::shown(&path);
        let said = format!("“{name}” can't be run: its disk does not keep the mark of a program");
        return sender.post(Msg::Say(said));
    }
    let disguised = before == Before::Nothing
        && found.is_some_and(|found| runs::is_disguised(&path, &names(&path), found.kind));
    if let Some(runs::Found { kind, .. }) = found
        && (unmarked || disguised)
    {
        if let Some(why) = runs::hindrance(&path) {
            return sender.post(Msg::Say(why));
        }
        return match path.canonicalize() {
            Ok(real) => {
                let asked = Asked { path, real, in_terminal, kind, unmarked, disguised };
                sender.post(Msg::AskRun(asked))
            }
            Err(error) => sender.post(Msg::Say(error.to_string())),
        };
    }
    let failed = sender.clone();
    let tell = move |said| failed.post(Msg::Say(said));
    if let Err(error) = runs::start(dirs, &path, in_terminal, tell) {
        sender.post(Msg::Say(error));
    }
}

/// How long the menu of a row waits for the desktop's program before it opens without it.
const MENU_WAITS: Duration = Duration::from_secs(1);

fn is_media(category: Category) -> bool {
    matches!(category, Category::Picture | Category::Video | Category::Sound)
}

/// Those of `shown` that are looked at together with `path`: the marked ones if there are
/// several, else pictures, videos and songs with their like, and what is read with what is read.
/// The ends of names tell, for opening every file of a large folder would take long: only where
/// a name says nothing does `is_read` look into the file.
fn way(
    path: PathBuf,
    is_media_itself: bool,
    shown: Option<&Shown>,
    marked: &HashSet<read::Id>,
    is_read: impl Fn(&Path) -> bool,
) -> Way {
    let alone = |path| Way { paths: vec![path], has_strip: true, ..Way::default() };
    let Some(shown) = shown else { return alone(path) };
    let is_it =
        |entry: &Entry<'_>| path.file_name() == Some(entry.name) && shown.path_of(entry) == path;
    let category = |entry: &Entry<'_>| Category::of(entry.kind, entry.name);
    let is_folder = shown.iter().find(is_it).is_some_and(|entry| entry.is_folder());
    let several = marked.len() > 1;
    let with = |entry: &Entry<'_>| match category(entry) {
        Category::Folder => is_folder && !several,
        _ if several => marked.contains(&entry.id),
        other if is_folder || is_media(other) != is_media_itself => false,
        Category::Archive | Category::Broken | Category::Special => false,
        Category::File if !is_media_itself => is_read(&shown.path_of(entry)),
        _ => true,
    };
    let mut way = Way { has_strip: is_media_itself || several, ..Way::default() };
    for entry in shown.iter() {
        let is_it = is_it(&entry);
        if is_it {
            way.at = way.paths.len();
        }
        if is_it || with(&entry) {
            way.paths.push(shown.path_of(&entry));
            way.ids.push(entry.id);
        }
    }
    // it may have left the list meanwhile
    if way.paths.get(way.at) != Some(&path) { alone(path) } else { way }
}

impl Files {
    /// Opens a file as Enter, a double click and the menu do: in the viewer if it can show the
    /// kind, unless the settings leave it to the desktop's program.
    pub fn open_file(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        // opening what lies in the trash, however deep, must not run it
        let runs = !self.is_trash(&path);
        self.choose(ui, path, self.settings.files == OpenFiles::Here, true, runs);
    }

    /// [`Files::open_file`] for a copy taken out of an archive.
    pub fn open_taken(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.choose(ui, path, self.settings.files == OpenFiles::Here, true, false);
    }

    /// Shows a file in the viewer, whatever it is.
    pub fn view_file(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.choose(ui, path, true, false, false);
    }

    /// Has the file looked at: its kind is in its first bytes, and the programs' files are many,
    /// so all of it happens off the window's thread.
    fn choose(&mut self, ui: &mut Ui<Self>, path: PathBuf, here: bool, hands_on: bool, runs: bool) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        let (types, names) = (self.types.clone(), self.names.clone());
        // the rows of disk use are none of the list's
        let listing = self.tab().usage.is_none().then(|| self.listing());
        let shown = listing.and_then(|listing| listing.shown.clone());
        let marked = listing.map(|listing| listing.picked().clone()).unwrap_or_default();
        self.turn += 1;
        let turn = self.turn;
        // here it has failed to show the file already
        let may_be_us = self.settings.files == OpenFiles::Program;
        std::thread::spawn(move || {
            let is_program = |found: runs::Found| found.kind.opens_by_running();
            if runs && runs::look(&dirs, &path).is_some_and(is_program) {
                return run_or_ask(&dirs, &names, &sender, path, false, Before::Nothing);
            }
            let kind = here.then(|| preview::kind_of(&path, &types)).flatten();
            let is_worked_on = hands_on && kind.is_some_and(|kind| kind.is_worked_on());
            if is_worked_on && start(&dirs, path.clone(), may_be_us).is_ok() {
                return;
            }
            if kind.is_some_and(|kind| kind.has_view()) || !hands_on {
                let is_read = |path: &Path| {
                    preview::kind_of(path, &types).is_some_and(|kind| kind.has_view())
                };
                let is_media = kind.is_some_and(|kind| kind.is_media());
                // the file shows at once; its neighbours whose names say nothing are looked
                // into after, which takes long in a large folder
                let unnamed = Cell::new(false);
                let named = way(path.clone(), is_media, shown.as_ref(), &marked, |_| {
                    unnamed.set(true);
                    false
                });
                sender.post(Msg::View(Way { hands_on, turn, ..named }));
                if unnamed.get() {
                    let all = way(path, is_media, shown.as_ref(), &marked, is_read);
                    sender.post(Msg::ViewedWay(Way { turn, ..all }));
                }
            } else if let Err(error) = start(&dirs, path, may_be_us) {
                sender.post(Msg::Say(error));
            }
        });
    }

    /// Opens the viewer over the window.
    pub fn view(&mut self, ui: &mut Ui<Self>, way: Way) {
        // Enter pressed twice
        if self.open.is_some() {
            return;
        }
        let mut preview = Preview::new(self.types.clone(), self.thumbs.clone());
        // what plays beside the list goes on from there, and there only
        ui.with(self, self.previewer(), |side, cx| {
            preview.go_on(side.standing());
            let (volume, heard) = side.volume();
            preview.set_volume(volume, heard);
            side.clear(cx);
        });
        preview.keys = Some(Arc::clone(&self.keymap));
        let hands_on = way.paths.get(way.at).filter(|_| way.hands_on).cloned();
        let mut viewer = Viewer::new(preview, way.paths, way.at);
        viewer.has_strip = way.has_strip;
        let path = viewer.path().to_owned();
        let viewer = ui.open(viewer);
        ui.on(viewer, |event| Some(Msg::Viewed(event)));
        let (is_alone, seeks) = (false, None);
        let (ids, turn) = (way.ids, way.turn);
        self.open = Some(Open { viewer, ids, hands_on, program: None, turn, is_alone, seeks });
        self.seek_program(ui, path);
    }

    /// Shows these files in a viewer that is all there is of the window, as a program for
    /// pictures does. A single one is among its like as soon as its folder is read.
    pub fn view_alone(&mut self, ui: &mut Ui<Self>, paths: Vec<PathBuf>) {
        let Some(first) = paths.first().cloned() else { return };
        self.turn += 1;
        let turn = self.turn;
        // the strip has to wait for its files: what is read has none
        self.view(ui, Way { has_strip: paths.len() > 1, paths, turn, ..Way::default() });
        let Some(open) = &mut self.open else { return };
        open.is_alone = true;
        let viewer = open.viewer;
        ui.with(self, viewer, |viewer, cx| viewer.stand_alone(cx));
        let (types, sender) = (self.types.clone(), ui.sender());
        std::thread::spawn(move || {
            sender.post(Msg::ViewedKind(turn, preview::kind_of(&first, &types)));
        });
    }

    pub fn is_only_viewer(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.is_alone)
    }

    /// The file in the viewer, where the list has none for it that the cursor could be on.
    pub fn viewed_without_a_row(&self, ui: &Ui<Self>) -> Option<PathBuf> {
        let open = self.open.as_ref().filter(|open| open.ids.is_empty())?;
        ui.get(open.viewer).map(|viewer| viewer.path().to_owned())
    }

    /// What the file turned out to be that a viewer alone was opened on.
    pub fn viewed_kind(&mut self, ui: &mut Ui<Self>, turn: u64, kind: Option<preview::Kind>) {
        let Some(open) = self.open.as_mut().filter(|open| open.turn == turn) else { return };
        let Some(kind) = kind.filter(|kind| kind.has_view()) else {
            return self.leave_for_folder(ui);
        };
        let several = ui.get(open.viewer).is_some_and(|viewer| viewer.paths().len() > 1);
        open.seeks = Some(match several {
            true => Seeks::Rows,
            false => Seeks::Neighbours { is_media: kind.is_media() },
        });
        self.seek_neighbours(ui);
    }

    /// Finds a viewer that is alone the files beside the one it shows, if their folder is read.
    pub fn seek_neighbours(&mut self, ui: &mut Ui<Self>) {
        let Some(open) = &self.open else { return };
        let Some(seeks) = open.seeks else { return };
        let Some(shown) = self.listing().shown.clone() else { return };
        if matches!(shown.state, State::Reading) || !shown.settled {
            return;
        }
        let Some(viewer) = ui.get(open.viewer) else { return };
        let (path, paths, turn) = (viewer.path().to_owned(), viewer.paths().to_vec(), open.turn);
        // a file that was only just written comes to the list a moment after the others
        let is_listed = path.parent() == Some(shown.path());
        if is_listed && path.file_name().is_none_or(|name| shown.row_named(name).is_none()) {
            return;
        }
        if let Some(open) = &mut self.open {
            open.seeks = None;
        }
        let (types, sender) = (self.types.clone(), ui.sender());
        std::thread::spawn(move || {
            let way = match seeks {
                Seeks::Neighbours { is_media } => {
                    let is_read = |path: &Path| {
                        preview::kind_of(path, &types).is_some_and(|kind| kind.has_view())
                    };
                    way(path, is_media, Some(&shown), &HashSet::new(), is_read)
                }
                Seeks::Rows => {
                    let ids: HashMap<PathBuf, read::Id> =
                        shown.iter().map(|entry| (shown.path_of(&entry), entry.id)).collect();
                    let ids = paths.iter().map(|path| ids.get(path).copied()).collect();
                    // without a row for each there is none to go along with
                    let ids: Option<Vec<read::Id>> = ids;
                    Way { paths, ids: ids.unwrap_or_default(), has_strip: true, ..Way::default() }
                }
            };
            sender.post(Msg::ViewedWay(Way { turn, ..way }));
        });
    }

    /// Goes from a viewer that is alone to the folder of the file it shows.
    fn leave_for_folder(&mut self, ui: &mut Ui<Self>) {
        let Some(open) = self.open.as_mut().filter(|open| open.is_alone) else { return };
        open.is_alone = false;
        let viewer = open.viewer;
        let path = ui.get(viewer).map(|viewer| viewer.path().to_owned());
        ui.close(viewer);
        if let Some(path) = path {
            self.reveal(ui, &path);
        }
        // what was kept back while there was nothing but the file
        self.offer(ui);
    }

    /// Has the open viewer go through all of its neighbours, now that they are known.
    pub fn viewed_way(&mut self, ui: &mut Ui<Self>, way: Way) {
        let Some(open) = &mut self.open else { return };
        if open.turn != way.turn {
            return;
        }
        let viewer = open.viewer;
        let Some(path) = ui.get(viewer).map(|viewer| viewer.path().to_owned()) else { return };
        let Some(at) = way.paths.iter().position(|one| *one == path) else { return };
        open.ids = way.ids;
        ui.with(self, viewer, |viewer, cx| {
            viewer.has_strip = way.has_strip;
            viewer.set_way(cx, way.paths, at);
        });
    }

    fn seek_program(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        if self.in_archive() {
            return;
        }
        std::thread::spawn(move || {
            let program = program_for(&dirs, &path);
            sender.post(Msg::ViewedProgram(path, program));
        });
    }

    /// The program of the file the viewer asked about, if it still shows that one.
    pub fn viewed_program(&mut self, ui: &mut Ui<Self>, path: &Path, program: Option<Program>) {
        let Some(open) = &mut self.open else { return };
        let viewer = open.viewer;
        if ui.get(viewer).is_none_or(|viewer| viewer.path() != path) {
            return;
        }
        let name = program.as_ref().map(|program| program.name.clone());
        open.program = program;
        ui.with(self, viewer, |viewer, cx| viewer.set_program(cx, name));
    }

    /// Runs a program, a script or a desktop entry, asking first where it is not marked as one.
    pub fn run_file(&mut self, ui: &mut Ui<Self>, path: PathBuf, in_terminal: bool) {
        self.run_after(ui, path, in_terminal, Before::Nothing);
    }

    /// [`Files::run_file`] once the change that was to mark the file has gone through.
    pub fn run_marked(&mut self, ui: &mut Ui<Self>, path: PathBuf, in_terminal: bool) {
        self.run_after(ui, path, in_terminal, Before::Marked);
    }

    fn run_after(&mut self, ui: &mut Ui<Self>, path: PathBuf, in_terminal: bool, before: Before) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        let names = self.names.clone();
        std::thread::spawn(move || {
            run_or_ask(&dirs, &names, &sender, path, in_terminal, before);
        });
    }

    pub fn ask_run(&mut self, ui: &mut Ui<Self>, asked: Asked) {
        // Enter pressed twice
        if self.asks_to_run.is_some_and(|modal| ui.get(modal).is_some()) {
            return;
        }
        let mut modal = Modal::new(format!("Run “{}”?", jobs::shown(&asked.path)));
        let what = if asked.kind == runs::Kind::Script { "script" } else { "program" };
        if asked.disguised {
            modal = modal.line(format!("It is really a {what}, whatever its name says."));
        }
        if asked.unmarked {
            modal = modal.line("It is not marked as a program yet.");
        }
        let yes = if asked.unmarked {
            "Make it executable and run".to_owned()
        } else {
            format!("Run the {what}")
        };
        let modal = ui.open(modal.line("Run only what you trust.").chip("No").chip(yes));
        self.asks_to_run = Some(modal);
        let mut asked = Some(asked);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(1) => asked.take().map(|asked| Msg::Allow(modal, asked)),
            ModalEvent::Chip(_) => Some(Msg::Close(modal)),
            _ => None,
        });
    }

    /// The yes to [`Files::ask_run`].
    pub fn allowed(&mut self, ui: &mut Ui<Self>, asked: Asked) {
        let Asked { path, real, in_terminal, unmarked, .. } = asked;
        if unmarked {
            self.allow_run(ui, path, real, in_terminal);
        } else {
            self.run_after(ui, path, in_terminal, Before::Agreed);
        }
    }

    /// Makes the file executable, as a job that can be undone, and runs it once that is done.
    pub fn allow_run(&mut self, ui: &mut Ui<Self>, path: PathBuf, real: PathBuf, terminal: bool) {
        let op = Op::SetMode { paths: vec![real], set: 0o100, clear: 0, recursive: false };
        self.change_mode(ui, op, Some((path, terminal)));
    }

    /// The menu of a row. It offers what can be run and, where Enter shows the file in the
    /// viewer, the desktop's program for it: both take a look into the file first.
    pub fn row_menu(&mut self, ui: &mut Ui<Self>, at: Point) {
        let file = self.here().filter(|(_, is_folder)| !is_folder);
        let file = file.filter(|_| !self.in_archive());
        let file = file.filter(|_| self.shelf_kind().is_none_or(|kind| kind == ShelfKind::Recent));
        let Some((path, _)) = file else {
            return self.menu(ui, at, true, RowLooked::default());
        };
        let may_run = !self.is_trash(&path);
        let viewed = self.settings.files == OpenFiles::Here && self.tab().shelf.is_none();
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        let types = self.types.clone();
        let (found, looked) = mpsc::channel();
        let asked = path.clone();
        std::thread::spawn(move || {
            let runs = may_run.then(|| runs::look(&dirs, &asked)).flatten();
            let is_looked_at = |kind: preview::Kind| kind.has_view() && !kind.is_worked_on();
            let is_viewed = viewed && preview::kind_of(&asked, &types).is_some_and(is_looked_at);
            let program = is_viewed.then(|| program_for(&dirs, &asked)).flatten();
            let _ = found.send(RowLooked { program, runs });
        });
        // a disk that doesn't answer must not keep the menu away
        std::thread::spawn(move || {
            let looked = looked.recv_timeout(MENU_WAITS).unwrap_or_default();
            sender.post(Msg::RowMenu(at, path, looked));
        });
    }

    /// Opens what is marked, or the file under the cursor, with a program.
    pub fn open_in(&mut self, ui: &mut Ui<Self>, program: Program, paths: Vec<PathBuf>) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        std::thread::spawn(move || {
            if let Err(error) = with(&dirs, &program.id, paths) {
                sender.post(Msg::Say(error));
            }
        });
    }

    pub fn viewed(&mut self, ui: &mut Ui<Self>, event: ViewerEvent) {
        let Some(open) = &mut self.open else { return };
        match event {
            ViewerEvent::Went(at) => {
                open.hands_on = None;
                open.program = None;
                let viewer = open.viewer;
                let id = open.ids.get(at).copied();
                let shown = self.listing().shown.as_ref();
                if let Some(row) = id.and_then(|id| shown?.row_of(id)) {
                    self.listing_mut().point(row);
                }
                if let Some(path) = ui.get(viewer).map(|viewer| viewer.path().to_owned()) {
                    ui.with(self, viewer, |viewer, cx| viewer.set_program(cx, None));
                    self.seek_program(ui, path);
                }
            }
            ViewerEvent::Elsewhere => {
                let (viewer, program) = (open.viewer, open.program.take());
                let path = ui.get(viewer).map(|viewer| viewer.path().to_owned());
                let Some((program, path)) = program.zip(path) else { return };
                if open.is_alone {
                    return self.give_way(ui, program, path);
                }
                ui.close(viewer);
                self.open_in(ui, program, vec![path]);
            }
            ViewerEvent::Folder => self.leave_for_folder(ui),
            ViewerEvent::Unreadable => {
                let viewer = open.viewer;
                if let Some(path) = open.hands_on.take() {
                    ui.close(viewer);
                    self.choose(ui, path, false, true, false);
                }
            }
            ViewerEvent::Closed { standing, volume: (volume, heard) } => {
                let was_alone = self.open.take().is_some_and(|open| open.is_alone);
                self.previewing = None;
                self.larger = [None, None];
                ui.with(self, self.previewer(), |side, _| {
                    side.go_on(standing);
                    side.set_volume(volume, heard);
                });
                if was_alone {
                    self.quit(ui);
                }
            }
        }
    }

    /// Has a program take the file over from a viewer that is alone, which goes once that runs.
    fn give_way(&mut self, ui: &mut Ui<Self>, program: Program, path: PathBuf) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        std::thread::spawn(move || {
            sender.post(match with(&dirs, &program.id, vec![path]) {
                Ok(()) => Msg::GaveWay,
                Err(error) => Msg::Say(error),
            });
        });
    }

    /// Another program has the file of the viewer that is alone.
    pub fn gave_way(&mut self, ui: &mut Ui<Self>) {
        if let Some(open) = self.open.as_ref().filter(|open| open.is_alone) {
            ui.close(open.viewer);
        }
    }

    /// Has the viewer look again at a file that was written anew.
    pub fn view_again(&mut self, ui: &mut Ui<Self>, path: &Path) {
        if let Some(open) = &self.open {
            let viewer = open.viewer;
            ui.with(self, viewer, |viewer, cx| viewer.look_again(cx, path));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};

    use super::super::tests::{env_at, key, press, until, window};
    use super::super::{build, start::Begin};
    use super::*;
    use crate::testing::{self, pdf};
    use std::os::unix::fs::PermissionsExt;

    /// One dot.
    const DOT: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\
        \xc4\x89\0\0\0\rIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d\0\0\0\0\
        IEND\xaeB`\x82";

    /// A folder with these files, the cursor on `on`.
    fn among(test: &str, files: &[(&str, &[u8])], on: &str) -> (Ui<Files>, Files, PathBuf) {
        let (mut ui, mut app, home) = window(test);
        for (name, bytes) in files {
            fs::write(home.join(name), bytes).unwrap();
        }
        let count = files.len() + 2;
        until(&mut ui, &mut app, |app| app.listing().len() == count && app.before.is_none());
        go(&mut app, on);
        (ui, app, home)
    }

    fn go(app: &mut Files, name: &str) {
        let row = app.listing().shown.as_ref().unwrap().row_named(name.as_ref()).unwrap();
        app.listing_mut().point(row);
    }

    fn here(app: &Files) -> String {
        let (path, _) = app.here().unwrap();
        path.file_name().unwrap().to_str().unwrap().to_owned()
    }

    /// The names the viewer goes through.
    fn way_of(ui: &Ui<Files>, app: &Files) -> Vec<String> {
        let viewer = ui.get(app.open.as_ref().unwrap().viewer).unwrap();
        let names = viewer.paths().iter().map(|path| path.file_name().unwrap());
        names.map(|name| name.to_str().unwrap().to_owned()).collect()
    }

    /// Draws frames until the window says this.
    fn says(ui: &mut Ui<Files>, app: &mut Files, words: &str) {
        let limit = Instant::now() + Duration::from_secs(5);
        loop {
            ui.frame(app, &mut Vec::new());
            let all: String = (0..30).map(|y| ui.screen().row_text(y)).collect();
            if all.contains(words) {
                return;
            }
            assert!(Instant::now() < limit, "no {words:?} in {all}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn click(ui: &mut Ui<Files>, app: &mut Files, (x, y): (i32, i32), button: i32) {
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(app, &event);
        }
        ui.frame(app, &mut Vec::new());
    }

    /// Where on the screen these words begin.
    fn place_of(ui: &Ui<Files>, words: &str) -> (i32, i32) {
        let rows = (0..30).map(|y| (y, ui.screen().row_text(y)));
        let found = rows
            .filter_map(|(y, row)| Some((row.find(words).map(|at| row[..at].chars().count())?, y)));
        let (x, y) = found.last().unwrap();
        (x as i32, y)
    }

    #[test]
    fn a_double_click_and_the_menu_open_it_and_a_click_closes_it() {
        let files: [(&str, &[u8]); 2] = [("a.png", DOT), ("c.png", DOT)];
        let (mut ui, mut app, _) = among("open-click", &files, "a.png");
        ui.frame(&mut app, &mut Vec::new());
        let row = place_of(&ui, "c.png");
        click(&mut ui, &mut app, row, 0);
        assert!(app.open.is_none());
        click(&mut ui, &mut app, row, 0);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!((way_of(&ui, &app).len(), here(&app).as_str()), (2, "c.png"));
        // the sign that closes it
        ui.frame(&mut app, &mut Vec::new());
        let sign = (90..100).rev().find(|&x| ui.screen().row_text(2).chars().nth(x) == Some('x'));
        click(&mut ui, &mut app, (sign.unwrap() as i32, 2), 0);
        until(&mut ui, &mut app, |app| app.open.is_none());

        let row = place_of(&ui, "a.png");
        click(&mut ui, &mut app, row, 2);
        says(&mut ui, &mut app, "Open with…");
        let (x, y) = place_of(&ui, "Open with…");
        click(&mut ui, &mut app, (x, y - 1), 0);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(here(&app), "a.png");
        ui.frame(&mut app, &mut Vec::new());
        // beside it, on the window below
        click(&mut ui, &mut app, (0, 20), 0);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(here(&app), "a.png");
    }

    #[test]
    fn a_picture_opens_among_its_like_and_the_cursor_goes_along() {
        let files: [(&str, &[u8]); 4] =
            [("a.png", DOT), ("b.txt", b"b"), ("c.png", DOT), ("d.mp4", b"d")];
        let (mut ui, mut app, _) = among("open-like", &files, "c.png");
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(way_of(&ui, &app), ["a.png", "c.png", "d.mp4"]);
        key(&mut ui, &mut app, Key::Left);
        ui.frame(&mut app, &mut Vec::new());
        assert_eq!(here(&app), "a.png");
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(here(&app), "a.png");
    }

    #[test]
    fn what_is_read_goes_on_in_the_viewer_and_beside_the_list_where_it_was_left() {
        let paper = pdf(&[&["One bee"], &["Two bees"], &["Three bees"]], &[("One", 0)], "");
        let files: [(&str, &[u8]); 1] = [("a.pdf", paper.as_bytes())];
        let (mut ui, mut app, _) = among("open-left", &files, "a.pdf");
        press(&mut ui, &mut app, 'i', false);
        says(&mut ui, &mut app, "1 / 3");
        let side = app.previewer();
        ui.send_key(&mut app, side, &KeyEvent::of_char('3'));
        says(&mut ui, &mut app, "3_ / 3");

        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        says(&mut ui, &mut app, "3 / 3");
        press(&mut ui, &mut app, '2', false);
        says(&mut ui, &mut app, "2_ / 3");
        key(&mut ui, &mut app, Key::Escape);
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        says(&mut ui, &mut app, "2 / 3");
    }

    #[test]
    fn what_is_read_opens_among_what_is_read_and_up_and_down_stay_in_it() {
        let files: [(&str, &[u8]); 6] = [
            ("a.txt", b"first words"),
            ("b.png", DOT),
            ("c", b""),
            ("d.zip", b"PK\x03\x04 and more"),
            ("e.bin", b"\0\x01\x02"),
            ("f.md", b"# Heading"),
        ];
        let (mut ui, mut app, _) = among("open-read", &files, "a.txt");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "first words");
        until(&mut ui, &mut app, |app| app.open.as_ref().is_some_and(|open| open.ids.len() == 4));
        // `note` is the folder's own, `c` is empty, and neither name says what it is
        assert_eq!(way_of(&ui, &app), ["a.txt", "c", "f.md", "note"]);
        for stays in [Key::Down, Key::Up] {
            key(&mut ui, &mut app, stays);
        }
        wheel(&mut ui, &mut app);
        assert_eq!(here(&app), "a.txt");
        key(&mut ui, &mut app, Key::Right);
        ui.frame(&mut app, &mut Vec::new());
        assert_eq!(here(&app), "c");
        says(&mut ui, &mut app, "Empty");
        key(&mut ui, &mut app, Key::Right);
        says(&mut ui, &mut app, "Heading");
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(here(&app), "f.md");
    }

    /// A program for plain text that copies what it is given to `opened`.
    fn editor(home: &Path) -> PathBuf {
        let at = home.parent().unwrap();
        let (programs, opened) = (at.join("data/applications"), at.join("opened"));
        fs::create_dir_all(&programs).unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Scribe\nMimeType=text/plain;\n\
             Exec=/bin/cp %f {}\n",
            opened.display()
        );
        fs::write(programs.join("scribe.desktop"), entry).unwrap();
        opened
    }

    fn arrives(path: &Path, words: &str) {
        let limit = Instant::now() + Duration::from_secs(5);
        while fs::read_to_string(path).ok().as_deref() != Some(words) {
            assert!(Instant::now() < limit, "nothing came to {}", path.display());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_menu_and_the_viewer_hand_a_text_to_the_desktops_program() {
        let files: [(&str, &[u8]); 1] = [("a.txt", b"first words")];
        let (mut ui, mut app, home) = among("open-in", &files, "a.txt");
        let opened = editor(&home);
        ui.frame(&mut app, &mut Vec::new());
        let row = place_of(&ui, "a.txt");
        click(&mut ui, &mut app, row, 2);
        says(&mut ui, &mut app, "Open in Scribe");
        let entry = place_of(&ui, "Open in Scribe");
        click(&mut ui, &mut app, entry, 0);
        arrives(&opened, "first words");

        fs::remove_file(&opened).unwrap();
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "↗");
        press(&mut ui, &mut app, 'o', false);
        until(&mut ui, &mut app, |app| app.open.is_none());
        arrives(&opened, "first words");

        // the sign does the same, and there is none without a program
        fs::remove_file(&opened).unwrap();
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "↗");
        let sign = place_of(&ui, "↗");
        click(&mut ui, &mut app, sign, 0);
        arrives(&opened, "first words");

        app.settings.files = OpenFiles::Program;
        click(&mut ui, &mut app, row, 2);
        ui.frame(&mut app, &mut Vec::new());
        says(&mut ui, &mut app, "Open with…");
        assert!((0..30).all(|y| !ui.screen().row_text(y).contains("Open in Scribe")));
    }

    fn wheel(ui: &mut Ui<Files>, app: &mut Files) {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let (kind, x, y, button) = (MouseKind::WheelDown, 50, 12, 0);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
        ui.frame(app, &mut Vec::new());
    }

    #[test]
    fn several_marked_files_are_the_ones_gone_through() {
        let files: [(&str, &[u8]); 4] =
            [("a.png", DOT), ("b.png", DOT), ("c.png", DOT), ("d.png", DOT)];
        let (mut ui, mut app, _) = among("open-marked", &files, "a.png");
        press(&mut ui, &mut app, 'm', false);
        go(&mut app, "d.png");
        press(&mut ui, &mut app, 'm', false);
        go(&mut app, "d.png");
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(way_of(&ui, &app), ["a.png", "d.png"]);
        key(&mut ui, &mut app, Key::Left);
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!((here(&app).as_str(), app.listing().picked_count()), ("a.png", 2));
    }

    /// A window that was opened for these files of its folder and for nothing else.
    fn alone(test: &str, files: &[(&str, &[u8])], on: &[&str]) -> (Ui<Files>, Files, PathBuf) {
        let (_, _, home) = window(test);
        for (name, bytes) in files {
            fs::write(home.join(name), bytes).unwrap();
        }
        let mut ui = Ui::new(100, 30);
        let mut app = build(&mut ui, env_at(home.parent().unwrap()), Begin::Asked(home.clone()));
        app.listing_mut().seek(on.iter().map(Into::into).collect());
        app.view_alone(&mut ui, on.iter().map(|name| home.join(name)).collect());
        (ui, app, home)
    }

    #[test]
    fn a_picture_by_itself_has_the_window_and_its_like_beside_it_and_ends_with_it() {
        let files: [(&str, &[u8]); 4] =
            [("a.png", DOT), ("b.txt", b"b"), ("c.png", DOT), ("d.png", DOT)];
        let (mut ui, mut app, _) = alone("alone-like", &files, &["c.png"]);
        // from the first frame on there is nothing of the folder to be seen
        ui.frame(&mut app, &mut Vec::new());
        let all = |ui: &Ui<Files>| (0..30).map(|y| ui.screen().row_text(y)).collect::<String>();
        assert!(all(&ui).contains("c.png") && !all(&ui).contains("b.txt"), "{}", all(&ui));
        until(&mut ui, &mut app, |app| app.open.as_ref().is_some_and(|open| open.ids.len() == 3));
        assert_eq!(way_of(&ui, &app), ["a.png", "c.png", "d.png"]);
        key(&mut ui, &mut app, Key::Right);
        ui.frame(&mut app, &mut Vec::new());
        assert_eq!(here(&app), "d.png");
        assert_eq!(app.asked_to_quit, 0);
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(app.asked_to_quit, 1);
    }

    #[test]
    fn a_picture_that_comes_to_its_folder_late_has_its_like_beside_it_too() {
        let (mut ui, mut app, home) = window("alone-late");
        until(&mut ui, &mut app, |app| app.listing().len() == 2);
        fs::write(home.join("a.png"), DOT).unwrap();
        app.view_alone(&mut ui, vec![home.join("a.png")]);
        until(&mut ui, &mut app, |app| app.open.as_ref().is_some_and(|open| !open.ids.is_empty()));
        assert_eq!(way_of(&ui, &app), ["a.png"]);
    }

    #[test]
    fn a_picture_by_itself_leads_to_its_folder() {
        let files: [(&str, &[u8]); 2] = [("a.png", DOT), ("c.png", DOT)];
        for (test, by_key) in [("alone-key", true), ("alone-sign", false)] {
            let (mut ui, mut app, _) = alone(test, &files, &["c.png"]);
            says(&mut ui, &mut app, "■");
            if by_key {
                press(&mut ui, &mut app, 'L', false);
            } else {
                let sign = place_of(&ui, "■");
                click(&mut ui, &mut app, sign, 0);
            }
            until(&mut ui, &mut app, |app| app.open.is_none() && app.listing().len() == 4);
            until(&mut ui, &mut app, |app| app.here().is_some());
            assert_eq!(here(&app), "c.png");
            // the window is one like any other from here on
            assert_eq!(app.asked_to_quit, 0);
            key(&mut ui, &mut app, Key::Enter);
            until(&mut ui, &mut app, |app| app.open.is_some());
            assert!(!app.is_only_viewer());
            key(&mut ui, &mut app, Key::Escape);
            until(&mut ui, &mut app, |app| app.open.is_none());
            assert_eq!(app.asked_to_quit, 0);
        }
    }

    #[test]
    fn what_no_viewer_shows_is_picked_in_its_folder() {
        let files: [(&str, &[u8]); 2] = [("a.png", DOT), ("c.zip", b"PK\x03\x04 and more")];
        for (test, on) in [("alone-zip", "c.zip"), ("alone-gone", "gone.png")] {
            let (mut ui, mut app, _) = alone(test, &files, &[on]);
            until(&mut ui, &mut app, |app| app.open.is_none() && app.listing().len() == 4);
            ui.frame(&mut app, &mut Vec::new());
            assert_eq!(app.asked_to_quit, 0);
            assert_eq!(here(&app) == on, on == "c.zip");
        }
    }

    #[test]
    fn several_opened_together_stay_in_the_order_they_were_given_in() {
        let files: [(&str, &[u8]); 3] = [("a.png", DOT), ("b.png", DOT), ("c.png", DOT)];
        let (mut ui, mut app, home) = alone("alone-several", &files, &["c.png", "a.png"]);
        until(&mut ui, &mut app, |app| app.open.as_ref().is_some_and(|open| open.ids.len() == 2));
        assert_eq!(way_of(&ui, &app), ["c.png", "a.png"]);
        key(&mut ui, &mut app, Key::Right);
        ui.frame(&mut app, &mut Vec::new());
        assert_eq!(here(&app), "a.png");
        // the list leaves this one out, so it has no row to copy
        let hidden: [(&str, &[u8]); 2] = [("a.png", DOT), (".c.png", DOT)];
        let (mut ui, mut app, other) = alone("alone-hidden", &hidden, &[".c.png"]);
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        press(&mut ui, &mut app, 'c', true);
        assert_ne!(home, other);
        assert_eq!(app.held, HashSet::from([other.join(".c.png")]));
    }

    /// Makes files the desktop's program for pictures; what it is started with comes to `opened`.
    fn ours(home: &Path) -> PathBuf {
        let at = home.parent().unwrap();
        let (programs, opened) = (at.join("data/applications"), at.join("opened"));
        fs::create_dir_all(&programs).unwrap();
        fs::create_dir_all(at.join("config")).unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=files\nExec=/bin/cp %F {}\n",
            opened.display()
        );
        fs::write(programs.join(launch::ENTRY), entry).unwrap();
        let chosen = "[Default Applications]\nimage/png=files.desktop\n";
        fs::write(at.join("config/mimeapps.list"), chosen).unwrap();
        opened
    }

    #[test]
    fn files_never_hands_a_picture_it_cannot_show_to_itself() {
        let bad = [&DOT[..30], b"nothing of a picture"].concat();
        let files: [(&str, &[u8]); 1] = [("bad.png", &bad)];
        let (mut ui, mut app, home) = among("open-us", &files, "bad.png");
        let opened = ours(&home);
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens image/png");
        assert!(!opened.exists());
        // chosen over the viewer of this window, it is one like any other
        app.settings.files = OpenFiles::Program;
        key(&mut ui, &mut app, Key::Enter);
        let limit = Instant::now() + Duration::from_secs(5);
        while fs::read(&opened).ok().as_ref() != Some(&bad) {
            assert!(Instant::now() < limit, "it was not started");
            ui.frame(&mut app, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }

        // and alone it says so and stays
        let (mut ui, mut app, home) = alone("alone-bad", &files, &["bad.png"]);
        let opened = ours(&home);
        until(&mut ui, &mut app, |app| app.open.as_ref().is_some_and(|open| !open.ids.is_empty()));
        for _ in 0..50 {
            ui.frame(&mut app, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.is_only_viewer() && !opened.exists());
    }

    #[test]
    fn a_viewer_by_itself_goes_once_another_program_has_the_file() {
        let files: [(&str, &[u8]); 1] = [("a.txt", b"first words")];
        let (mut ui, mut app, home) = window("alone-in");
        let opened = editor(&home);
        fs::write(home.join(files[0].0), files[0].1).unwrap();
        app.view_alone(&mut ui, vec![home.join("a.txt")]);
        says(&mut ui, &mut app, "↗");
        press(&mut ui, &mut app, 'o', false);
        arrives(&opened, "first words");
        until(&mut ui, &mut app, |app| app.asked_to_quit == 1);
    }

    #[test]
    fn what_the_viewer_cannot_show_goes_to_the_desktops_program() {
        let bad = [&DOT[..30], b"nothing of a picture"].concat();
        let files: [(&str, &[u8]); 3] =
            [("a.png", DOT), ("bad.png", &bad), ("c.odt", b"PK\x03\x04 and more")];
        let (mut ui, mut app, _) = among("open-other", &files, "c.odt");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens application/");
        assert!(app.open.is_none());

        // by its first bytes a picture, and none after all
        let (mut ui, mut app, _) = among("open-bad", &files, "bad.png");
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        until(&mut ui, &mut app, |app| app.open.is_none());
        says(&mut ui, &mut app, "No program opens image/png");

        let (mut ui, mut app, _) = among("open-set", &files, "a.png");
        app.settings.files = OpenFiles::Program;
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens image/png");
        assert!(app.open.is_none());
        // Space looks at a file without opening it, whoever opens it
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Space));
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(way_of(&ui, &app), ["a.png", "bad.png"]);
    }

    #[test]
    fn what_is_worked_on_goes_to_its_program_and_is_looked_at_without_one() {
        // as large as what comes of it is said to be, and the picture of that
        let long = DOT.len() as u32;
        let numbers = [1, 1, 1, long].map(u32::to_le_bytes).concat();
        let work = [b"shots\0\r\n", &numbers[..], DOT, b"and its layers"].concat();
        let files: [(&str, &[u8]); 2] = [("a.png", DOT), ("b.shots", &work)];
        let (mut ui, mut app, home) = among("open-work", &files, "b.shots");
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        assert_eq!(way_of(&ui, &app), ["a.png", "b.shots"]);
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());

        let at = home.parent().unwrap();
        let (programs, opened) = (at.join("data/applications"), at.join("opened"));
        fs::create_dir_all(&programs).unwrap();
        fs::create_dir_all(at.join("data/mime")).unwrap();
        fs::write(at.join("data/mime/globs2"), "50:application/x-shots:*.shots\n").unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=shots\nMimeType=application/x-shots;\n\
             Exec=/bin/cp %f {}\n",
            opened.display()
        );
        fs::write(programs.join("shots.desktop"), entry).unwrap();
        key(&mut ui, &mut app, Key::Enter);
        let limit = Instant::now() + Duration::from_secs(5);
        while fs::read(&opened).ok().as_ref() != Some(&work) {
            assert!(Instant::now() < limit, "it was not started");
            ui.frame(&mut app, &mut Vec::new());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.open.is_none());
        // and Space looks at it all the same
        ui.dispatch_key(&mut app, &KeyEvent::of(Key::Space));
        until(&mut ui, &mut app, |app| app.open.is_some());
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn picks(ui: &mut Ui<Files>, app: &mut Files, words: &str) {
        says(ui, app, words);
        let at = place_of(ui, words);
        click(ui, app, at, 0);
    }

    /// The menu's "Run", which stands over "Run in terminal".
    fn run(ui: &mut Ui<Files>, app: &mut Files) {
        says(ui, app, "Run in terminal");
        let (x, y) = place_of(ui, "Run in terminal");
        click(ui, app, (x, y - 1), 0);
    }

    #[test]
    fn enter_runs_a_program_and_asks_first_where_it_is_not_marked() {
        let (mut ui, mut app, home) = among("open-run", &[("note2", b"x")], "note2");
        let image = home.join("app.AppImage");
        // it says that it ended badly, so it did run
        testing::appimage(&image, "/bin/false");
        until(&mut ui, &mut app, |app| app.listing().len() == 4);
        go(&mut app, "app.AppImage");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "app.AppImage failed");
        assert!(app.open.is_none());

        fs::set_permissions(&image, PermissionsExt::from_mode(0o644)).unwrap();
        let name = "renamed.bin";
        fs::rename(&image, home.join(name)).unwrap();
        until(&mut ui, &mut app, |app| {
            app.listing()
                .shown
                .as_ref()
                .is_some_and(|shown| shown.row_named(name.as_ref()).is_some())
        });
        go(&mut app, name);
        key(&mut ui, &mut app, Key::Enter);
        picks(&mut ui, &mut app, "No");
        assert_eq!(mode(&home.join(name)), 0o644);
        key(&mut ui, &mut app, Key::Enter);
        picks(&mut ui, &mut app, "Make it executable and run");
        says(&mut ui, &mut app, "renamed.bin failed");
        assert_eq!(mode(&home.join(name)), 0o744);
    }

    #[test]
    fn a_program_named_as_a_document_asks_first() {
        let (mut ui, mut app, home) = among("open-disguised", &[("note2", b"x")], "note2");
        // this window has no type database: the name alone must do
        let (program, ran) = (home.join("invoice.pdf"), home.join("ran"));
        testing::appimage(&program, testing::tracer(home.parent().unwrap()).to_str().unwrap());
        until(&mut ui, &mut app, |app| app.listing().len() == 4);
        // a run would come from another thread, so it is given time to
        let not_run = || {
            std::thread::sleep(Duration::from_millis(300));
            assert!(!ran.exists());
        };
        go(&mut app, "invoice.pdf");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "It is really a program");
        not_run();
        picks(&mut ui, &mut app, "No");
        not_run();
        key(&mut ui, &mut app, Key::Enter);
        picks(&mut ui, &mut app, "Run the program");
        testing::arrives(&ran, "ran");
        fs::remove_file(&ran).unwrap();

        // one question for both
        fs::set_permissions(&program, PermissionsExt::from_mode(0o644)).unwrap();
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "It is really a program");
        says(&mut ui, &mut app, "It is not marked as a program yet.");
        picks(&mut ui, &mut app, "No");
        not_run();
        assert_eq!(mode(&program), 0o644);
        key(&mut ui, &mut app, Key::Enter);
        picks(&mut ui, &mut app, "Make it executable and run");
        until(&mut ui, &mut app, |_| fs::read_to_string(&ran).is_ok_and(|all| all == "ran"));
        assert_eq!(mode(&program), 0o744);
    }

    #[test]
    fn the_menu_asks_before_running_what_is_named_as_something_else() {
        let (mut ui, mut app, home) = among("run-disguised", &[("note2", b"x")], "note2");
        let at = home.parent().unwrap();
        // a terminal that notes that it was used and runs what it is given
        let (terminal, used) = (at.join("term"), home.join("used"));
        let text = format!("#!/bin/sh\necho used >> '{}'\nshift\nexec \"$@\"\n", used.display());
        testing::program(&terminal, &text);
        app.env.desktop.terminal = Some(terminal.into());
        let (script, ran) = (home.join("invoice.pdf"), home.join("ran"));
        testing::program(&script, "#!/bin/sh\necho ran >> ran\n");
        testing::appimage(&home.join("a.png"), testing::tracer(at).to_str().unwrap());
        until(&mut ui, &mut app, |app| app.listing().len() == 5);
        ui.frame(&mut app, &mut Vec::new());
        let row = place_of(&ui, "invoice.pdf");
        let mut times = 0;
        for terminal in [false, true] {
            let choose = |ui: &mut Ui<Files>, app: &mut Files| {
                click(ui, app, row, 2);
                if terminal {
                    picks(ui, app, "Run in terminal")
                } else {
                    run(ui, app)
                }
                says(ui, app, "It is really a script, whatever its name says.");
            };
            choose(&mut ui, &mut app);
            // a run would come from another thread, so it is given time to
            std::thread::sleep(Duration::from_millis(300));
            picks(&mut ui, &mut app, "No");
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(fs::read_to_string(&ran).unwrap_or_default(), "ran\n".repeat(times));

            choose(&mut ui, &mut app);
            picks(&mut ui, &mut app, "Run the script");
            times += 1;
            let all = "ran\n".repeat(times);
            until(&mut ui, &mut app, |_| fs::read_to_string(&ran).is_ok_and(|read| read == all));
            assert_eq!(used.exists(), terminal);
            if !terminal {
                says(&mut ui, &mut app, "invoice.pdf ended right away.");
                // it names the menu's own words, which are looked for next
                ui.toast("noted");
            }
        }

        fs::remove_file(&ran).unwrap();
        ui.frame(&mut app, &mut Vec::new());
        let row = place_of(&ui, "a.png");
        click(&mut ui, &mut app, row, 2);
        run(&mut ui, &mut app);
        says(&mut ui, &mut app, "It is really a program, whatever its name says.");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!ran.exists());
        picks(&mut ui, &mut app, "Run the program");
        testing::arrives(&ran, "ran");
    }

    #[test]
    fn the_menu_runs_an_ordinarily_named_script_without_a_question() {
        let (mut ui, mut app, home) = among("run-named", &[("note2", b"x")], "note2");
        let names = ["go.sh", "build.py", "a.pl", "a.rb", "a.js", "tool"];
        // outside the shown folder: a new file there would move the rows being clicked
        let ran = |name: &str| home.with_file_name(format!("{name}.ran"));
        for name in names {
            let script = format!("#!/bin/sh\necho ran > '{}'\n", ran(name).display());
            testing::program(&home.join(name), &script);
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 3 + names.len());
        for name in names {
            ui.frame(&mut app, &mut Vec::new());
            let row = place_of(&ui, name);
            click(&mut ui, &mut app, row, 2);
            run(&mut ui, &mut app);
            testing::arrives(&ran(name), "ran\n");
            assert!(app.asks_to_run.is_none(), "{name}");
            says(&mut ui, &mut app, &format!("{name} ended right away."));
            ui.toast("noted");
        }
    }

    #[test]
    fn a_disk_that_keeps_no_mark_is_said_and_not_asked_about_again() {
        let (mut ui, mut app, home) = among("open-unkept", &[("note2", b"x")], "note2");
        let script = home.join("go.sh");
        fs::write(&script, "#!/bin/sh\n").unwrap();
        // the change goes through, and the file stays as it was
        app.allow_run(&mut ui, script, home.join("note2"), false);
        says(&mut ui, &mut app, "does not keep the mark");
        assert!(app.asks_to_run.is_none());
    }

    #[test]
    fn a_text_named_as_an_appimage_and_a_library_are_never_run() {
        let files: [(&str, &[u8]); 1] = [("x.AppImage", b"\0not a program")];
        let (mut ui, mut app, home) = among("open-fake", &files, "x.AppImage");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens ");
        assert!(app.open.is_none());

        // the C library has the bit and somewhere to start
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let library = maps.split_whitespace().find(|word| word.contains("/libc.so")).unwrap();
        std::os::unix::fs::symlink(library, home.join("libc.so.6")).unwrap();
        until(&mut ui, &mut app, |app| app.listing().len() == 4);
        go(&mut app, "libc.so.6");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens application/x-");
    }

    #[test]
    fn a_program_in_a_trashed_folder_is_not_run() {
        let (mut ui, mut app, home) = among("open-trashed", &[("note2", b"x")], "note2");
        let folder = home.parent().unwrap().join("data/Trash/files/d");
        fs::create_dir_all(&folder).unwrap();
        testing::appimage(&folder.join("app.AppImage"), "/bin/false");
        app.open(&mut ui, folder.clone());
        until(&mut ui, &mut app, |app| {
            app.tab().folder.path() == folder && app.listing().len() == 1
        });
        go(&mut app, "app.AppImage");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "No program opens ");
    }

    #[test]
    fn making_a_file_runnable_waits_for_another_change_of_permissions() {
        let (mut ui, mut app, home) = among("open-queued", &[("note2", b"x")], "note2");
        let (script, ran) = (home.join("go.sh"), home.join("ran"));
        testing::program(&script, "#!/bin/sh\necho ran > ran\n");
        fs::set_permissions(&script, PermissionsExt::from_mode(0o644)).unwrap();
        app.permissions.files = vec![(home.join("note2"), 0o644)];
        app.permit(&mut ui, 0o020, true);
        app.allow_run(&mut ui, script.clone(), script.clone(), false);
        assert_eq!(app.mode_changes.len(), 1);
        until(&mut ui, &mut app, |_| fs::read_to_string(&ran).is_ok_and(|all| all == "ran\n"));
        assert_eq!((mode(&script), mode(&home.join("note2")) & 0o020), (0o744, 0o020));
    }

    #[test]
    fn a_script_opens_as_text_and_runs_from_the_menu() {
        let (mut ui, mut app, home) = among("open-script", &[("note2", b"x")], "note2");
        testing::program(&home.join("go.sh"), "#!/bin/sh\necho ran >> ran\n");
        until(&mut ui, &mut app, |app| app.listing().len() == 4);
        go(&mut app, "go.sh");
        key(&mut ui, &mut app, Key::Enter);
        says(&mut ui, &mut app, "echo ran");
        assert!(!home.join("ran").exists());
        key(&mut ui, &mut app, Key::Escape);
        until(&mut ui, &mut app, |app| app.open.is_none());

        ui.frame(&mut app, &mut Vec::new());
        let row = place_of(&ui, "go.sh");
        click(&mut ui, &mut app, row, 2);
        says(&mut ui, &mut app, "Run in terminal");
        run(&mut ui, &mut app);
        testing::arrives(&home.join("ran"), "ran\n");
        says(&mut ui, &mut app, "go.sh ended right away.");
        // it names the menu's own words, which are looked for next
        ui.toast("noted");

        fs::set_permissions(home.join("go.sh"), PermissionsExt::from_mode(0o644)).unwrap();
        ui.frame(&mut app, &mut Vec::new());
        click(&mut ui, &mut app, row, 2);
        run(&mut ui, &mut app);
        picks(&mut ui, &mut app, "Make it executable and run");
        let ran = home.join("ran");
        until(&mut ui, &mut app, |_| fs::read_to_string(&ran).is_ok_and(|all| all == "ran\nran\n"));
    }
}
