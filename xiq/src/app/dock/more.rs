//! What an app's right-click menu, in the dock and the launcher, has of the
//! app's own: what its icon in the tray offers and, of Steam, the games played
//! last. The tray's worker finds it; the menu opens once it has, or without it
//! if that takes too long.

use super::*;
use crate::services::steam::{self, Game};
use crate::services::tray::{Cmd, MenuEntry, TrayItem};

/// The longest a menu waits to be complete.
const WAIT: Duration = Duration::from_millis(300);
/// So many games at most, as Steam's own menu has.
pub const GAMES: usize = 5;

/// What a menu has of the app's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct More {
    /// The key of its tray icon, and what that offers.
    pub tray: String,
    pub entries: Vec<MenuEntry>,
    pub games: Vec<Game>,
}

impl More {
    fn new(tray: String, entries: Vec<MenuEntry>, mut games: Vec<Game>) -> Self {
        // (Steam's own menu has them, if it runs.)
        if games.iter().any(|g| entries.iter().any(|e| e.label == g.name)) {
            games.clear();
        }
        Self { tray, entries, games }
    }

    /// It offers something called that.
    pub fn has(&self, label: &str) -> bool {
        self.entries.iter().any(|e| !e.separator && !e.submenu && e.label.eq_ignore_ascii_case(label))
    }
}

/// The menu of an app that was right-clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Opening {
    /// Icon by its key, and whether it is pinned; where on the dock.
    Dock { out: usize, key: (String, bool), at: (f64, f64) },
    /// The launcher's row, and the app that was on it.
    Row { out: usize, row: usize, app: String, at: (f64, f64) },
}

/// One that waits for what is the app's own.
#[derive(Debug)]
pub struct Asked {
    what: Opening,
    until: Instant,
}

/// The tray icon of an app: by what it calls itself, else by the program it is
/// of. `classes`: what the app's windows say they are.
fn tray_of<'a>(items: &'a [TrayItem], apps: &[App], app: Option<usize>, classes: &[&str]) -> Option<&'a TrayItem> {
    let its = |name: &str| {
        !name.is_empty() && (classes.iter().any(|c| c.eq_ignore_ascii_case(name)) || app.is_some_and(|i| apps[i].is_called(name)))
    };
    let with_menu = || items.iter().filter(|t| t.menu.is_some());
    with_menu()
        .find(|t| its(&t.id))
        .or_else(|| with_menu().find(|t| its(&t.title)))
        .or_else(|| with_menu().find(|t| its(&t.program)))
        // (As a window of that program would be.)
        .or_else(|| with_menu().find(|t| app.is_some() && !t.program.is_empty() && crate::launcher::match_app(apps, &t.program) == app))
}

impl AppState {
    /// Right-click on a dock icon.
    pub(in crate::app) fn ask_dock_menu(&mut self, out: usize, e: Entry, at: (f64, f64)) {
        let windows = &self.model.comp.windows;
        let classes: Vec<&str> = windows.iter().filter(|w| e.windows.contains(&w.id)).map(|w| w.app_id.as_str()).collect();
        let tray = tray_of(&self.tray_items, &self.dock_apps, e.app, &classes).map(|t| t.key.clone());
        self.ask_menu(Opening::Dock { out, key: (e.key.clone(), e.pinned), at }, tray, &e.key);
    }

    /// Right-click on a row of the launcher.
    pub(in crate::app) fn ask_launcher_menu(&mut self, out: usize, row: usize, at: (f64, f64)) {
        let Some(id) = self.launcher.row_app_id(row) else { return };
        self.dock_apps();
        let app = self.dock_apps.iter().position(|a| a.id == id);
        let tray = tray_of(&self.tray_items, &self.dock_apps, app, &[]).map(|t| t.key.clone());
        self.ask_menu(Opening::Row { out, row, app: id.clone(), at }, tray, &id);
    }

    fn ask_menu(&mut self, what: Opening, tray: Option<String>, id: &str) {
        self.dock_more = More::default();
        let steam = steam::is_steam(id).then(|| id.to_string());
        match self.tray.as_ref().filter(|_| tray.is_some() || steam.is_some()) {
            Some(t) => {
                t.send(Cmd::Offers { key: tray, steam });
                self.dock_asked = Some(Asked { what, until: Instant::now() + WAIT });
            }
            None => self.open_asked(what),
        }
    }

    /// The worker has found what an app offers.
    pub(in crate::app) fn on_offers(&mut self, tray: Option<String>, entries: Vec<MenuEntry>, games: Vec<Game>) {
        // (None waits: it came too late.)
        let Some(asked) = self.dock_asked.take() else { return };
        self.dock_more = More::new(tray.unwrap_or_default(), entries, games);
        self.open_asked(asked.what);
    }

    /// A menu that has waited long enough opens without it.
    pub(in crate::app) fn asked_check(&mut self, now: Instant) {
        if let Some(asked) = self.dock_asked.take_if(|a| a.until <= now) {
            self.open_asked(asked.what);
        }
    }

    /// When the loop must wake for that.
    pub(in crate::app) fn next_asked(&self) -> Option<Duration> {
        self.dock_asked.as_ref().map(|a| a.until.saturating_duration_since(Instant::now()))
    }

    fn open_asked(&mut self, what: Opening) {
        self.dock_asked = None;
        match what {
            Opening::Dock { out, key, at } => self.open_dock_menu_at(out, Some(key), at.0, at.1),
            // (What is typed meanwhile has other apps there.)
            Opening::Row { out, row, app, at } if self.launcher.row_app_id(row) == Some(app.clone()) => self.open_launcher_menu(out, row, at.0, at.1),
            Opening::Row { .. } => {}
        }
    }
}

#[cfg(test)]
#[path = "more_tests.rs"]
mod tests;
