//! What the window begins with: a folder it was asked for, else what the settings say; and the
//! tabs it has, kept for the next one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use qxtui::core::Ui;

use super::{Env, Files, Write, inside};
use crate::settings::{KeptTab, Settings, Start, Tabs};

/// How long a disk may take to say whether a folder is there, or where a link leads.
const ANSWERS: Duration = Duration::from_millis(200);

pub enum Begin {
    /// The folder named on the command line.
    Asked(PathBuf),
    On(PathBuf),
    Tabs(Tabs),
}

impl From<PathBuf> for Begin {
    fn from(path: PathBuf) -> Begin {
        Begin::On(path)
    }
}

/// `word` as a path: `~` is `home`, and one that is no whole path is below `folder`.
pub fn spelled(word: &str, home: &Path, folder: &Path) -> PathBuf {
    match word.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(under) if under.starts_with('/') => home.join(under.trim_start_matches('/')),
        _ => folder.join(word),
    }
}

/// `path` as one writes it: below the home folder with a `~`.
pub fn written(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(under) if under.as_os_str().is_empty() => "~".to_owned(),
        Ok(under) => format!("~/{}", under.to_string_lossy()),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

/// What `ask` says of `path`; nothing from a disk that doesn't answer.
pub fn in_time<T: Send + 'static>(
    path: PathBuf,
    ask: impl FnOnce(PathBuf) -> T + Send + 'static,
) -> Option<T> {
    let (say, hear) = mpsc::channel();
    std::thread::spawn(move || say.send(ask(path)));
    hear.recv_timeout(ANSWERS).ok()
}

/// `here`: the folder the program was started in.
pub fn begin(env: &Env, here: Option<PathBuf>) -> Begin {
    let said = Settings::load(&env.settings).settings;
    let home = &env.desktop.home;
    let path = match said.start {
        Start::Here => here,
        Start::Home => None,
        Start::Folder if said.start_folder.is_empty() => here,
        Start::Folder => Some(spelled(&said.start_folder, home, home)),
        Start::Last => match still_there(Tabs::load(&env.settings), env) {
            kept if !kept.tabs.is_empty() => return Begin::Tabs(kept),
            _ => here,
        },
    };
    Begin::On(path.unwrap_or_else(|| home.clone()))
}

/// Without the folders that are gone. A disk that doesn't answer is taken at its word: its tab
/// is read in its own time.
fn still_there(kept: Tabs, env: &Env) -> Tabs {
    let shelves = [env.trash_folder(), env.recent_file()];
    let is_there = move |path: &Path| {
        path.is_dir() || inside::split(path).is_some() || shelves.iter().any(|shelf| shelf == path)
    };
    let is_there = Arc::new(is_there);
    let (say, hear) = mpsc::channel();
    let mut there: Vec<Option<KeptTab>> = Vec::new();
    for (at, tab) in kept.tabs.into_iter().enumerate() {
        there.push(Some(tab.clone()));
        let (say, is_there) = (say.clone(), Arc::clone(&is_there));
        std::thread::spawn(move || {
            let other = tab.other.filter(|other| is_there(other));
            let left = match is_there(&tab.path) {
                true => Some(KeptTab { right: tab.right && other.is_some(), other, ..tab }),
                false => other.map(KeptTab::on),
            };
            say.send((at, left))
        });
    }
    drop(say);
    let limit = Instant::now() + ANSWERS;
    while let Ok((at, left)) = hear.recv_timeout(limit.saturating_duration_since(Instant::now())) {
        there[at] = left;
    }
    let before = there.iter().take(kept.current).flatten().count();
    let tabs: Vec<KeptTab> = there.into_iter().flatten().collect();
    Tabs { current: before.min(tabs.len().saturating_sub(1)), tabs }
}

impl Files {
    pub(super) fn begin(&mut self, ui: &mut Ui<Self>, begin: Begin) {
        self.asked = matches!(begin, Begin::Asked(_));
        let kept = match begin {
            Begin::Tabs(kept) => kept,
            Begin::Asked(path) | Begin::On(path) => {
                let other = self.settings.split.then(|| path.clone());
                Tabs { tabs: vec![KeptTab { path, other, right: false }], current: 0 }
            }
        };
        for (at, tab) in kept.tabs.into_iter().enumerate() {
            let mut half = self.tab_on(ui, tab.path);
            half.right = tab.right;
            self.tabs.push(half);
            self.current = at;
            if let Some(other) = tab.other {
                self.add_half(ui, other);
            }
        }
        self.current = kept.current;
        self.load_shelves(ui);
    }

    /// Writes the tabs down where the next window is to begin with them. One opened for a folder
    /// leaves them as they were.
    pub(super) fn keep_tabs(&mut self) {
        if self.settings.start != Start::Last || self.asked {
            return;
        }
        let path = |tab: &super::Tab| tab.folder.path().to_owned();
        let tabs = self.tabs.iter().map(|tab| KeptTab {
            path: path(tab),
            other: tab.other.as_deref().map(path),
            right: tab.right && tab.other.is_some(),
        });
        let now = Tabs { tabs: tabs.collect(), current: self.current };
        if self.kept_tabs != now {
            self.kept_tabs = now.clone();
            self.saver.write(Write::Tabs(now));
        }
    }
}
