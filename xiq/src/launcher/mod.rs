//! The app launcher (`xiq launcher toggle`): search apps, switch windows,
//! find files, run commands, calculate, power actions — ranked by match
//! quality plus what it has learned from you.
//!
//! Pure state machine: keys and queries in, rows and [`Effect`]s out. The
//! app layer draws the rows (`view`) and carries out the effects (spawning,
//! focusing, copying), so everything here is testable without a compositor.
//!
//! Ranking (apps and power actions, non-empty query):
//! `100·quality + 18·ln(1 + frecency)·quality + 90·learned`.
//! `quality` (0..1) is the fuzzy match averaged over the query's words, each
//! word scored against its best field (name > executable > generic name >
//! keywords > comment). Usage is *multiplied* by quality, so heavy use can't
//! lift a poor match over a good one; `learned` (what you picked before for
//! this prefix) is added — it is direct evidence of intent.

pub mod calc;
pub mod desktop;
pub mod fuzzy;
pub mod history;
pub mod icons;
pub mod pins;
pub mod view;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use crate::config as C;
use crate::services::compositor::{SessionAct, Window};
use desktop::App;
use history::History;
use pins::Pins;

/// Rows visible at once (the panel grows up to this, then scrolls).
pub const MAX_ROWS: usize = 12;
/// File results shown.
const MAX_FILES: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(Default)]
pub enum Mode {
    /// Apps (+ power actions, calculator, web search, `!run`, `/files`).
    #[default]
    Apps,
    Windows,
    Power,
}

/// What activating a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    App(usize),
    Window(String),
    Run(String),
    File(PathBuf),
    Calc(f64),
    Search(String),
    Power(usize),
    /// One of xiq's own actions (`config::ACTIONS`).
    Xiq(usize),
    /// Informational row ("Indexing files…").
    Nothing,
}

impl Action {
    /// What is drawn beside it where it has no logo.
    pub fn symbol(&self) -> Option<crate::ui::render::path::Icon> {
        match *self {
            Action::Xiq(i) => Some(C::ACTIONS[i].icon),
            Action::Power(i) => Some(C::POWER[i].icon),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub sub: String,
    /// Icon name (theme name or absolute path). Only apps and windows have
    /// one — their own logo. xiq's own things and those of the session have a
    /// symbol it draws (`Action::symbol`); the other rows (calculator, search,
    /// run, files) stay text-only rather than borrow generic theme icons.
    pub icon: String,
    /// Char positions in `title` the query matched (highlighted).
    pub hl: Vec<usize>,
    pub action: Action,
}

/// Side effects for the app layer to perform.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Start a program (detached), argv form.
    Spawn(Vec<String>),
    /// Run through `sh -c` (detached).
    Shell(String),
    FocusWindow(String),
    /// Put text on the clipboard.
    Copy(String),
    /// One of xiq's own commands (no window opens: no launch prep).
    Internal(String),
    /// Asked of the compositor.
    Session(SessionAct),
}

/// Keys the launcher understands (the keyboard layer maps xkb to these).
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Text(String),
    Backspace,
    /// Ctrl+Backspace / Ctrl+W: delete the word before the cursor.
    BackWord,
    /// Ctrl+U: delete to the start.
    BackAll,
    Delete,
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    PageUp,
    PageDown,
    Tab,
    BackTab,
    Enter,
    Escape,
    /// Ctrl+D: pin / unpin the selected app on the dock.
    Pin,
    /// Ctrl+Shift+D: the same on the launcher's shelf.
    Shelve,
    /// Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y.
    Undo,
    Redo,
}

/// A file from the `/` search index.
#[derive(Clone, Debug)]
struct FileEntry {
    path: String,
    lower: String,
    /// Byte offset of the basename in `path`.
    base: usize,
}

#[derive(Default)]
enum Files {
    #[default]
    NotIndexed,
    Indexing(Receiver<Vec<FileEntry>>),
    Ready(Vec<FileEntry>),
}

#[derive(Default)]
pub struct Launcher {
    pub open: bool,
    pub mode: Mode,
    pub query: String,
    /// Cursor position in `query`, in chars.
    pub cursor: usize,
    pub rows: Vec<Row>,
    pub sel: usize,
    /// First visible row of those below the shelf.
    pub scroll: usize,
    pub pins: Pins,
    /// How many of `rows` are on the shelf, the pinned apps above the others:
    /// the first ones.
    pub shelf: usize,
    /// How many a line of the shelf holds, and how many lines there is room for.
    pub board: (usize, usize),
    /// How many rows are shown at most, if not [`MAX_ROWS`].
    pub most: Option<usize>,
    /// How many apps a line of their grid holds, and how many lines are seen;
    /// `None`: they are a list.
    pub grid: Option<(usize, usize)>,
    /// Nothing but the field shows until something is typed or asked for.
    pub bare: bool,
    apps: Vec<App>,
    terminal: Vec<String>,
    windows: Vec<Window>,
    /// "xic" / "niri" / "hyprland" (picks power commands and launch prep).
    compositor: &'static str,
    history: History,
    files: Files,
}


/// Words separated by whitespace (each must match).
fn terms(q: &str) -> Vec<&str> {
    q.split_whitespace().collect()
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Score a candidate: every term must match one of the weighted fields.
/// Returns (quality 0..1, highlight positions in field 0).
fn score_terms(ts: &[&str], fields: &[(&str, f32)]) -> Option<(f32, Vec<usize>)> {
    let mut total = 0.0;
    let mut hl = Vec::new();
    for t in ts {
        let (s, field, m) = fuzzy::best_field(t, fields)?;
        total += s;
        if field == 0 {
            hl.extend(m.positions);
        }
    }
    hl.sort_unstable();
    hl.dedup();
    Some((total / ts.len().max(1) as f32, hl))
}

impl Launcher {
    pub fn new() -> Self {
        Self { history: History::load(), pins: Pins::load(), ..Default::default() }
    }

    /// Open in `mode`: rescans apps (new installs appear), takes the current
    /// window list, clears the query.
    pub fn open(&mut self, mode: Mode, windows: Vec<Window>, compositor: &'static str) {
        self.apps = desktop::scan();
        self.terminal = desktop::terminal(&self.apps);
        self.windows = windows;
        self.compositor = compositor;
        self.mode = mode;
        self.query.clear();
        self.cursor = 0;
        self.open = true;
        self.rebuild();
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Update the window list while open (windows mode stays live).
    pub fn set_windows(&mut self, windows: Vec<Window>) {
        if self.windows != windows {
            self.windows = windows;
            if self.open && self.mode == Mode::Windows {
                self.rebuild();
            }
        }
    }

    /// Mode label shown under the search field ("" for plain apps).
    pub fn mode_label(&self) -> &'static str {
        match self.mode {
            Mode::Power => "power",
            Mode::Windows => "windows",
            Mode::Apps if self.query.starts_with('!') => "run",
            Mode::Apps if self.query.starts_with('/') => "files",
            Mode::Apps => "",
        }
    }

    // ---------------------------------------------------------- ranking --

    pub fn rebuild(&mut self) {
        let q = self.query.clone();
        let pins: Vec<usize> = self.pinned_apps().collect();
        self.shelf = if self.mode == Mode::Apps { pins.len().min(self.board.0 * self.board.1) } else { 0 };
        let found = match self.mode {
            Mode::Windows => self.window_rows(&q),
            Mode::Power => self.power_rows(&q, true),
            Mode::Apps if q.starts_with('!') => run_rows(&q[1..]),
            Mode::Apps if q.starts_with('/') => self.file_rows(&q[1..]),
            Mode::Apps => self.app_rows(&q, &pins),
        };
        self.rows = pins[..self.shelf].iter().map(|i| self.app_row(*i, Vec::new())).chain(found).collect();
        // (What is typed is looked for: Enter starts the best of what is found.)
        self.sel = if q.is_empty() { 0 } else { self.shelf };
        self.scroll = 0;
    }

    /// The same again once an app was pinned or there is other room: what was
    /// selected stays so.
    pub fn refresh(&mut self) {
        let (was, scroll) = (self.selected_app_id(), self.scroll);
        self.rebuild();
        let (across, down) = self.fits();
        let last = self.below().div_ceil(across).saturating_sub(down);
        self.scroll = (scroll / across).min(last) * across;
        // (While something is typed it can be both on the shelf and found.)
        let mut all = (self.shelf..self.rows.len()).chain(0..self.shelf);
        if let Some(i) = was.and_then(|id| all.find(|i| self.row_app_id(*i).as_ref() == Some(&id))) {
            self.sel = i;
        }
        self.reveal();
    }

    /// The pinned apps that are installed.
    fn pinned_apps(&self) -> impl Iterator<Item = usize> + '_ {
        self.pins.iter().filter_map(|id| self.apps.iter().position(|a| a.id == id))
    }

    pub fn pinned(&self) -> usize {
        self.pinned_apps().count()
    }

    /// Whether what is selected is on the shelf.
    pub fn on_shelf(&self) -> bool {
        self.sel < self.shelf
    }

    /// How many rows there are below the shelf.
    pub fn below(&self) -> usize {
        self.rows.len() - self.shelf.min(self.rows.len())
    }

    fn app_row(&self, i: usize, hl: Vec<usize>) -> Row {
        let a = &self.apps[i];
        let sub = if !a.generic.is_empty() { a.generic.clone() } else { a.comment.clone() };
        Row { title: a.name.clone(), sub, icon: a.icon.clone(), hl, action: Action::App(i) }
    }

    fn app_rows(&self, q: &str, pins: &[usize]) -> Vec<Row> {
        let now = history::now();
        let ts = terms(q);
        let mut scored: Vec<(f32, Row)> = Vec::new();
        for (i, a) in self.apps.iter().enumerate() {
            let fr = self.history.frecency(&a.id, now) as f32;
            let (rank, hl) = if ts.is_empty() {
                (fr, Vec::new())
            } else {
                let fields = [
                    (a.name.as_str(), 1.0),
                    (a.exec_name.as_str(), 0.85),
                    (a.generic.as_str(), 0.75),
                    (a.keywords.as_str(), 0.7),
                    (a.comment.as_str(), 0.45),
                ];
                let Some((quality, hl)) = score_terms(&ts, &fields) else { continue };
                let learned = self.history.learned(&a.id, q, now) as f32;
                (100.0 * quality + 18.0 * (1.0 + fr).ln() * quality + 90.0 * learned, hl)
            };
            scored.push((rank, self.app_row(i, hl)));
        }
        if !ts.is_empty() {
            for row in self.power_rows(q, false) {
                // Power actions ranked on the same scale (and learned too).
                let Action::Power(i) = row.action else { continue };
                let a = &C::POWER[i];
                let fields = [(a.name, 1.0), (a.keywords, 0.8), (a.sub, 0.4)];
                let Some((quality, _)) = score_terms(&ts, &fields) else { continue };
                let learned = self.history.learned(&power_id(a.name), q, now) as f32;
                scored.push((100.0 * quality + 90.0 * learned, row));
            }
        }
        if !ts.is_empty() {
            // xiq's own actions, on the same scale (and learned too).
            for (i, a) in C::ACTIONS.iter().enumerate() {
                let fields = [(a.name, 1.0), (a.keywords, 0.8), (a.sub, 0.4)];
                let Some((quality, hl)) = score_terms(&ts, &fields) else { continue };
                let learned = self.history.learned(&xiq_id(a.name), q, now) as f32;
                let row = Row { title: a.name.into(), sub: a.sub.into(), icon: String::new(), hl, action: Action::Xiq(i) };
                scored.push((100.0 * quality + 90.0 * learned, row));
            }
        }
        // Stable sort: ties keep name order (apps are scanned sorted by name).
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut list: Vec<Row> = scored.into_iter().map(|(_, r)| r).collect();
        if ts.is_empty() {
            // Those on the shelf are not here too, and pinned ones it has no
            // room for come first.
            let pin = |r: &Row| pins.iter().position(|p| r.action == Action::App(*p));
            list.retain(|r| pin(r).is_none_or(|k| k >= self.shelf));
            list.sort_by_key(|r| pin(r).unwrap_or(usize::MAX));
            return list;
        }
        // Calculator first (if math), best match, then web search, the rest.
        let mut out = Vec::new();
        if let Some(v) = calc::eval(q) {
            out.push(Row {
                title: format!("= {}", calc::format(v)),
                sub: "calculator · Enter copies to clipboard".into(),
                icon: String::new(),
                hl: Vec::new(),
                action: Action::Calc(v),
            });
        }
        let search = Row {
            title: format!("Search: {q}"),
            sub: "open in your browser".into(),
            icon: String::new(),
            hl: Vec::new(),
            action: Action::Search(format!("{}{}", C::SEARCH_URL, url_encode(q))),
        };
        let mut it = list.into_iter();
        if let Some(best) = it.next() {
            out.push(best);
        }
        out.push(search);
        out.extend(it);
        out
    }

    fn power_rows(&self, q: &str, show_all: bool) -> Vec<Row> {
        let ts = terms(q);
        C::POWER
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                let hl = if ts.is_empty() {
                    if !show_all {
                        return None;
                    }
                    Vec::new()
                } else {
                    score_terms(&ts, &[(a.name, 1.0), (a.keywords, 0.8), (a.sub, 0.4)])?.1
                };
                Some(Row { title: a.name.into(), sub: a.sub.into(), icon: String::new(), hl, action: Action::Power(i) })
            })
            .collect()
    }

    fn window_rows(&self, q: &str) -> Vec<Row> {
        let ts = terms(q);
        // Most recent first, but the window you're on goes last (switching
        // to it is pointless) — like Alt-Tab. While the launcher holds the
        // keyboard the compositor may report no focused window at all; the
        // most recently focused one is then the one you were on.
        let current = self.windows.iter().position(|w| w.focused).or((!self.windows.is_empty()).then_some(0));
        let mut order: Vec<&Window> =
            self.windows.iter().enumerate().filter(|(i, _)| Some(*i) != current).map(|(_, w)| w).collect();
        order.extend(current.map(|i| &self.windows[i]));
        let mut scored: Vec<(f32, usize, Row)> = Vec::new();
        for (pos, w) in order.into_iter().enumerate() {
            let title = if w.title.is_empty() { w.app_id.clone() } else { w.title.clone() };
            let (rank, hl) = if ts.is_empty() {
                (0.0, Vec::new())
            } else {
                match score_terms(&ts, &[(&title, 1.0), (&w.app_id, 0.8)]) {
                    Some(r) => r,
                    None => continue,
                }
            };
            let sub = format!("{} — workspace {}", w.app_id, w.workspace);
            let row = Row { title, sub, icon: self.window_icon(&w.app_id), hl, action: Action::Window(w.id.clone()) };
            scored.push((rank, pos, row));
        }
        // Better match first; ties keep recency order.
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, r)| r).collect()
    }

    /// A window's icon: its app's icon (matched by desktop id, executable or
    /// name, case-insensitively — `Spotify` windows belong to the app whose
    /// icon is `spotify-launcher`), else the app id itself as an icon name.
    /// The selected row's desktop id, if it's an app (or an app's window).
    pub fn selected_app_id(&self) -> Option<String> {
        self.row_app_id(self.sel)
    }

    /// Row `i`'s desktop id, if it's an app (or an app's window).
    pub fn row_app_id(&self, i: usize) -> Option<String> {
        match &self.rows.get(i)?.action {
            Action::App(i) => self.apps.get(*i).map(|a| a.id.clone()),
            Action::Window(id) => {
                let w = self.windows.iter().find(|w| w.id == *id)?;
                match_app(&self.apps, &w.app_id).map(|i| self.apps[i].id.clone())
            }
            _ => None,
        }
    }

    fn window_icon(&self, app_id: &str) -> String {
        let id = app_id.to_lowercase();
        let base = |a: &App| a.id.trim_end_matches(".desktop").to_lowercase();
        // Only apps that have an icon can lend one.
        let with_icon = || self.apps.iter().filter(|a| !a.icon.is_empty());
        with_icon()
            .find(|a| base(a) == id)
            .or_else(|| with_icon().find(|a| a.exec_name.to_lowercase() == id))
            .or_else(|| with_icon().find(|a| a.name.to_lowercase() == id))
            .or_else(|| with_icon().find(|a| base(a).starts_with(&id) || id.starts_with(&base(a))))
            .map(|a| a.icon.clone())
            .unwrap_or_else(|| app_id.to_string())
    }

    fn file_rows(&mut self, term: &str) -> Vec<Row> {
        let info = |title: &str, sub: &str| Row {
            title: title.into(),
            sub: sub.into(),
            icon: String::new(),
            hl: Vec::new(),
            action: Action::Nothing,
        };
        self.ensure_file_index();
        let Files::Ready(files) = &self.files else {
            return vec![info("Indexing files…", "building the list of files in your home")];
        };
        let ts: Vec<String> = term.split_whitespace().map(str::to_lowercase).collect();
        if ts.is_empty() {
            return vec![info("Find files…", "type to search every file in your home")];
        }
        let mut scored: Vec<(f32, usize, Vec<usize>)> = Vec::new();
        for (i, f) in files.iter().enumerate() {
            // Cheap prefilter: every term is a subsequence of the path.
            if !ts.iter().all(|t| is_subsequence(t, &f.lower)) {
                continue;
            }
            let base = &f.path[f.base..];
            let mut q = 0.0;
            let mut hl = Vec::new();
            let mut ok = true;
            for t in &ts {
                // Basename matches count fully; path-only matches less.
                match fuzzy::score(t, base) {
                    Some(m) => {
                        q += m.quality;
                        hl.extend(m.positions);
                    }
                    None => match fuzzy::score(t, &f.path) {
                        Some(m) => q += m.quality * 0.6,
                        None => ok = false,
                    },
                }
            }
            if !ok {
                continue;
            }
            // Shallower paths win ties.
            let depth = f.path.matches('/').count() as f32;
            scored.push((q / ts.len() as f32 * 100.0 - depth * 0.5, i, hl));
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let home = std::env::var("HOME").unwrap_or_default();
        let rows: Vec<Row> = scored
            .into_iter()
            .take(MAX_FILES)
            .map(|(_, i, hl)| {
                let f = &files[i];
                let dir = &f.path[..f.base.saturating_sub(1)];
                let dir = dir.strip_prefix(&home).map(|d| format!("~{d}")).unwrap_or_else(|| dir.to_string());
                Row {
                    title: f.path[f.base..].to_string(),
                    sub: dir,
                    icon: String::new(),
                    hl,
                    action: Action::File(PathBuf::from(&f.path)),
                }
            })
            .collect();
        if rows.is_empty() {
            return vec![info(&format!("No files match: {term}"), "")];
        }
        rows
    }

    /// Start indexing `$HOME` with `fd` on a background thread, once.
    fn ensure_file_index(&mut self) {
        if !matches!(self.files, Files::NotIndexed) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let home = std::env::var("HOME").unwrap_or_default();
            let mut cmd = std::process::Command::new("fd");
            // (This thread waits for it, so it is tied to the bar.)
            crate::services::dies_with_us(&mut cmd);
            cmd.args(["--absolute-path", "--hidden", "--type", "f"]);
            for ex in [".git", ".cache", "node_modules", "target", ".rustup", ".cargo", ".local/share/Steam"] {
                cmd.args(["--exclude", ex]);
            }
            let out = cmd.args([".", &home]).output().map(|o| o.stdout).unwrap_or_default();
            let v = String::from_utf8_lossy(&out)
                .lines()
                .map(|p| FileEntry {
                    path: p.to_string(),
                    lower: p.to_lowercase(),
                    base: p.rfind('/').map_or(0, |i| i + 1),
                })
                .collect();
            let _ = tx.send(v);
        });
        self.files = Files::Indexing(rx);
    }

    /// True while the file index is being built (the loop keeps checking).
    pub fn indexing(&self) -> bool {
        matches!(self.files, Files::Indexing(_))
    }

    /// Pick up a finished file index; rebuilds the rows if they show files.
    pub fn poll_index(&mut self) -> bool {
        let landed = match &self.files {
            Files::Indexing(rx) => rx.try_recv().ok(),
            _ => None,
        };
        let Some(v) = landed else { return false };
        self.files = Files::Ready(v);
        if self.open && self.query.starts_with('/') {
            self.rebuild();
        }
        true
    }

    // ------------------------------------------------------------- keys --

    fn char_to_byte(&self, c: usize) -> usize {
        self.query.char_indices().nth(c).map_or(self.query.len(), |(b, _)| b)
    }

    fn set_query(&mut self, q: String, cursor: usize) {
        let changed = q != self.query;
        self.query = q;
        self.cursor = cursor;
        if changed {
            self.rebuild();
        }
    }

    /// Handle a key; returns an effect to perform. Activation and Escape
    /// close the launcher.
    pub fn key(&mut self, k: Key) -> Option<Effect> {
        let len = self.query.chars().count();
        match k {
            Key::Text(t) => {
                let b = self.char_to_byte(self.cursor);
                let mut q = self.query.clone();
                q.insert_str(b, &t);
                self.set_query(q, self.cursor + t.chars().count());
            }
            Key::Backspace if self.cursor > 0 => {
                let (a, b) = (self.char_to_byte(self.cursor - 1), self.char_to_byte(self.cursor));
                let mut q = self.query.clone();
                q.replace_range(a..b, "");
                self.set_query(q, self.cursor - 1);
            }
            Key::BackWord if self.cursor > 0 => {
                let chars: Vec<char> = self.query.chars().collect();
                let mut i = self.cursor;
                while i > 0 && chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                while i > 0 && !chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                let q: String = chars[..i].iter().chain(&chars[self.cursor..]).collect();
                self.set_query(q, i);
            }
            Key::BackAll => {
                let q: String = self.query.chars().skip(self.cursor).collect();
                self.set_query(q, 0);
            }
            Key::Delete if self.cursor < len => {
                let (a, b) = (self.char_to_byte(self.cursor), self.char_to_byte(self.cursor + 1));
                let mut q = self.query.clone();
                q.replace_range(a..b, "");
                self.set_query(q, self.cursor);
            }
            // (What isn't seen is not to be started.)
            Key::Up | Key::Down | Key::PageUp | Key::PageDown if self.is_bare() => self.bare = false,
            Key::Enter if self.is_bare() => {}
            Key::Left if self.in_grid() || self.on_shelf() => self.move_sel(-1),
            Key::Right if self.in_grid() || self.on_shelf() => self.move_sel(1),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(len),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = len,
            Key::Up => self.move_line(false),
            Key::Down => self.move_line(true),
            Key::PageUp => self.move_sel(-(self.shown() as isize)),
            Key::PageDown => self.move_sel(self.shown() as isize),
            Key::Tab | Key::BackTab => {
                // Apps <-> windows (power is opened directly, as before).
                self.mode = if self.mode == Mode::Windows { Mode::Apps } else { Mode::Windows };
                self.rebuild();
            }
            Key::Enter => return self.activate(self.sel),
            Key::Escape => self.close(),
            _ => {}
        }
        None
    }

    /// Move the selection (arrows wrap, page keys stop at the ends) and
    /// keep it scrolled into view.
    pub fn move_sel(&mut self, d: isize) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        let (next, was) = (self.sel.min(n - 1) as isize + d, self.on_shelf());
        self.sel = if d.unsigned_abs() > 1 {
            next.clamp(0, n as isize - 1) as usize
        } else {
            next.rem_euclid(n as isize) as usize
        };
        // Around the end, or all the way up: from the top again.
        if self.on_shelf() && !was {
            self.scroll = 0;
        }
        self.reveal();
    }

    /// The row above or below; in the grid the app there, and at its first and
    /// last line nothing. The shelf's lines are above the first.
    fn move_line(&mut self, down: bool) {
        let ((across, _), board, shelf) = (self.fits(), self.board.0.max(1), self.shelf);
        let (rest, all) = (self.below(), self.rows.len());
        // Which one of a line of `to` is where the `k`th of `of` is.
        let near = |k: usize, of: usize, to: usize| if of == 1 { 0 } else { (2 * k + 1) * to / (2 * of) };
        if self.on_shelf() {
            let last = shelf - 1;
            if down && self.sel / board < last / board {
                self.sel = (self.sel + board).min(last);
            } else if down && rest > 0 {
                self.sel = shelf + (self.scroll + near(self.sel % board, board, across)).min(rest - 1);
            } else if !down && self.sel >= board {
                self.sel -= board;
            } else if !down && across == 1 {
                self.sel = all - 1;
            }
            return self.reveal();
        }
        let (at, last) = (self.sel - shelf, rest.saturating_sub(1));
        if !down && at < across && shelf > 0 {
            self.sel = ((shelf - 1) / board * board + near(at, across, board)).min(shelf - 1);
        } else if across == 1 {
            return self.move_sel(if down { 1 } else { -1 });
        } else if down && at / across < last / across {
            self.sel = shelf + (at + across).min(last);
        } else if !down && at >= across {
            self.sel -= across;
        }
        self.reveal();
    }

    /// Scrolls to where the selection is seen. The shelf always is.
    fn reveal(&mut self) {
        if self.on_shelf() {
            return;
        }
        let (across, down) = self.fits();
        let (line, first) = ((self.sel - self.shelf) / across, self.scroll / across);
        self.scroll = first.clamp((line + 1).saturating_sub(down), line) * across;
    }

    /// Whether the apps are shown as a grid: until something is typed, as what
    /// is found has more to it than an icon and a name.
    pub fn in_grid(&self) -> bool {
        self.grid.is_some() && self.mode == Mode::Apps && self.query.is_empty()
    }

    /// Whether there is nothing but the field to type in.
    pub fn is_bare(&self) -> bool {
        self.bare && self.mode == Mode::Apps && self.query.is_empty()
    }

    /// How many there are in a line, and how many lines are seen at once, below
    /// the shelf.
    pub fn fits(&self) -> (usize, usize) {
        match self.grid.filter(|_| self.in_grid()) {
            Some((across, down)) => (across.max(1), down.max(1)),
            None => (1, self.most.unwrap_or(MAX_ROWS)),
        }
    }

    /// How many rows are seen at once below the shelf.
    pub fn shown(&self) -> usize {
        let (across, down) = self.fits();
        across * down
    }

    /// Select row `i` (pointer hover).
    pub fn hover(&mut self, i: usize) {
        if i < self.rows.len() {
            self.sel = i;
        }
    }

    /// Scroll the list by `d` rows (wheel), keeping the selection visible.
    pub fn scroll_by(&mut self, d: isize) {
        let (across, down) = self.fits();
        let max = self.below().div_ceil(across).saturating_sub(down) as isize;
        self.scroll = ((self.scroll / across) as isize + d).clamp(0, max) as usize * across;
        if !self.on_shelf() {
            let first = self.shelf + self.scroll;
            let last = (first + self.shown() - 1).min(self.rows.len().saturating_sub(1));
            self.sel = self.sel.clamp(first.min(last), last);
        }
    }

    // ------------------------------------------------------- activation --

    /// Activate row `i`: learn from it, close, and say what to do.
    pub fn activate(&mut self, i: usize) -> Option<Effect> {
        let row = self.rows.get(i)?.clone();
        // (One from the shelf is not what was looked for.)
        let q = if i < self.shelf { String::new() } else { self.query.clone() };
        let eff = match row.action {
            Action::Nothing => return None,
            Action::App(a) => {
                let app = self.apps.get(a)?.clone();
                self.history.record(&app.id, &q, history::now());
                if app.terminal {
                    let mut v = self.terminal.clone();
                    v.push("-e".into());
                    v.extend(app.argv);
                    Effect::Spawn(v)
                } else {
                    Effect::Spawn(app.argv)
                }
            }
            Action::Power(p) => {
                let a = &C::POWER[p];
                self.history.record(&power_id(a.name), &q, history::now());
                Self::power(p, self.compositor)
            }
            Action::Xiq(x) => {
                let a = &C::ACTIONS[x];
                self.history.record(&xiq_id(a.name), &q, history::now());
                Effect::Internal(a.cmd.to_string())
            }
            Action::Window(id) => Effect::FocusWindow(id),
            Action::Run(cmd) => Effect::Shell(cmd),
            Action::File(p) => {
                let mut v = self.terminal.clone();
                v.extend(["-e".into(), "nvim".into(), p.to_string_lossy().into_owned()]);
                Effect::Spawn(v)
            }
            Action::Calc(v) => Effect::Copy(calc::format(v)),
            Action::Search(url) => Effect::Spawn(vec!["xdg-open".into(), url]),
        };
        self.close();
        Some(eff)
    }

    /// How power action `p` is done on that compositor.
    pub fn power(p: usize, compositor: &str) -> Effect {
        let a = &C::POWER[p];
        match a.session.filter(|_| compositor == "xic") {
            Some(act) => Effect::Session(act),
            None => Effect::Shell(if compositor == "hyprland" { a.hyprland } else { a.niri }.to_string()),
        }
    }

    /// Run the compositor's launch prep first? (niri: `config::NIRI_LAUNCH_PREP`
    /// shrinks a lone full-width window so the new one opens beside it.)
    pub fn wants_prep(&self, e: &Effect) -> bool {
        matches!(e, Effect::Spawn(_) | Effect::Shell(_)) && self.compositor == "niri"
    }
}

/// History id for one of xiq's own actions.
fn xiq_id(name: &str) -> String {
    format!("xiq:action:{name}")
}

/// History id for a power action.
fn power_id(name: &str) -> String {
    format!("xiq:power:{name}")
}

fn run_rows(cmd: &str) -> Vec<Row> {
    if cmd.trim().is_empty() {
        return Vec::new();
    }
    vec![Row {
        title: format!("Run: {cmd}"),
        sub: "execute in shell".into(),
        icon: String::new(),
        hl: Vec::new(),
        action: Action::Run(cmd.to_string()),
    }]
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut it = hay.chars();
    needle.chars().all(|c| it.any(|h| h == c))
}

/// The desktop app a window belongs to (by its app id / class): desktop id,
/// then program name, then name, then a prefix match either way.
pub fn match_app(apps: &[App], app_id: &str) -> Option<usize> {
    #[cfg(test)]
    MATCHED.with(|n| n.set(n.get() + 1));
    let id = app_id.to_lowercase();
    if id.is_empty() {
        return None;
    }
    let base = |a: &App| a.id.trim_end_matches(".desktop").to_lowercase();
    let pos = |f: &dyn Fn(&App) -> bool| apps.iter().position(f);
    pos(&|a| base(a) == id)
        .or_else(|| pos(&|a| base(a).rsplit('.').next() == Some(id.as_str())))
        .or_else(|| pos(&|a| a.exec_name.to_lowercase() == id))
        .or_else(|| pos(&|a| a.name.to_lowercase() == id))
        .or_else(|| pos(&|a| base(a).starts_with(&id) || id.starts_with(&base(a))))
}

#[cfg(test)]
thread_local! {
    /// How often this thread has looked an app up: it must not be every pass.
    pub static MATCHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, generic: &str, exec: &str) -> App {
        App {
            id: id.into(),
            name: name.into(),
            generic: generic.into(),
            exec_name: exec.into(),
            argv: vec![exec.into()],
            ..Default::default()
        }
    }

    fn launcher() -> Launcher {
        let mut l = Launcher::default();
        l.apps = vec![
            app("firefox.desktop", "Firefox", "Web Browser", "firefox"),
            app("signal.desktop", "Signal", "Messenger", "signal-desktop"),
            app("spotify.desktop", "Spotify", "Music Player", "spotify"),
            app("steam.desktop", "Steam", "Game Launcher", "steam"),
            app("code.desktop", "Visual Studio Code", "Text Editor", "code"),
        ];
        l.terminal = vec!["ghostty".into()];
        l.open = true;
        l.compositor = "niri";
        l
    }

    fn titles(l: &Launcher) -> Vec<&str> {
        l.rows.iter().map(|r| r.title.as_str()).collect()
    }

    fn typed(l: &mut Launcher, s: &str) {
        l.set_query(s.into(), s.chars().count());
    }

    #[test]
    fn best_match_then_search_then_rest() {
        let mut l = launcher();
        typed(&mut l, "vsc");
        assert_eq!(titles(&l)[..2], ["Visual Studio Code", "Search: vsc"]);
        typed(&mut l, "zzzz");
        assert_eq!(titles(&l), ["Search: zzzz"], "no match: just the web search");
    }

    #[test]
    fn multi_word_queries_match_across_fields() {
        let mut l = launcher();
        typed(&mut l, "web browser");
        assert_eq!(titles(&l)[0], "Firefox");
        typed(&mut l, "game steam");
        assert_eq!(titles(&l)[0], "Steam");
    }

    #[test]
    fn learns_your_abbreviation() {
        let mut l = launcher();
        typed(&mut l, "s");
        let before = titles(&l)[0].to_string();
        // Pick Spotify for "s" twice: it should come first for "s".
        for _ in 0..2 {
            l.open = true;
            typed(&mut l, "");
            typed(&mut l, "s");
            let i = l.rows.iter().position(|r| r.title == "Spotify").unwrap();
            assert!(matches!(l.activate(i), Some(Effect::Spawn(_))));
        }
        typed(&mut l, "");
        typed(&mut l, "s");
        assert_eq!(titles(&l)[0], "Spotify", "was {before} before learning");
    }

    #[test]
    fn on_xic_it_is_asked_to_lock_and_to_end_the_session() {
        let mut l = launcher();
        l.compositor = "xic";
        let wanted = [
            ("lock", Effect::Session(SessionAct::Lock)),
            ("logout", Effect::Session(SessionAct::Quit)),
            ("reboot", Effect::Shell("systemctl reboot".into())),
        ];
        for (query, effect) in wanted {
            l.open = true;
            typed(&mut l, query);
            assert_eq!(l.activate(0), Some(effect), "{query}");
        }
    }

    #[test]
    fn the_file_index_dies_with_a_killed_bar() {
        let test = "launcher::tests::the_file_index_dies_with_a_killed_bar";
        crate::services::orphan::assert_dies_with_its_parent(test, "fd", || {
            let mut l = Launcher::default();
            l.ensure_file_index();
            l
        });
    }

    #[test]
    fn calculator_and_power_actions_inline() {
        let mut l = launcher();
        typed(&mut l, "2+3*4");
        assert_eq!(l.rows[0].title, "= 14");
        assert_eq!(l.activate(0), Some(Effect::Copy("14".into())));
        typed(&mut l, "reboot");
        assert_eq!(titles(&l)[0], "Reboot");
        assert_eq!(l.activate(0), Some(Effect::Shell("systemctl reboot".into())));
    }

    #[test]
    fn run_mode_and_terminal_apps() {
        let mut l = launcher();
        typed(&mut l, "!echo hi");
        assert_eq!(l.mode_label(), "run");
        assert_eq!(l.activate(0), Some(Effect::Shell("echo hi".into())));
        l.apps[0].terminal = true;
        typed(&mut l, "firefox");
        let i = l.rows.iter().position(|r| r.title == "Firefox").unwrap();
        assert_eq!(l.activate(i), Some(Effect::Spawn(vec!["ghostty".into(), "-e".into(), "firefox".into()])));
    }

    #[test]
    fn editing_keys() {
        let mut l = launcher();
        for c in ["f", "i", "r", "e"] {
            l.key(Key::Text(c.into()));
        }
        l.key(Key::Left);
        l.key(Key::Left);
        l.key(Key::Text("X".into()));
        assert_eq!((l.query.as_str(), l.cursor), ("fiXre", 3));
        l.key(Key::Backspace);
        assert_eq!(l.query, "fire");
        l.key(Key::End);
        l.key(Key::Text(" fox".into()));
        l.key(Key::BackWord);
        assert_eq!(l.query, "fire ");
        l.key(Key::BackAll);
        assert_eq!((l.query.as_str(), l.cursor), ("", 0));
        l.key(Key::Text("åä".into()));
        l.key(Key::Backspace);
        assert_eq!(l.query, "å", "unicode-safe editing");
    }

    #[test]
    fn selection_wraps_pages_clamp_and_scroll_follows() {
        let mut l = launcher();
        l.rows = (0..30)
            .map(|i| Row { title: i.to_string(), sub: String::new(), icon: String::new(), hl: vec![], action: Action::Nothing })
            .collect();
        l.move_sel(-1);
        assert_eq!(l.sel, 29, "up from the top wraps");
        assert_eq!(l.scroll, 30 - MAX_ROWS, "scrolled to show it");
        l.key(Key::PageDown);
        assert_eq!(l.sel, 29, "page keys clamp");
        l.key(Key::Down);
        assert_eq!((l.sel, l.scroll), (0, 0));
    }

    #[test]
    fn in_the_grid_the_arrows_go_to_the_app_that_is_there() {
        let mut l = launcher();
        l.grid = Some((5, 4));
        l.rows = (0..33)
            .map(|i| Row { title: i.to_string(), sub: String::new(), icon: String::new(), hl: vec![], action: Action::Nothing })
            .collect();
        let mut go = |k: Key| {
            l.key(k);
            (l.sel, l.scroll)
        };
        assert_eq!(go(Key::Up), (0, 0), "nothing above");
        assert_eq!(go(Key::Right), (1, 0));
        assert_eq!(go(Key::Down), (6, 0));
        assert_eq!(go(Key::PageDown), (26, 10), "four lines on, and in sight");
        assert_eq!(go(Key::Right), (27, 10));
        assert_eq!(go(Key::Right), (28, 10));
        assert_eq!(go(Key::Down), (32, 15), "the last, as nothing is right below");
        assert_eq!(go(Key::Down), (32, 15));
        assert_eq!(go(Key::Right), (0, 0), "around the end");
        l.scroll_by(2);
        assert_eq!((l.sel, l.scroll), (10, 10));
        l.scroll_by(50);
        assert_eq!(l.scroll, 15, "no further than its last line");
    }

    #[test]
    fn what_is_typed_is_found_in_a_list_also_from_the_grid() {
        let mut l = launcher();
        l.grid = Some((5, 4));
        l.rebuild();
        assert!(l.in_grid());
        typed(&mut l, "fire");
        assert_eq!((l.in_grid(), l.fits()), (false, (1, MAX_ROWS)));
        l.key(Key::Left);
        assert_eq!(l.cursor, 3, "the arrows are the text's again");
        l.most = Some(6);
        assert_eq!(l.fits(), (1, 6));
        l.query.clear();
        l.mode = Mode::Windows;
        assert!(!l.in_grid());
    }

    /// With room for three in a line, two lines of them, over a list.
    fn with_pins(ids: &[&str]) -> Launcher {
        let mut l = launcher();
        l.board = (3, 2);
        ids.iter().for_each(|id| l.pins.toggle(&format!("{id}.desktop")));
        l.rebuild();
        l
    }

    #[test]
    fn pinned_apps_are_on_a_shelf_and_not_among_the_others_too() {
        let mut l = with_pins(&["steam", "gone", "code"]);
        assert_eq!((l.shelf, titles(&l)), (2, vec!["Steam", "Visual Studio Code", "Firefox", "Signal", "Spotify"]), "in the order they were pinned");
        assert_eq!((l.sel, l.below(), l.pinned()), (0, 3, 2));
        l.mode = Mode::Windows;
        l.rebuild();
        assert_eq!((l.shelf, l.rows.len()), (0, 0));
        // Those there is no room for come first below it.
        let mut l = with_pins(&["steam", "code", "spotify"]);
        l.board = (1, 1);
        l.rebuild();
        assert_eq!((l.shelf, titles(&l)), (1, vec!["Steam", "Visual Studio Code", "Spotify", "Firefox", "Signal"]));
    }

    #[test]
    fn the_shelf_stays_while_the_others_are_searched_and_enter_is_for_what_is_found() {
        let mut l = with_pins(&["steam", "code"]);
        typed(&mut l, "s");
        assert_eq!((l.shelf, l.sel, titles(&l)[..2].to_vec()), (2, 2, vec!["Steam", "Visual Studio Code"]));
        typed(&mut l, "steam");
        assert_eq!((l.sel, titles(&l)[2]), (2, "Steam"), "a pinned one is found as any");
        typed(&mut l, "fire");
        assert_eq!(l.key(Key::Enter), Some(Effect::Spawn(vec!["firefox".into()])));
    }

    /// It was not what was looked for.
    #[test]
    fn an_app_started_from_the_shelf_is_not_learned_for_what_is_typed() {
        let mut l = with_pins(&["steam"]);
        typed(&mut l, "fire");
        assert!(l.activate(0).is_some());
        let now = history::now();
        assert!(l.history.learned("steam.desktop", "fire", now) == 0.0 && l.history.frecency("steam.desktop", now) > 0.9);
    }

    #[test]
    fn the_arrows_go_from_the_shelf_to_what_is_below_it_and_back() {
        let mut l = with_pins(&["steam", "code", "spotify", "signal"]);
        l.apps.extend((0..20).map(|i| app(&format!("x{i:02}"), &format!("X{i:02}"), "", "x")));
        l.rebuild();
        let all = l.rows.len();
        assert_eq!((l.shelf, all), (4, 25));
        let go = |l: &mut Launcher, keys: &[Key]| {
            keys.iter().for_each(|k| drop(l.key(k.clone())));
            l.sel
        };
        assert_eq!(go(&mut l, &[Key::Right]), 1);
        assert_eq!(go(&mut l, &[Key::Down]), 3, "the shelf's last line has one");
        assert_eq!(go(&mut l, &[Key::Down]), 4, "the list's first");
        assert_eq!(go(&mut l, &[Key::Up]), 3);
        assert_eq!(go(&mut l, &[Key::Up, Key::Up]), all - 1, "around, as in a list without a shelf");
        assert_eq!(l.scroll, 21 - MAX_ROWS);
        assert_eq!((go(&mut l, &[Key::Down]), l.scroll), (0, 0));
        // Over a grid the one that is about there.
        l.grid = Some((6, 2));
        l.rebuild();
        assert_eq!(go(&mut l, &[Key::Right, Key::Right, Key::Down, Key::Down]), 4 + 1);
        assert_eq!(go(&mut l, &[Key::Right, Key::Right, Key::Right, Key::Up]), 3);
        assert_eq!(go(&mut l, &[Key::Up, Key::Up]), 0, "nothing above");
        // The wheel is for what is below; what is on the shelf stays selected.
        l.scroll_by(1);
        assert_eq!((l.sel, l.scroll), (0, 6));
        assert_eq!(go(&mut l, &[Key::Right, Key::Right, Key::Right, Key::Down]), 4 + 6 + 1, "of those in sight");
    }

    #[test]
    fn nothing_found_below_the_shelf_is_nothing_to_start() {
        let mut l = with_pins(&["steam"]);
        typed(&mut l, "!");
        assert_eq!((l.shelf, l.below()), (1, 0));
        assert!(l.key(Key::Enter).is_none() && l.open);
        l.key(Key::Down);
        assert_eq!(l.sel, 0);
        l.key(Key::Up);
        assert_eq!(l.sel, 0);
    }

    #[test]
    fn what_is_pinned_stays_selected_where_it_goes() {
        let mut l = with_pins(&["steam"]);
        l.sel = l.rows.iter().position(|r| r.title == "Spotify").unwrap();
        l.pins.toggle("spotify.desktop");
        l.refresh();
        assert_eq!((l.shelf, l.sel, titles(&l)[1]), (2, 1, "Spotify"));
        l.pins.toggle("spotify.desktop");
        l.refresh();
        assert_eq!((l.shelf, titles(&l)[l.sel]), (1, "Spotify"));
        // Searched for, it stays where it was found.
        typed(&mut l, "spotify");
        l.pins.toggle("spotify.desktop");
        l.refresh();
        assert_eq!((l.shelf, l.sel, titles(&l)[2]), (2, 2, "Spotify"));
    }

    #[test]
    fn what_a_bare_field_hides_is_not_started() {
        let mut l = launcher();
        l.bare = true;
        l.rebuild();
        assert!(l.is_bare() && !l.rows.is_empty());
        assert!(l.key(Key::Enter).is_none() && l.open);
        typed(&mut l, "fire");
        assert!(!l.is_bare() && l.key(Key::Enter).is_some());
        let mut l = launcher();
        l.bare = true;
        l.rebuild();
        l.key(Key::Down);
        assert_eq!((l.is_bare(), l.sel), (false, 0), "asked for, they show from the first");
    }

    #[test]
    fn windows_recent_first_current_last() {
        let mut l = launcher();
        let w = |id: &str, t: &str, f: bool| Window { id: id.into(), title: t.into(), app_id: "a".into(), workspace: "1".into(), ws_id: None, focused: f, floating: false, rect: None, minimized: false };
        l.windows = vec![w("1", "current", true), w("2", "previous", false), w("3", "older", false)];
        l.mode = Mode::Windows;
        l.rebuild();
        assert_eq!(titles(&l), ["previous", "older", "current"]);
        assert_eq!(l.activate(0), Some(Effect::FocusWindow("2".into())));
        // The launcher holds the keyboard: nothing reported focused. The
        // most recent window is still the one you were on -> last.
        l.windows = vec![w("1", "current", false), w("2", "previous", false), w("3", "older", false)];
        l.open = true;
        l.rebuild();
        assert_eq!(titles(&l), ["previous", "older", "current"]);
    }

    #[test]
    fn windows_borrow_their_apps_icon() {
        let mut l = launcher();
        l.apps.push(App { id: "spotify-launcher.desktop".into(), name: "Spotify (Launcher)".into(), icon: "spotify-launcher".into(), exec_name: "spotify-launcher".into(), ..Default::default() });
        l.apps.push(App { id: "com.mitchellh.ghostty.desktop".into(), name: "Ghostty".into(), icon: "com.mitchellh.ghostty".into(), exec_name: "ghostty".into(), ..Default::default() });
        assert_eq!(l.window_icon("Spotify"), "spotify-launcher", "case-insensitive prefix of the desktop id");
        assert_eq!(l.window_icon("com.mitchellh.ghostty"), "com.mitchellh.ghostty");
        assert_eq!(l.window_icon("unknown-app"), "unknown-app", "falls back to the app id");
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("rust & go?"), "rust+%26+go%3F");
        assert_eq!(url_encode("åäö"), "%C3%A5%C3%A4%C3%B6");
    }
}
