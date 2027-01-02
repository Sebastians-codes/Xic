//! Every command of the window with its keys: the table, what each one does, the list of
//! them, and keys of one's own.

use std::sync::Arc;

use qxtui::core::Ui;
use qxtui::core::keymap::{Chord, Command, Hit, Keymap, Stroke, keys_text};
use qxtui::geom::Point;
use qxtui::terminal::{Key, KeyEvent, KeyKind};
use qxtui::text::fuzzy;
use qxtui::widgets::{Modal, ModalEvent, Picker, PickerEvent};

use super::{Files, Msg, ViewKind, Within};
use crate::preview::{IN_MEDIA, IN_PAPER, IN_VIEW};
use crate::settings::{self, Settings};

#[cfg(test)]
mod tests;

/// Where a command works.
const LIST: u32 = 1;
const GRID: u32 = 2;
const DISK: u32 = 4;
const STRIP: u32 = 8;
const COMPACT: u32 = 16;
const TREE: u32 = 32;
const TILES: u32 = GRID | STRIP | COMPACT;
const ROWS: u32 = LIST | TILES | TREE;
const ALL: u32 = ROWS | DISK;

/// What the config and the list know a command by.
struct Entry {
    what: Do,
    name: &'static str,
    title: &'static str,
    places: u32,
    keys: &'static str,
    /// Its keys where they are vi's, if those are others.
    vi: Option<&'static str>,
}

macro_rules! commands {
    ($($what:ident $name:literal $title:literal $places:ident $keys:literal $($vi:literal)?;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Do {
            $($what,)*
        }

        const ENTRIES: &[Entry] = &[$(Entry {
            what: Do::$what,
            name: $name,
            title: $title,
            places: $places,
            keys: $keys,
            vi: [$($vi)?].first().copied(),
        },)*];
    };
}

commands! {
    Open "open" "Open" ROWS "Enter, l, o, O" "Enter, o, O";
    Into "into" "Go into the folder" LIST "Right" "Right, l";
    Parent "parent" "Go to the folder above" ALL "Backspace, h, Alt+Up" "Backspace, Alt+Up";
    ParentAside "parent_aside" "Go up, from a list or disk use" ASIDE "Left, -" "Left, h, -";
    ParentStrip "parent_dash" "Go up, from a gallery, compact or tree view" DASH "-";
    Back "back" "Back" ALL "b, Alt+Left";
    Forward "forward" "Forward" ALL "B, Alt+Right";
    Home "home" "Go to your home folder" ALL "~";
    GoTo "go_to" "Go to a path…" ALL "Ctrl+L, :" "Ctrl+L";
    Escape "back_step" "Close the filter, search or marks" ALL "Esc";

    Up "up" "Move up" ROWS "Up, k";
    Down "down" "Move down" ROWS "Down, j";
    Left "left" "Move left in the grid, gallery or compact view" TILES "Left" "Left, h";
    Right "right" "Move right in the grid, gallery or compact view" TILES "Right" "Right, l";
    Fold "fold" "Tree: fold, or go to the folder it is in" TREE "Left" "Left, h";
    Unfold "unfold" "Tree: unfold, or go into the folder" TREE "Right" "Right, l";
    First "first" "Go to the first" ROWS "Home, g g";
    Last "last" "Go to the last" ROWS "End, G";
    PageDown "page_down" "Page down" ROWS "PgDn" "PgDn, Ctrl+D, Ctrl+F";
    PageUp "page_up" "Page up" ROWS "PgUp, Ctrl+U" "PgUp, Ctrl+U, Ctrl+B";

    Select "select" "Select or unselect" ROWS "m";
    SelectRange "select_range" "Select a range" ROWS "V";
    SelectAll "select_all" "Select all" ROWS "Ctrl+A";

    Cut "cut" "Cut" ROWS "Ctrl+X, d d";
    Copy "copy" "Copy" ROWS "Ctrl+C, y y";
    Paste "paste" "Paste" ROWS "Ctrl+V, p p";
    CopyPath "copy_path" "Copy the path" ROWS "y p";
    Rename "rename" "Rename" ROWS "F2, r, c w";
    Trash "trash" "Move to trash" ALL "Del, D" "Del, D, x";
    Delete "delete" "Delete for good" ALL "Shift+Del, X";
    NewFolder "new_folder" "New folder" ROWS "Ctrl+Shift+N, A";
    NewFile "new_file" "New file" ROWS "a";
    Undo "undo" "Undo" ALL "Ctrl+Z, u";
    Redo "redo" "Redo" ALL "Ctrl+Y" "Ctrl+Y, Ctrl+R";
    CopyAcross "copy_across" "Copy to the other folder" ROWS "C";
    MoveAcross "move_across" "Move to the other folder" ROWS "M";
    Properties "properties" "Properties" ROWS "I, Alt+Enter";

    View "view" "Look at the file" ROWS "Space";
    Preview "preview" "Show or hide the preview" ROWS "i";
    Wider "preview_wider" "Make the preview larger" ROWS ">";
    Narrower "preview_narrower" "Make the preview smaller" ROWS "<";
    ToggleView "toggle_view" "Switch between list and grid" ROWS "v";
    ListView "list_view" "Show as a list" ALL "Ctrl+1";
    GridView "grid_view" "Show as a grid" ALL "Ctrl+2";
    ColumnsView "columns_view" "Show as columns" ALL "";
    GalleryView "gallery_view" "Show as a gallery" ALL "";
    CompactView "compact_view" "Show as a compact list" ALL "";
    TreeView "tree_view" "Show as a tree" ALL "";
    Views "view_menu" "View…" ROWS "w";
    Bigger "bigger" "Larger pictures" GRID "+, =";
    Smaller "smaller" "Smaller pictures" GRID "-";
    Hidden "hidden" "Show or hide hidden files" ROWS "Ctrl+H, .";
    Refresh "refresh" "Read the folder again" ALL "F5, R";
    TwoFolders "two_folders" "Two folders side by side" ALL "F3";

    Filter "filter" "Find in this folder…" ROWS "Ctrl+F, /, f" "/, f";
    Search "search" "Search by name below…" ALL "s";
    SearchContents "search_contents" "Search in files below…" ALL "S";
    Reveal "reveal" "Open the folder of a result" ROWS "L";

    NewTab "new_tab" "New tab" ALL "Ctrl+T";
    NewWindow "new_window" "New window" ALL "Ctrl+N";
    CloseTab "close_tab" "Close the tab" ALL "Ctrl+W";
    NextTab "next_tab" "Next tab" ROWS "Tab";
    PreviousTab "previous_tab" "Previous tab" ROWS "Shift+Tab";
    MarkFolder "mark_folder" "Add this folder to the sidebar, or take it off" ROWS "Ctrl+D" "";
    Terminal "terminal" "Open a terminal here" ROWS "t";
    Settings "settings" "Settings" ALL ",";
    Commands "commands" "All commands and their keys" ALL "Ctrl+P, F1" "Ctrl+P, F1, :";
    Quit "quit" "Quit" ALL "q";

    ViewClose "view_close" "In the viewer: close" IN_VIEW "Space";
    ViewQuit "view_quit" "In the viewer: quit" IN_VIEW "q";
    ViewOpen "view_open" "In the viewer: open in its program" IN_VIEW "o";
    ViewFolder "view_folder" "In a viewer by itself: show in its folder" IN_VIEW "L";
    ViewFind "view_find" "In the preview: find in the file" IN_VIEW "/, Ctrl+F";
    ViewSource "view_source" "In the preview: a page or its source" IN_VIEW "s";
    ViewWrap "view_wrap" "In the preview: wrap long lines" IN_VIEW "w";
    MediaPlay "media_play" "Video and sound: play or pause" IN_MEDIA "p, Enter";
    MediaSound "media_sound" "Video and sound: sound on or off" IN_MEDIA "m";
    MediaMore "media_more" "Pictures and sound: closer, or louder" IN_MEDIA "+, =";
    MediaLess "media_less" "Pictures and sound: further, or quieter" IN_MEDIA "-";
    MediaFit "media_fit" "Pictures: the whole of it" IN_MEDIA "0";
    MediaFull "media_full" "Pictures: its own size" IN_MEDIA "1";
    MediaTurn "media_turn" "Pictures: turn" IN_MEDIA "r";
    MediaWhole "media_whole" "Pictures and video: the whole window" IN_MEDIA "f";
    PaperContents "paper_contents" "Documents: table of contents" IN_PAPER "t";
    PaperNext "paper_next" "Documents: next chapter" IN_PAPER "n, ]";
    PaperPrevious "paper_previous" "Documents: chapter before" IN_PAPER "p, [";
}

/// Where Left and "-" are not wanted for something else.
const ASIDE: u32 = LIST | DISK;
/// Where Left is wanted for something else, and "-" is not.
const DASH: u32 = STRIP | COMPACT | TREE;

impl Do {
    /// Held with Shift it takes what it passes along.
    fn moves(self) -> bool {
        use Do::{Down, First, Last, Left, PageDown, PageUp, Right, Up};
        matches!(
            self,
            Up | Down | Left | Right | Do::Fold | Do::Unfold | First | Last | PageDown | PageUp
        )
    }
}

/// The keys of `entry` under `settings`, before the user's own.
fn usual(entry: &Entry, settings: &Settings) -> String {
    let vi = settings.keys == settings::Keys::Vi;
    let keys = entry.vi.filter(|_| vi).unwrap_or(entry.keys);
    let mark = settings.space == settings::Space::Mark;
    let renames = settings.enter == settings::Enter::Rename;
    let back = settings.backspace == settings::Backspace::Back;
    let without = |key: &str| keys.split(", ").filter(|k| *k != key).collect::<Vec<_>>().join(", ");
    match entry.what {
        Do::View if mark => without("Space"),
        Do::Select if mark => format!("{keys}, Space"),
        Do::Open if renames => without("Enter"),
        Do::Rename if renames => format!("Enter, {keys}"),
        Do::Parent if back => without("Backspace"),
        Do::Back if back => format!("{keys}, Backspace"),
        _ => keys.to_owned(),
    }
}

/// The table under `settings`, its commands in the order of [`Do`], and what of the user's
/// own keys can't be read.
pub fn keymap(settings: &Settings) -> (Keymap, Vec<String>) {
    let mut keys = Keymap::default();
    let mut problems = Vec::new();
    for entry in ENTRIES {
        if keys.add(entry.name, entry.title, entry.places, &usual(entry, settings)).is_err() {
            unreachable!("the keys of the table can be read");
        }
    }
    for (name, said) in &settings.bound {
        match (keys.find(name), qxtui::core::keymap::parse_keys(said)) {
            (Some(at), Ok(own)) => keys.bind(at, own),
            (None, _) => problems.push(format!("key.{name}: there is no command “{name}”")),
            (_, Err(problem)) => problems.push(format!("key.{name}: {problem}")),
        }
    }
    (keys, problems)
}

/// The list of commands while it is open.
pub struct List {
    picker: qxtui::core::Id<Picker>,
    /// The command of each line; `None` for the line that turns to changing keys.
    lines: Vec<Option<usize>>,
    /// Enter and a click change a key rather than run.
    changing: bool,
}

/// A command waiting for its new key.
pub struct Capture {
    at: usize,
    window: qxtui::core::Id<Modal<Files>>,
}

impl Files {
    fn key_place(&self) -> u32 {
        let tab = self.tab();
        match tab.view.view {
            _ if tab.usage.is_some() => DISK,
            ViewKind::Gallery => STRIP,
            ViewKind::Compact => COMPACT,
            // what a search found is a plain list, in the tree too
            _ if tab.is_tree() && tab.find.is_none() => TREE,
            _ if self.is_grid() => GRID,
            _ => LIST,
        }
    }

    /// Runs what `key` stands for, or remembers it as the first of two.
    pub(super) fn command_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let waiting = self.pending.take();
        let Some(chord) = Chord::of(key) else { return false };
        let place = self.key_place();
        let mut hit = self.keymap.hit(place, waiting, chord);
        if hit == Hit::Nothing && chord.shift {
            let bare = Chord { shift: false, ..chord };
            hit = match self.keymap.hit(place, None, bare) {
                Hit::Run(at) if ENTRIES[at].what.moves() => Hit::Run(at),
                _ => Hit::Nothing,
            };
        }
        match hit {
            // a capital is its own key: only a Shift the chord kept takes what a move passes
            Hit::Run(at) => self.run(ui, ENTRIES[at].what, chord.shift),
            Hit::Wait => self.pending = Some(chord),
            Hit::Nothing => return false,
        }
        true
    }

    fn run(&mut self, ui: &mut Ui<Self>, what: Do, extend: bool) {
        let disk = self.tab().usage.is_some();
        let page = 20;
        match what {
            Do::Open | Do::Into => self.enter(ui),
            Do::Parent | Do::ParentAside | Do::ParentStrip => self.up(ui),
            Do::Back => self.back(ui),
            Do::Forward => self.forward(ui),
            Do::Home => {
                let home = self.home().to_owned();
                self.open(ui, home);
            }
            Do::GoTo => self.write_path(ui),
            Do::Escape if disk => self.close_usage(ui),
            Do::Escape => self.escape(ui),
            Do::Up => self.step_line(false, extend),
            Do::Down => self.step_line(true, extend),
            Do::Left => self.step_aside(false, extend),
            Do::Right => self.step_aside(true, extend),
            Do::Fold => self.step_through(false, extend),
            Do::Unfold => self.step_through(true, extend),
            Do::First => self.moving().step(isize::MIN, extend),
            Do::Last => self.moving().step(isize::MAX, extend),
            Do::PageDown => self.moving().step(page, extend),
            Do::PageUp => self.moving().step(-page, extend),
            Do::Select => self.moving().mark(),
            Do::SelectRange => self.listing_mut().toggle_visual(),
            Do::SelectAll => self.listing_mut().pick_all(),
            Do::Cut => self.hold(ui, true),
            Do::Copy => self.hold(ui, false),
            Do::Paste => self.paste(ui),
            Do::CopyPath => self.copy_path(ui),
            Do::Rename => self.rename(ui),
            Do::Trash | Do::Delete if disk => {
                let Some(path) = self.disk_chosen(ui) else { return };
                if what == Do::Delete {
                    self.disk_delete(ui, path);
                } else {
                    self.disk_trash(ui, path);
                }
            }
            Do::Trash => self.trash(ui),
            Do::Delete => self.delete(ui),
            Do::NewFolder => self.make(ui, true),
            Do::NewFile => self.make(ui, false),
            Do::Undo => self.undo(ui, false),
            Do::Redo => self.undo(ui, true),
            Do::CopyAcross => self.send_across(ui, false),
            Do::MoveAcross => self.send_across(ui, true),
            Do::Properties => self.open_properties(ui, None),
            Do::View => self.look_at_file(ui),
            Do::Preview => self.toggle_side(ui),
            Do::Wider => self.resize_preview(ui, 2),
            Do::Narrower => self.resize_preview(ui, -2),
            Do::ToggleView => self.toggle_grid(),
            Do::Views => {
                let pane = ui.rect(self.panes.folder[usize::from(self.sides().right)]);
                self.view_menu(ui, Point::new(pane.x + 2, pane.y + 1));
            }
            Do::ListView
            | Do::GridView
            | Do::ColumnsView
            | Do::GalleryView
            | Do::CompactView
            | Do::TreeView => {
                if disk {
                    self.leave_usage(ui);
                }
                self.set_view(match what {
                    Do::GridView => ViewKind::Grid,
                    Do::ColumnsView => ViewKind::Columns,
                    Do::GalleryView => ViewKind::Gallery,
                    Do::CompactView => ViewKind::Compact,
                    Do::TreeView => ViewKind::Tree,
                    _ => ViewKind::Details,
                });
            }
            Do::Bigger => self.resize_grid(1),
            Do::Smaller => self.resize_grid(-1),
            Do::Hidden => self.toggle_hidden(ui),
            Do::Refresh if disk => self.count_again(),
            Do::Refresh => self.read_again(ui),
            Do::TwoFolders => self.toggle_two(ui),
            Do::Filter => self.ask_filter(ui),
            Do::Search => self.open_find(ui, Within::Names),
            Do::SearchContents => self.open_find(ui, Within::Contents),
            Do::Reveal => self.reveal_in_folder(ui),
            Do::NewWindow => {
                let shown = self.tab().folder.path().to_owned();
                self.new_windows(ui, vec![shown]);
            }
            Do::NewTab => {
                let path = self.tab().folder.path().to_owned();
                self.new_tab(ui, path);
            }
            Do::CloseTab => self.close_tab(ui, self.current),
            Do::NextTab => self.turn_tab(ui, 1),
            Do::PreviousTab => self.turn_tab(ui, self.tabs.len() - 1),
            Do::MarkFolder => {
                if self.tab().shelf.is_none() {
                    let folder = self.tab().folder.path().to_owned();
                    self.mark(ui, &folder);
                }
            }
            Do::Terminal => self.terminal_here(ui),
            Do::Settings => self.open_settings(ui),
            Do::Commands => self.open_commands(ui, false),
            Do::Quit => self.quit(ui),
            // the preview's own: its places are none of the window's
            Do::ViewClose
            | Do::ViewQuit
            | Do::ViewOpen
            | Do::ViewFolder
            | Do::ViewFind
            | Do::ViewSource
            | Do::ViewWrap
            | Do::MediaPlay
            | Do::MediaSound
            | Do::MediaMore
            | Do::MediaLess
            | Do::MediaFit
            | Do::MediaFull
            | Do::MediaTurn
            | Do::MediaWhole
            | Do::PaperContents
            | Do::PaperNext
            | Do::PaperPrevious => {}
        }
    }

    fn look_at_file(&mut self, ui: &mut Ui<Self>) {
        if let Some((path, folder)) = self.here() {
            if !self.in_archive() {
                self.view_file(ui, path);
            } else if !folder {
                self.open_member(ui, path, false);
            }
        }
    }

    /// The keys a menu names beside each command: the first that this terminal can send.
    pub(super) fn key_hints(&self, ui: &Ui<Self>) -> impl Fn(Do) -> Option<String> + use<> {
        let all = ui.key_releases_available();
        let first = |command: &Command| {
            command.keys().iter().find(|key| all || key.plain_sends()).map(Stroke::to_string)
        };
        let hints: Vec<Option<String>> = self.keymap.commands().iter().map(first).collect();
        move |what| hints[what as usize].clone()
    }

    /// How a notice says what pastes what was just taken, if a key does.
    pub(super) fn paste_with(&self, ui: &Ui<Self>) -> String {
        self.key_hints(ui)(Do::Paste).map_or_else(String::new, |key| format!(": paste with {key}"))
    }

    /// Takes these keys, and hands them to the preview beside the folder.
    pub(super) fn set_keys(&mut self, ui: &mut Ui<Self>, keys: Keymap) {
        self.keymap = Arc::new(keys);
        self.hand_keys(ui);
    }

    fn hand_keys(&self, ui: &mut Ui<Self>) {
        for preview in [self.panes.side].into_iter().chain(self.panes.large) {
            if let Some(preview) = ui.get_mut(preview) {
                preview.keys = Some(Arc::clone(&self.keymap));
            }
        }
    }

    /// The keys as the settings and the user's own say, and what of those can't be read.
    pub(super) fn read_keys(&mut self, ui: &mut Ui<Self>) {
        let (keys, problems) = keymap(&self.settings);
        self.set_keys(ui, keys);
        // one notice: each would cover the one before
        match problems.as_slice() {
            [] => {}
            [one] => ui.toast(format!("Settings: {one}")),
            [one, more @ ..] => ui.toast(format!("Settings: {one} (and {} more)", more.len())),
        }
    }

    /// What the list says beside the command at `at`.
    fn line_hint(&self, ui: &Ui<Self>, at: usize) -> String {
        let keys = self.keymap.commands()[at].keys();
        let all = ui.key_releases_available();
        let sent: Vec<Stroke> = keys.iter().copied().filter(|k| all || k.plain_sends()).collect();
        let mut hint = if sent.is_empty() && !keys.is_empty() {
            format!("{} (not in this terminal)", keys_text(keys))
        } else {
            keys_text(&sent)
        };
        if let Some(other) = self.keymap.clashes(at).next() {
            hint = format!("{hint} · also {}", self.keymap.commands()[other].title);
        }
        hint
    }

    /// The list: of what runs here, or, to change keys, of everything.
    pub fn open_commands(&mut self, ui: &mut Ui<Self>, changing: bool) {
        let place = self.key_place();
        let commands = self.keymap.commands();
        let listed = |at: &usize| {
            changing || (commands[*at].places & place != 0 && ENTRIES[*at].what != Do::Commands)
        };
        let mut lines: Vec<Option<usize>> = (0..commands.len()).filter(listed).map(Some).collect();
        let mut titles: Vec<String> =
            lines.iter().flatten().map(|&at| commands[at].title.clone()).collect();
        if !changing {
            lines.push(None);
            titles.push("Change the keys…".to_owned());
        }
        let title = match changing {
            true => "Change a key · Ctrl+R sets back · Ctrl+X: none",
            false => "Commands · Ctrl+E changes a key",
        };
        let hints = lines.iter().map(|at| at.map_or_else(String::new, |at| self.line_hint(ui, at)));
        let picker = Picker::new(title, titles).hints(hints.collect()).commands().stays_open();
        let picker = ui.open(picker.search(|query, items, shown| {
            let mut found: Vec<(i32, u32)> = (0..)
                .zip(items)
                .filter_map(|(at, item)| Some((fuzzy::score(item, query)?, at)))
                .collect();
            found.sort_by_key(|&(score, at)| (-score, at));
            shown.extend(found.into_iter().map(|(_, at)| at));
        }));
        ui.on(picker, |event| match event {
            PickerEvent::Picked { item, .. } => Some(Msg::CommandPicked(item)),
            PickerEvent::Key { ch, row, .. } => Some(Msg::CommandKey(ch, row)),
            PickerEvent::Created(_) => None,
        });
        self.command_list = Some(List { picker, lines, changing });
    }

    pub(super) fn command_picked(&mut self, ui: &mut Ui<Self>, item: usize) {
        let Some(list) = &self.command_list else { return };
        let (picker, changing) = (list.picker, list.changing);
        match list.lines.get(item).copied().flatten() {
            Some(at) if changing => {
                // pressed by the pointer, it is still the line the list's keys are for
                if let Some(picker) = ui.get_mut(picker)
                    && let Some(row) =
                        picker.shown().iter().position(|&shown| shown as usize == item)
                {
                    picker.set_cursor(row);
                }
                self.ask_key(ui, at);
            }
            Some(at) => {
                ui.close(picker);
                self.command_list = None;
                self.run(ui, ENTRIES[at].what, false);
                self.changed(ui);
            }
            None => {
                ui.close(picker);
                self.open_commands(ui, true);
            }
        }
    }

    /// Ctrl+E, Ctrl+R or Ctrl+X on a line of the list.
    pub(super) fn command_list_key(&mut self, ui: &mut Ui<Self>, ch: char, row: usize) {
        let Some(list) = &self.command_list else { return };
        let item = ui.get(list.picker).and_then(|picker| picker.shown().get(row).copied());
        let Some(at) = item.and_then(|item| list.lines[item as usize]) else { return };
        match ch {
            '\x05' => self.ask_key(ui, at),
            '\x12' => self.bind(ui, at, None),
            '\x18' => self.bind(ui, at, Some(Vec::new())),
            _ => {}
        }
    }

    fn ask_key(&mut self, ui: &mut Ui<Self>, at: usize) {
        let command = &self.keymap.commands()[at];
        let mut window = Modal::new(format!("New key for “{}”", command.title))
            .line("Press it now. Esc leaves it as it is.");
        if !ui.key_releases_available() {
            window = window
                .line("This terminal can't send every key: Ctrl with a digit arrives as")
                .line("another one, and Alt with a letter as two.");
        }
        let mut window = window.chip("Cancel").chip("No key").chip("Set back");
        // every key is the new one, so none may seem to press a button
        window.chips_by_pointer = true;
        let window = ui.open(window);
        ui.on(window, |event| match event {
            ModalEvent::Chip(chip) => Some(Msg::KeyChip(chip)),
            _ => None,
        });
        self.capture = Some(Capture { at, window });
    }

    /// The next key goes to the command that waits for one.
    pub(super) fn capture_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let Some(&Capture { at, window }) = self.capture.as_ref() else { return false };
        // closed by a press beside it
        if ui.get(window).is_none() {
            self.capture = None;
            return false;
        }
        let Some(chord) = Chord::of(key).filter(|_| key.kind == KeyKind::Press) else {
            return true;
        };
        self.capture = None;
        ui.close(window);
        if key.key != Key::Escape {
            self.bind(ui, at, Some(vec![Stroke { first: chord, then: None }]));
        }
        true
    }

    pub(super) fn key_chip(&mut self, ui: &mut Ui<Self>, chip: usize) {
        let Some(Capture { at, window }) = self.capture.take() else { return };
        ui.close(window);
        match chip {
            1 => self.bind(ui, at, Some(Vec::new())),
            2 => self.bind(ui, at, None),
            _ => {}
        }
    }

    /// Gives the command at `at` these keys, or its usual ones back, and writes that down.
    fn bind(&mut self, ui: &mut Ui<Self>, at: usize, own: Option<Vec<Stroke>>) {
        let name = ENTRIES[at].name.to_owned();
        match own {
            Some(own) if own != self.keymap.commands()[at].usual_keys() => {
                self.settings.bound.insert(name, keys_text(&own));
                Arc::make_mut(&mut self.keymap).bind(at, own);
            }
            _ => {
                self.settings.bound.remove(&name);
                Arc::make_mut(&mut self.keymap).reset(at);
            }
        }
        self.hand_keys(ui);
        self.save();
        let Some(list) = &self.command_list else { return };
        let hints: Vec<String> = list
            .lines
            .iter()
            .map(|at| at.map_or_else(String::new, |at| self.line_hint(ui, at)))
            .collect();
        if let Some(picker) = ui.get_mut(list.picker) {
            picker.set_hints(hints);
        }
    }
}
