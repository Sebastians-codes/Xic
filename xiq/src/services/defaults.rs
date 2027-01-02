//! Default applications: which one opens links, folders, pictures and the
//! like, and which terminal the programs that need one run in.
//!
//! Nothing of it is xiq's own. The terminal is the first of those in
//! `xdg-terminals.list`, which `xdg-terminal-exec` and through it every GTK app
//! goes by, and the others are in `mimeapps.list`, as `xdg-open`, `gio` and the
//! file managers read them. What else the user has in those files stays.
//!
//! Every folder looked in comes from a [`Places`], so a test has its own.

use std::path::{Path, PathBuf};

use crate::launcher::desktop::{self, App};

/// Something that has a default application.
pub struct Kind {
    pub name: &'static str,
    pub says: &'static str,
    /// More words it is found by.
    pub words: &'static str,
    /// What it opens; whoever opens the first of them can be chosen. None for
    /// the terminal.
    types: &'static [&'static str],
    /// Can be chosen by its category instead, for those that say nothing of what
    /// they open so as not to become the default by themselves.
    category: &'static str,
}

const fn kind(name: &'static str, says: &'static str, words: &'static str, types: &'static [&'static str]) -> Kind {
    Kind { name, says, words, types, category: "" }
}

pub const KINDS: [Kind; 9] = [
    kind("Terminal", "what programs without a window of their own run in", "console shell tui command line hyq ghostty foot", &[]),
    kind("Web browser", "opens links", "internet http url", &["x-scheme-handler/http", "x-scheme-handler/https", "text/html", "application/xhtml+xml"]),
    kind("Email", "opens addresses that are pressed", "mail mailto", &["x-scheme-handler/mailto"]),
    Kind { category: "FileManager", ..kind("File manager", "opens folders", "files directory", &["inode/directory"]) },
    kind("Text editor", "opens plain text", "notes code", &["text/plain"]),
    kind(
        "Pictures",
        "",
        "images photos viewer png jpeg",
        &["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif", "image/heif", "image/jxl", "image/bmp", "image/tiff", "image/svg+xml"],
    ),
    kind(
        "Videos",
        "",
        "movies film player mp4 mkv",
        &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/mpeg", "video/ogg"],
    ),
    kind(
        "Music",
        "",
        "audio sound songs player mp3 flac",
        &["audio/mpeg", "audio/flac", "audio/mp4", "audio/aac", "audio/ogg", "audio/x-vorbis+ogg", "audio/x-opus+ogg", "audio/x-wav"],
    ),
    kind("PDF documents", "", "reader papers books", &["application/pdf"]),
];

/// The terminals taken first where none was chosen.
const FIRST: [&str; 3] = ["hyq", "ghostty", "foot"];
const DEFAULTS: &str = "Default Applications";
const LIST: &str = "mimeapps.list";
const TERMINALS: &str = "xdg-terminals.list";

/// The folders that say it, the most telling first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// Settings: the user's folder, then the system's.
    pub config: Vec<PathBuf>,
    /// The same for data.
    pub data: Vec<PathBuf>,
    /// The desktop's names in lower case: each may have a file of its own.
    pub desktops: Vec<String>,
    /// What `$TERMINAL` says.
    pub terminal: Option<String>,
}

/// A terminal, and how it is told what to run.
#[derive(Clone, Debug, PartialEq)]
pub struct Terminal {
    pub argv: Vec<String>,
    /// What comes before the command; empty for nothing.
    before: String,
    /// What comes before the app id its window is to have, if it takes one: with a `=` at its
    /// end in one word with it.
    named: Option<String>,
}

/// One that can be chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    /// Tells it from others.
    pub says: String,
}

/// What a kind has for its default, and what it can have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// What it is called; none where nothing opens these.
    pub now: Option<String>,
    pub choices: Vec<Choice>,
    /// Which of them it is.
    pub on: Option<usize>,
}

impl Terminal {
    fn of(app: &App) -> Self {
        // (Those whose entries do not say.)
        let usual = match app.exec_name.as_str() {
            "gnome-terminal" | "ptyxis" | "kgx" => "--",
            "xfce4-terminal" | "mate-terminal" | "terminator" => "-x",
            _ => "-e",
        };
        let names = match app.exec_name.as_str() {
            "foot" | "footclient" => Some("--app-id="),
            "alacritty" | "kitty" => Some("--class"),
            _ => None,
        };
        let named = app.named_after.clone().or_else(|| names.map(String::from));
        Self { argv: app.argv.clone(), before: app.runs_after.clone().unwrap_or_else(|| usual.into()), named }
    }

    fn named(program: &str) -> Self {
        Self { argv: vec![program.into()], before: "-e".into(), named: None }
    }

    /// The same with windows of that app id, where it can.
    pub fn called(mut self, id: &str) -> Self {
        match self.named.as_deref() {
            Some(before) if before.ends_with('=') => self.argv.push(format!("{before}{id}")),
            Some(before) => self.argv.extend([before.into(), id.into()]),
            None => {}
        }
        self
    }

    /// What starts `argv` in a window of it.
    pub fn running(&self, argv: Vec<String>) -> Vec<String> {
        let before = Some(self.before.clone()).filter(|b| !b.is_empty());
        self.argv.iter().cloned().chain(before).chain(argv).collect()
    }
}

impl Default for Terminal {
    fn default() -> Self {
        Self::named("foot")
    }
}

/// It can open these, whether or not it says so to every desktop.
fn can_open(app: &App, kind: &str) -> bool {
    app.types.iter().chain(&app.if_chosen).any(|t| t == kind)
}

/// It is installed: an entry can be left of what is not.
fn runs(app: &App) -> bool {
    app.argv.first().is_some_and(|program| desktop::which(program).is_some())
}

/// It opens a window to type in, by itself.
fn is_terminal(app: &App) -> bool {
    let needs_another = app.exec_name == "footclient" || app.argv.iter().any(|a| a == "--server");
    app.categories.iter().any(|c| c == "TerminalEmulator") && !app.terminal && !app.unlisted && !needs_another && runs(app)
}

/// The ids under a type in that group of a `mimeapps.list` or `mimeinfo.cache`.
fn under<'a>(text: &'a str, group: &str, kind: &str) -> Vec<&'a str> {
    let mut within = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            within = name == group;
        } else if let Some((_, ids)) = line.split_once('=').filter(|(k, _)| within && k.trim() == kind) {
            return ids.split(';').map(str::trim).filter(|id| !id.is_empty()).collect();
        }
    }
    Vec::new()
}

/// `text` with `id` the default for that type, and all else as it was.
fn with_default(text: &str, kind: &str, id: &str) -> String {
    let new = format!("{kind}={id}");
    let (mut lines, mut within, mut done, mut end) = (Vec::new(), false, false, None);
    for line in text.lines() {
        let bare = line.trim();
        if bare.starts_with('[') {
            within = bare.strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(DEFAULTS);
        } else if within && line.split_once('=').is_some_and(|(k, _)| k.trim() == kind) {
            if !std::mem::replace(&mut done, true) {
                lines.push(new.as_str());
            }
            continue;
        }
        lines.push(line);
        if within && !bare.is_empty() {
            end = Some(lines.len());
        }
    }
    let heading = format!("[{DEFAULTS}]");
    match end {
        _ if done => {}
        Some(end) => lines.insert(end, &new),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push("");
            }
            lines.extend([heading.as_str(), new.as_str()]);
        }
    }
    lines.join("\n") + "\n"
}

/// The entry a line of `xdg-terminals.list` names. (It can also take one out,
/// `-id`, and ask for one of its actions, `id:action`.)
fn entry(line: &str) -> Option<String> {
    let id = line.trim().split(':').next().unwrap_or_default();
    let id = id.strip_prefix('+').unwrap_or(id);
    let other = id.is_empty() || id.starts_with(['#', '-', '/']);
    (!other).then(|| if id.ends_with(".desktop") { id.into() } else { format!("{id}.desktop") })
}

/// `text` with that terminal before the others.
fn with_first(text: &str, id: &str) -> String {
    let mut lines: Vec<&str> = text.lines().filter(|l| entry(l).as_deref() != Some(id)).collect();
    let at = lines.iter().position(|l| entry(l).is_some()).unwrap_or(lines.len());
    lines.insert(at, id);
    lines.join("\n") + "\n"
}

/// What is in it; nothing where there is none.
fn read(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|why| format!("{}: {why}", path.display())),
    }
}

/// Whole or not at all: beside it first, then into its place. A link stays one.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut beside = path.clone().into_os_string();
    beside.push(".new");
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&beside, text))
        .and_then(|()| std::fs::metadata(&path).map_or(Ok(()), |was| std::fs::set_permissions(&beside, was.permissions())))
        .and_then(|()| std::fs::rename(&beside, &path));
    written.map_err(|why| format!("{}: {why}", path.display()))
}

impl Places {
    /// The user's. None in tests: what they choose is nobody's.
    pub fn here() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let home = PathBuf::from(set("HOME").unwrap_or_default());
        let own = set("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
        let all = set("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
        Self {
            config: std::iter::once(own).chain(all.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)).collect(),
            data: desktop::data_dirs(),
            desktops: desktop::desktops(),
            terminal: set("TERMINAL"),
        }
    }

    /// The names a file goes by: each desktop's own, then everybody's.
    fn names<'a>(&'a self, file: &'a str) -> impl Iterator<Item = String> + 'a {
        self.desktops.iter().map(move |d| format!("{d}-{file}")).chain([file.to_string()])
    }

    /// The terminal to start: the first that is installed of those chosen, else
    /// the one `$TERMINAL` says, else one that is there.
    pub fn terminal(&self, apps: &[App]) -> Option<Terminal> {
        let files = self.config.iter().flat_map(|dir| self.names(TERMINALS).map(|name| dir.join(name)));
        for text in files.filter_map(|path| std::fs::read_to_string(path).ok()) {
            let mut listed = text.lines().filter_map(entry).filter_map(|id| apps.iter().find(|a| a.id == id));
            if let Some(app) = listed.find(|a| runs(a)) {
                return Some(Terminal::of(app));
            }
        }
        let called = |name: &str| apps.iter().find(|a| a.exec_name == name && is_terminal(a));
        if let Some(asked) = &self.terminal {
            if let Some(app) = called(asked.rsplit('/').next().unwrap_or(asked)) {
                return Some(Terminal::of(app));
            }
            if desktop::which(asked).is_some() {
                return Some(Terminal::named(asked));
            }
        }
        let app = FIRST.iter().find_map(|name| called(name)).or_else(|| apps.iter().find(|a| is_terminal(a)));
        app.map(Terminal::of)
    }

    /// What each of [`KINDS`] has and can have.
    pub fn rows(&self, apps: &[App]) -> Vec<Row> {
        let folders = self.data.iter().map(|d| d.join("applications"));
        let read = |path: PathBuf| std::fs::read_to_string(path).ok();
        let chosen: Vec<String> = self.config.iter().cloned().chain(folders.clone()).flat_map(|dir| self.names(LIST).map(move |name| dir.join(name))).filter_map(read).collect();
        let caches: Vec<String> = folders.clone().map(|dir| dir.join("mimeinfo.cache")).filter_map(read).collect();
        // (One can be there that is for another desktop.)
        let there = |id: &&str| apps.iter().any(|a| a.id == *id) || folders.clone().any(|dir| dir.join(id).is_file());
        let opens = |kind: &str| -> Option<String> {
            let first = |texts: &[String], group: &str| texts.iter().flat_map(|t| under(t, group, kind)).filter(there).map(String::from).next();
            let removed: Vec<&str> = chosen.iter().flat_map(|t| under(t, "Removed Associations", kind)).collect();
            let by_itself = || caches.iter().flat_map(|t| under(t, "MIME Cache", kind)).filter(there).find(|id| !removed.contains(id)).map(String::from);
            first(&chosen, DEFAULTS).or_else(|| first(&chosen, "Added Associations")).or_else(by_itself)
        };
        let row = |kind: &Kind| {
            let can = |a: &&App| match kind.types.first() {
                None => is_terminal(a),
                Some(_) if !kind.category.is_empty() => a.categories.iter().any(|c| c == kind.category),
                Some(first) => can_open(a, first),
            };
            let able: Vec<&App> = apps.iter().filter(can).collect();
            let now = match kind.types.first() {
                None => self.terminal(apps).map(|t| apps.iter().find(|a| a.argv == t.argv).map_or(t.argv[0].clone(), |a| a.id.clone())),
                Some(first) => opens(first),
            };
            let called = |id: &str| apps.iter().find(|a| a.id == id).map_or(id.trim_end_matches(".desktop").to_string(), |a| a.name.clone());
            let choice = |a: &&App| {
                let twice = able.iter().filter(|b| b.name == a.name).count() > 1;
                Choice { id: a.id.clone(), name: a.name.clone(), says: if twice { a.id.trim_end_matches(".desktop").into() } else { a.generic.clone() } }
            };
            Row { on: able.iter().position(|a| Some(&a.id) == now.as_ref()), now: now.as_deref().map(called), choices: able.iter().map(choice).collect() }
        };
        KINDS.iter().map(row).collect()
    }

    /// Makes `app` the default for that one of [`KINDS`], in the user's files.
    pub fn choose(&self, kind: usize, app: &App) -> Result<(), String> {
        let (Some(kind), Some(own)) = (KINDS.get(kind), self.config.first()) else { return Err("there is nowhere to keep it".into()) };
        let usual = |file: &str| own.join(file);
        if kind.types.is_empty() {
            // (Where the desktop has a list of its own, that is the one read.)
            let path = self.names(TERMINALS).map(|name| own.join(name)).find(|p| p.is_file()).unwrap_or_else(|| usual(TERMINALS));
            return write(&path, &with_first(&read(&path)?, &app.id));
        }
        let its: Vec<&str> = kind.types.iter().copied().filter(|t| can_open(app, t)).collect();
        let types = if its.is_empty() { kind.types.to_vec() } else { its };
        for path in self.names(LIST).map(|name| own.join(name)) {
            let was = read(&path)?;
            // The desktop's own file goes before everybody's: what it says is
            // changed there too.
            let everybodys = path == usual(LIST);
            let to = types.iter().filter(|t| everybodys || !under(&was, DEFAULTS, t).is_empty());
            let text = to.fold(was.clone(), |text, t| with_default(&text, t, &app.id));
            if text != was {
                write(&path, &text)?;
            }
        }
        Ok(())
    }
}

/// A command as it is found beside this program, where `make install` puts it,
/// which need not be on the PATH a session has.
fn beside(command: &[String], folder: Option<&Path>) -> Vec<String> {
    let mut argv = command.to_vec();
    if let (Some(name), Some(folder)) = (argv.first_mut(), folder) {
        let ours = folder.join(&*name);
        if !name.contains('/') && ours.is_file() {
            *name = ours.to_string_lossy().into_owned();
        }
    }
    argv
}

/// `xiq terminal`: this process becomes the terminal that was chosen, with
/// `command` in it if there is one. `--app-id ID` before that is what its window
/// is to be known by.
pub fn open_terminal(command: &[String]) -> i32 {
    use std::os::unix::process::CommandExt;
    let (id, command) = match command {
        [option, id, rest @ ..] if option == "--app-id" => (Some(id), rest),
        _ => (None, command),
    };
    let Some(terminal) = Places::here().terminal(&desktop::scan()) else {
        eprintln!("xiq: no terminal is installed");
        return 1;
    };
    // A ghostty that hands the window to one that runs already may hand it to
    // the desktop around a nested xic.
    let alone = |a: &String| if a.starts_with("--gtk-single-instance=") { "--gtk-single-instance=false".into() } else { a.clone() };
    let terminal = Terminal { argv: terminal.argv.iter().map(alone).collect(), ..terminal };
    let terminal = match id {
        Some(id) => terminal.called(id),
        None => terminal,
    };
    let here = std::env::current_exe().ok();
    let command = beside(command, here.as_deref().and_then(Path::parent));
    let argv = if command.is_empty() { terminal.argv.clone() } else { terminal.running(command) };
    let why = std::process::Command::new(&argv[0]).args(&argv[1..]).env("TERMINAL", &argv[0]).exec();
    eprintln!("xiq: {}: {why}", argv[0]);
    1
}

#[cfg(test)]
pub(crate) mod tests;
