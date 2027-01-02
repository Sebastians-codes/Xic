//! Installed applications from `.desktop` files (freedesktop Desktop Entry
//! spec), and how to launch them.
//!
//! Scanned on every launcher open (a few ms) so new installs simply appear.
//! Search order: `$XDG_DATA_HOME/applications` then each
//! `$XDG_DATA_DIRS/applications`; the first file with a given desktop ID
//! wins, so a user copy overrides the system one. Entries that are hidden,
//! not for this desktop, or whose `TryExec` program is missing are skipped.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::services::defaults::{Places, Terminal};

/// One launchable application.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// Desktop ID, e.g. `org.gnome.Nautilus.desktop` (subdirs joined by `-`).
    pub id: String,
    pub name: String,
    pub generic: String,
    pub comment: String,
    pub keywords: String,
    pub icon: String,
    /// The program name from Exec (`firefox` for `/usr/bin/firefox %u`), so
    /// typing the command you know finds the app.
    pub exec_name: String,
    /// Launch argv (field codes expanded/removed).
    pub argv: Vec<String>,
    pub terminal: bool,
    /// Its own extra actions (`[Desktop Action …]`): a browser's "New
    /// Window", "New Private Window", a terminal's "New Window"…
    pub actions: Vec<(String, Vec<String>)>,
    /// `SingleMainWindow=true`: starting it again only brings it up.
    pub single: bool,
    /// What it says it opens (`MimeType`), and what it is (`Categories`).
    pub types: Vec<String>,
    pub categories: Vec<String>,
    /// What it opens only where the user chose it for that (`X-Xic-Opens`): what an
    /// entry lists as `MimeType` it is the default for wherever nothing was chosen.
    pub if_chosen: Vec<String>,
    /// `NoDisplay=true`: no menu has it, as it is there to open files.
    pub unlisted: bool,
    /// A terminal's: what stands before a command it is to run, if it says.
    pub runs_after: Option<String>,
    /// The same for the app id of its window.
    pub named_after: Option<String>,
    /// What its window goes by (`StartupWMClass`).
    pub window: String,
}

impl App {
    /// It goes by that name: its desktop id or the last part of it, its
    /// program or what it is called.
    pub fn is_called(&self, name: &str) -> bool {
        let id = self.id.trim_end_matches(".desktop");
        [id, id.rsplit('.').next().unwrap_or(id), &self.exec_name, &self.name].iter().any(|n| !n.is_empty() && n.eq_ignore_ascii_case(name))
    }

    /// What starts it, one that needs a terminal in that one.
    pub fn started_in(self, terminal: &Terminal) -> Vec<String> {
        if self.terminal { self.named(terminal).running(self.argv) } else { self.argv }
    }

    /// The terminal it is to run in. One whose windows go by a whole app id has it there too: a
    /// desktop may know by it what to do with them.
    pub fn named(&self, terminal: &Terminal) -> Terminal {
        let terminal = terminal.clone();
        if self.window.contains('.') { terminal.called(&self.window) } else { terminal }
    }
}

/// Data directories in lookup order.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut v = vec![std::env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))];
    let sys = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty());
    for d in sys.as_deref().unwrap_or("/usr/local/share:/usr/share").split(':') {
        if !d.is_empty() {
            v.push(PathBuf::from(d));
        }
    }
    v
}

/// The desktop's names in lower case, the most telling first.
pub fn desktops() -> Vec<String> {
    let names = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    names.split(':').filter(|s| !s.is_empty()).map(str::to_lowercase).collect()
}

/// Every visible application, sorted by name.
pub fn scan() -> Vec<App> {
    let mut apps = scan_in(&data_dirs(), &desktops());
    apps.retain(|a| !a.unlisted);
    apps
}

/// Those in these data directories, for that desktop, the unlisted ones too.
pub fn scan_in(dirs: &[PathBuf], desktops: &[String]) -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let base = dir.join("applications");
        let mut files = Vec::new();
        collect(&base, &mut files);
        files.sort();
        for path in files {
            let Ok(rel) = path.strip_prefix(&base) else { continue };
            let id = rel.to_string_lossy().replace('/', "-");
            // First occurrence wins, even if it hides the app (an override).
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if let Some(app) = parse(&id, &text, desktops) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "desktop") {
            out.push(p);
        }
    }
}

/// Undo the spec's string escapes (`\s \n \t \r \\`).
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// Parse one desktop file; `None` if it isn't an app for this desktop.
pub fn parse(id: &str, text: &str, desktops: &[String]) -> Option<App> {
    let mut in_main = false;
    let mut get = std::collections::HashMap::new();
    // [Desktop Action id] groups: id -> (Name, Exec).
    let mut acts: std::collections::HashMap<String, (String, String)> = Default::default();
    let mut in_action: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            in_action = line.strip_prefix("[Desktop Action ").and_then(|r| r.strip_suffix(']')).map(String::from);
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(a) = &in_action {
            if let Some((k, v)) = line.split_once('=') {
                let e = acts.entry(a.clone()).or_default();
                match k.trim() {
                    "Name" if e.0.is_empty() => e.0 = unescape(v.trim()),
                    "Exec" if e.1.is_empty() => e.1 = unescape(v.trim()),
                    _ => {}
                }
            }
            continue;
        }
        if !in_main {
            continue;
        }
        // Unlocalized keys only (`Name[sv]` etc. are skipped).
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if !k.contains('[') {
                get.entry(k.to_string()).or_insert_with(|| unescape(v.trim()));
            }
        }
    }
    let val = |k: &str| get.get(k).cloned().unwrap_or_default();
    let yes = |k: &str| val(k).eq_ignore_ascii_case("true");
    if val("Type") != "Application" || yes("Hidden") {
        return None;
    }
    let list = |k: &str| -> Vec<String> {
        val(k).split(';').filter(|s| !s.is_empty()).map(|s| s.to_lowercase()).collect()
    };
    let only = list("OnlyShowIn");
    if !only.is_empty() && !only.iter().any(|d| desktops.contains(d)) {
        return None;
    }
    if list("NotShowIn").iter().any(|d| desktops.contains(d)) {
        return None;
    }
    let try_exec = val("TryExec");
    if !try_exec.is_empty() && which(&try_exec).is_none() {
        return None;
    }
    let name = val("Name");
    let exec = val("Exec");
    if name.is_empty() || exec.is_empty() {
        return None;
    }
    let icon = val("Icon");
    let argv = expand_exec(&split_exec(&exec)?, &name, &icon);
    let exec_name = argv.first().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
    // In the order `Actions=` lists them.
    let actions = list_raw(&val("Actions"))
        .into_iter()
        .filter_map(|id| {
            let (n, e) = acts.get(&id)?;
            if n.is_empty() || e.is_empty() {
                return None;
            }
            Some((n.clone(), expand_exec(&split_exec(e)?, &name, &icon)))
        })
        .collect();
    Some(App {
        id: id.to_string(),
        generic: val("GenericName"),
        comment: val("Comment"),
        keywords: val("Keywords").replace(';', " ").trim().to_string(),
        icon,
        exec_name,
        argv,
        terminal: yes("Terminal"),
        single: yes("SingleMainWindow"),
        unlisted: yes("NoDisplay"),
        types: list_raw(&val("MimeType")),
        categories: list_raw(&val("Categories")),
        if_chosen: list_raw(&val("X-Xic-Opens")),
        runs_after: ["X-TerminalArgExec", "TerminalArgExec"].iter().find_map(|k| get.get(*k).cloned()),
        named_after: ["X-TerminalArgAppId", "TerminalArgAppId"].iter().find_map(|k| get.get(*k).cloned()).filter(|v| !v.is_empty()),
        window: val("StartupWMClass"),
        actions,
        name,
    })
}

fn list_raw(v: &str) -> Vec<String> {
    v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Split an Exec value into arguments: whitespace separates, double quotes
/// group, and inside quotes `\"` `` \` `` `\$` `\\` are escapes. `None` for
/// unbalanced quotes.
pub fn split_exec(exec: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quoted = false;
    let mut it = exec.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                have = true;
            }
            '\\' if quoted => match it.next() {
                Some(e @ ('"' | '`' | '$' | '\\')) => cur.push(e),
                Some(o) => {
                    cur.push('\\');
                    cur.push(o);
                }
                None => return None,
            },
            c if c.is_whitespace() && !quoted => {
                if have || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            c => cur.push(c),
        }
    }
    if quoted {
        return None;
    }
    if have || !cur.is_empty() {
        args.push(cur);
    }
    Some(args)
}

/// Expand field codes for a launch with no files/URLs: `%f %F %u %U` (and
/// the deprecated `%d %D %n %N %v %m`) vanish, `%i` becomes `--icon ICON`,
/// `%c` the name, `%%` a literal `%`.
pub fn expand_exec(args: &[String], name: &str, icon: &str) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" | "%k" => continue,
            "%i" => {
                if !icon.is_empty() {
                    out.push("--icon".into());
                    out.push(icon.into());
                }
                continue;
            }
            _ => {}
        }
        let mut s = String::new();
        let mut it = a.chars();
        while let Some(c) = it.next() {
            if c != '%' {
                s.push(c);
                continue;
            }
            match it.next() {
                Some('%') => s.push('%'),
                Some('c') => s.push_str(name),
                _ => {} // other codes inside a word: dropped
            }
        }
        out.push(s);
    }
    out
}

/// Find `prog` on `$PATH` (or as a path).
pub fn which(prog: &str) -> Option<PathBuf> {
    if prog.contains('/') {
        return Path::new(prog).is_file().then(|| PathBuf::from(prog));
    }
    std::env::var_os("PATH")?
        .to_str()?
        .split(':')
        .map(|d| Path::new(d).join(prog))
        .find(|p| p.is_file())
}

/// The terminal that programs are started in. One that is not there is better
/// than none: whoever starts it says so.
pub fn terminal(apps: &[App]) -> Terminal {
    Places::here().terminal(apps).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FF: &str = "[Desktop Entry]\nType=Application\nName=Firefox\nName[sv]=Eldräv\nGenericName=Web Browser\nComment=Browse the Web\nKeywords=web;internet;\nIcon=firefox\nExec=/usr/lib/firefox/firefox %u\n\n[Desktop Action new-window]\nName=New Window\nExec=firefox --new-window\n";

    #[test]
    fn parses_main_group_only_and_unlocalized() {
        let a = parse("firefox.desktop", FF, &[]).unwrap();
        assert_eq!(a.name, "Firefox", "Name[sv] is not used");
        assert_eq!(a.generic, "Web Browser");
        assert_eq!(a.keywords, "web internet");
        assert_eq!(a.argv, vec!["/usr/lib/firefox/firefox"], "%u dropped, action group ignored");
        assert!(a.actions.is_empty(), "not listed in Actions=: not offered");
        let with = FF.replace("Exec=/usr/lib/firefox/firefox %u\n", "Exec=/usr/lib/firefox/firefox %u\nActions=new-window;\n");
        let b = parse("firefox.desktop", &with, &[]).unwrap();
        assert_eq!(b.actions, vec![("New Window".to_string(), vec!["firefox".to_string(), "--new-window".to_string()])]);
        assert_eq!(a.exec_name, "firefox");
    }

    #[test]
    fn visibility_rules() {
        let hidden = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n";
        assert!(parse("x.desktop", hidden, &[]).unwrap().unlisted);
        assert!(parse("x.desktop", &hidden.replace("NoDisplay", "Hidden"), &[]).is_none());
        let only_kde = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nOnlyShowIn=KDE;\n";
        assert!(parse("x.desktop", only_kde, &["niri".into(), "gnome".into()]).is_none());
        let not_gnome = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNotShowIn=GNOME;\n";
        assert!(parse("x.desktop", not_gnome, &["niri".into(), "gnome".into()]).is_none());
        let link = "[Desktop Entry]\nType=Link\nName=X\nURL=https://x\n";
        assert!(parse("x.desktop", link, &[]).is_none());
        let missing = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nTryExec=xiq-test-not-installed\n";
        assert!(parse("x.desktop", missing, &[]).is_none());
    }

    #[test]
    fn exec_quoting_and_field_codes() {
        let argv = split_exec(r#"sh -c "echo \"hi\" \$HOME" %F"#).unwrap();
        assert_eq!(argv, vec!["sh", "-c", r#"echo "hi" $HOME"#, "%F"]);
        assert_eq!(expand_exec(&argv, "N", "i"), vec!["sh", "-c", r#"echo "hi" $HOME"#]);
        let argv = split_exec("app %i --title=%c 100%% \"\"").unwrap();
        assert_eq!(expand_exec(&argv, "My App", "icon"), vec!["app", "--icon", "icon", "--title=My App", "100%", ""]);
        assert!(split_exec("unbalanced \"quote").is_none());
    }

    #[test]
    fn unescapes_values() {
        assert_eq!(unescape(r"a\sb\\c"), r"a b\c");
    }

    #[test]
    fn scans_this_system() {
        // Smoke test against the real machine: apps exist and parse.
        let apps = scan();
        assert!(apps.iter().all(|a| !a.name.is_empty() && !a.argv.is_empty() && !a.unlisted));
        let ids: HashSet<_> = apps.iter().map(|a| &a.id).collect();
        assert_eq!(ids.len(), apps.len(), "desktop IDs are unique");
    }
}
