//! Programs that open files: desktop entries and the `mimeapps.list` files.

use super::mime::MimeDb;
use super::run::Cmd;
use super::{Dirs, lock, read_or_empty, replace, terminal};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// One program, as its desktop entry tells it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// `org.gnome.TextEditor.desktop`.
    pub id: String,
    pub name: String,
    pub comment: String,
    pub icon: String,
    /// The command's words, field codes still in them.
    pub exec: Vec<String>,
    pub mimes: Vec<String>,
    /// It runs in a terminal.
    pub terminal: bool,
    pub cwd: Option<PathBuf>,
    /// Not to be listed by itself, though it may open what it declares.
    pub no_display: bool,
    pub file: PathBuf,
}

/// What is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Path(PathBuf),
    Uri(String),
}

impl Target {
    fn argument(&self) -> OsString {
        match self {
            Target::Path(p) => p.into(),
            Target::Uri(u) => u.into(),
        }
    }
}

#[derive(Debug, Default)]
struct Associations {
    defaults: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
}

/// The installed programs and which of them the user likes for what.
#[derive(Debug, Default)]
pub struct Apps {
    apps: HashMap<String, App>,
    /// The `mimeapps.list` files' words, the file that counts most first.
    lists: Vec<HashMap<String, Associations>>,
}

impl Apps {
    pub fn load(dirs: &Dirs) -> Apps {
        let mut found: HashMap<String, Option<App>> = HashMap::new();
        for data in dirs.all_data() {
            let root = data.join("applications");
            let mut folders = vec![root.clone()];
            while let Some(folder) = folders.pop() {
                for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        folders.push(path);
                        continue;
                    }
                    let Some(id) = path
                        .strip_prefix(&root)
                        .ok()
                        .and_then(Path::to_str)
                        .filter(|p| p.ends_with(".desktop"))
                        .map(|p| p.replace('/', "-"))
                    else {
                        continue;
                    };
                    found.entry(id.clone()).or_insert_with(|| {
                        let text = std::fs::read_to_string(&path).ok()?;
                        parse(dirs, id, path.clone(), &text)
                    });
                }
            }
        }
        let apps = found.into_iter().filter_map(|(id, app)| Some((id, app?))).collect();
        let lists = list_files(dirs)
            .into_iter()
            .filter_map(|f| std::fs::read_to_string(f).ok())
            .map(|text| parse_list(&text))
            .collect();
        Apps { apps, lists }
    }

    pub fn get(&self, id: &str) -> Option<&App> {
        self.apps.get(id)
    }

    /// Every program to offer under "other", by name.
    pub fn all(&self) -> Vec<&App> {
        let mut all: Vec<&App> = self.apps.values().filter(|a| !a.no_display).collect();
        all.sort_by_key(|a| (a.name.to_lowercase(), &a.id));
        all
    }

    /// The programs for a type, the one to open it with first: for the type itself
    /// the user's default, then what they added, then what says it can; then the
    /// same for what the type is a kind of.
    pub fn for_mime(&self, db: &MimeDb, mime: &str) -> Vec<&App> {
        let mut out: Vec<&App> = Vec::new();
        for mime in db.lineage(mime) {
            let words = || self.lists.iter().filter_map(|l| l.get(&mime));
            let mut removed: Vec<&str> = Vec::new();
            let mut ids: Vec<&str> =
                words().flat_map(|a| &a.defaults).map(String::as_str).collect();
            for a in words() {
                // a file removes what it and the files after it add, not what one
                // before it added
                removed.extend(a.removed.iter().map(String::as_str));
                ids.extend(a.added.iter().map(String::as_str).filter(|id| !removed.contains(id)));
            }
            let mut declared: Vec<&App> = self
                .apps
                .values()
                .filter(|a| a.mimes.iter().any(|m| db.unalias(m) == mime))
                .filter(|a| !removed.contains(&a.id.as_str()))
                .collect();
            declared.sort_by_key(|a| (a.no_display, a.name.to_lowercase(), &a.id));
            for app in ids.into_iter().filter_map(|id| self.apps.get(id)).chain(declared) {
                if !out.iter().any(|a| a.id == app.id) {
                    out.push(app);
                }
            }
        }
        out
    }
}

/// The `mimeapps.list` files, the one that counts most first.
fn list_files(dirs: &Dirs) -> Vec<PathBuf> {
    let folders = std::iter::once(dirs.config_home.clone())
        .chain(dirs.config_dirs.iter().cloned())
        .chain(dirs.all_data().map(|d| d.join("applications")));
    folders
        .flat_map(|folder| {
            dirs.desktops
                .iter()
                .map(|d| format!("{d}-mimeapps.list"))
                .chain(["mimeapps.list".into()])
                .map(move |name| folder.join(name))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn parse_list(text: &str) -> HashMap<String, Associations> {
    let mut out: HashMap<String, Associations> = HashMap::new();
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        let Some((mime, ids)) = line.split_once('=') else {
            continue;
        };
        let ids = ids.split(';').map(str::trim).filter(|i| !i.is_empty()).map(String::from);
        let entry = out.entry(mime.trim().into()).or_default();
        match section {
            "[Default Applications]" => entry.defaults.extend(ids),
            "[Added Associations]" => entry.added.extend(ids),
            "[Removed Associations]" => entry.removed.extend(ids),
            _ => {}
        }
    }
    out
}

/// Makes `id` the user's program for `mime`: writes `mimeapps.list` in their settings
/// folder, every other line kept. Only for the user's own wish.
pub fn set_default(dirs: &Dirs, mime: &str, id: &str) -> io::Result<()> {
    // a desktop's own list counts before the plain one: the one that has a say
    // about this type is the one to change
    let own =
        dirs.desktops.iter().map(|d| dirs.config_home.join(format!("{d}-mimeapps.list"))).find(
            |f| {
                std::fs::read_to_string(f)
                    .is_ok_and(|t| parse_list(&t).get(mime).is_some_and(|a| !a.defaults.is_empty()))
            },
        );
    let file = own.unwrap_or_else(|| dirs.config_home.join("mimeapps.list"));
    let _held = lock(&file)?;
    let text = String::from_utf8(read_or_empty(&file)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    replace(&file, with_default(&text, mime, id).as_bytes())
}

fn with_default(text: &str, mime: &str, id: &str) -> String {
    const HEADER: &str = "[Default Applications]";
    let new = format!("{mime}={id}");
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let Some(header) = lines.iter().position(|l| l.trim() == HEADER) else {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend([HEADER.into(), new]);
        return lines.join("\n") + "\n";
    };
    let end = lines[header + 1..]
        .iter()
        .position(|l| l.trim().starts_with('['))
        .map_or(lines.len(), |i| header + 1 + i);
    let is_it = |l: &String| l.split_once('=').is_some_and(|(k, _)| k.trim() == mime);
    match (header + 1..end).find(|&i| is_it(&lines[i])) {
        Some(at) => lines[at] = new,
        None => {
            let after =
                (header..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(header);
            lines.insert(after + 1, new);
        }
    }
    lines.join("\n") + "\n"
}

fn parse(dirs: &Dirs, id: String, file: PathBuf, text: &str) -> Option<App> {
    let mut keys: HashMap<&str, &str> = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside && let Some((k, v)) = line.split_once('=') {
            keys.entry(k.trim_end()).or_insert(v.trim_start());
        }
    }
    let language = dirs.locale.split('_').next().unwrap_or("");
    let text_of = |key: &str| {
        [&dirs.locale, language]
            .iter()
            .filter(|l| !l.is_empty())
            .find_map(|l| keys.get(format!("{key}[{l}]").as_str()))
            .or_else(|| keys.get(key))
            .map(|v| unescape(v))
            .unwrap_or_default()
    };
    let list = |key: &str| -> Vec<String> {
        keys.get(key)
            .map(|v| v.split(';').filter(|s| !s.is_empty()).map(unescape).collect())
            .unwrap_or_default()
    };
    let yes = |key: &str| keys.get(key) == Some(&"true");
    let ours = |names: Vec<String>| names.iter().any(|n| dirs.desktops.contains(&n.to_lowercase()));
    if keys.get("Type") != Some(&"Application") || yes("Hidden") {
        return None;
    }
    if let Some(t) = keys.get("TryExec") {
        dirs.which(unescape(t))?;
    }
    let exec = words(&unescape(keys.get("Exec")?));
    // the program itself can't be a field code
    if exec.first().is_none_or(|w| w.starts_with('%')) {
        return None;
    }
    let shown_elsewhere =
        (keys.contains_key("OnlyShowIn") && !ours(list("OnlyShowIn"))) || ours(list("NotShowIn"));
    Some(App {
        name: text_of("Name"),
        comment: text_of("Comment"),
        icon: text_of("Icon"),
        mimes: list("MimeType"),
        terminal: yes("Terminal"),
        cwd: keys.get("Path").map(|p| PathBuf::from(unescape(p))),
        no_display: yes("NoDisplay") || shown_elsewhere,
        exec,
        id,
        file,
    })
}

/// The entry in `file`, if it is one that starts a program.
pub fn read(dirs: &Dirs, file: &Path) -> Option<App> {
    let mut text = String::new();
    // an entry is small: what is not is none
    File::open(file).ok()?.take(1 << 20).read_to_string(&mut text).ok()?;
    let id = file.file_name()?.to_string_lossy().into_owned();
    parse(dirs, id, file.to_owned(), &text)
}

/// A desktop entry's `\s`, `\n`, `\t`, `\r` and `\\`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// An `Exec` value cut into words: spaces part them, double quotes hold them.
fn words(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().extend(chars.next()),
            c if c.is_whitespace() && !quoted => out.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

/// The commands that open `targets` with `app`: one for them all where the program
/// takes many, else one each. A program for the terminal gets one; `None` when none
/// is installed.
pub fn commands(dirs: &Dirs, app: &App, targets: &[Target]) -> Option<Vec<Cmd>> {
    let takes = |codes: [char; 2]| app.exec.iter().any(|w| has_code(w, codes));
    let one_each = takes(['f', 'u']) && !takes(['F', 'U']) && targets.len() > 1;
    let groups: Vec<&[Target]> = if one_each { targets.chunks(1).collect() } else { vec![targets] };
    groups
        .into_iter()
        .map(|targets| {
            let mut argv = arguments(app, targets);
            if argv.is_empty() {
                return None;
            }
            let program = PathBuf::from(argv.remove(0));
            let cwd = app.cwd.clone().or_else(|| match targets.first() {
                Some(Target::Path(p)) => p.parent().map(Path::to_path_buf),
                _ => None,
            });
            let cmd = Cmd { program, args: argv, cwd };
            if app.terminal { terminal::run_in(dirs, cmd) } else { Some(cmd) }
        })
        .collect()
}

/// Whether a word holds one of the field codes, `%%` being none.
fn has_code(word: &str, codes: [char; 2]) -> bool {
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        if c == '%' && chars.next().is_some_and(|c| codes.contains(&c)) {
            return true;
        }
    }
    false
}

fn arguments(app: &App, targets: &[Target]) -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();
    let mut placed = false;
    for word in &app.exec {
        match word.as_str() {
            "%f" | "%u" | "%F" | "%U" => {
                out.extend(targets.iter().map(Target::argument));
                placed = true;
            }
            "%i" if !app.icon.is_empty() => out.extend(["--icon".into(), (&app.icon).into()]),
            "%i" => {}
            _ => {
                let mut text = OsString::new();
                let mut rest = word.as_str();
                while let Some(at) = rest.find('%') {
                    text.push(&rest[..at]);
                    let code = rest[at + 1..].chars().next();
                    match code {
                        Some('%') => text.push("%"),
                        Some('c') => text.push(&app.name),
                        Some('k') => text.push(&app.file),
                        Some('f' | 'u') => {
                            if let Some(t) = targets.first() {
                                text.push(t.argument());
                            }
                            placed = true;
                        }
                        _ => {}
                    }
                    rest = &rest[at + 1 + code.map_or(0, char::len_utf8)..];
                }
                text.push(rest);
                // a word that was only a code with nothing to give is no argument
                if !text.is_empty() || !word.starts_with('%') {
                    out.push(text);
                }
            }
        }
    }
    if !placed {
        out.extend(targets.iter().map(Target::argument));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    fn entry(f: &Folder, at: &str, name: &str, exec: &str, more: &str) {
        f.write(
            at,
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{more}\n"),
        );
    }

    fn ids(apps: &[&App]) -> Vec<String> {
        apps.iter().map(|a| a.id.replace(".desktop", "")).collect()
    }

    #[test]
    fn the_default_comes_first_then_added_then_declared_then_the_parents() {
        let f = Folder::new();
        for name in ["def", "added", "decl", "gone"] {
            let at = format!("share/applications/{name}.desktop");
            entry(&f, &at, name, name, "MimeType=text/x-a;");
        }
        entry(&f, "share/applications/plain.desktop", "plain", "p", "MimeType=text/plain;");
        f.write(
            "config/mimeapps.list",
            "[Default Applications]\ntext/x-a=missing.desktop;def.desktop\n\
             [Added Associations]\ntext/x-a=added.desktop;\n\
             [Removed Associations]\ntext/x-a=gone.desktop;\n",
        );
        let apps = Apps::load(&f.dirs());
        let found = apps.for_mime(&MimeDb::default(), "text/x-a");
        assert_eq!(ids(&found), ["def", "added", "decl", "plain"]);
    }

    #[test]
    fn the_desktops_list_and_the_users_entry_count_first() {
        let f = Folder::new();
        entry(&f, "share/applications/a.desktop", "a", "a", "MimeType=x/y;");
        entry(&f, "share/applications/b.desktop", "b", "b", "MimeType=x/y;");
        entry(&f, "share/applications/sub/c.desktop", "c", "c", "");
        entry(&f, "share/applications/hidden.desktop", "h", "h", "MimeType=x/y;");
        entry(&f, "data/applications/hidden.desktop", "h", "h", "Hidden=true");
        f.write("config/mimeapps.list", "[Default Applications]\nx/y=a.desktop\n");
        f.write("config/kde-mimeapps.list", "[Default Applications]\nx/y=b.desktop\n");
        let mut dirs = f.dirs();
        dirs.desktops = vec!["kde".into()];
        let apps = Apps::load(&dirs);
        assert_eq!(ids(&apps.for_mime(&MimeDb::default(), "x/y")), ["b", "a"]);
        assert!(apps.get("sub-c.desktop").is_some());
        set_default(&dirs, "x/y", "a.desktop").unwrap();
        let apps = Apps::load(&dirs);
        assert_eq!(ids(&apps.for_mime(&MimeDb::default(), "x/y"))[0], "a");
    }

    #[test]
    fn a_new_default_keeps_every_other_line() {
        let old = "# mine\n[Added Associations]\nx/y=a;\n\n[Default Applications]\nq/r=b\n\n[Other]\nk=v\n";
        assert_eq!(
            with_default(old, "x/y", "c"),
            "# mine\n[Added Associations]\nx/y=a;\n\n[Default Applications]\nq/r=b\nx/y=c\n\n[Other]\nk=v\n"
        );
        assert_eq!(with_default(old, "q/r", "c"), old.replace("q/r=b", "q/r=c"));
        assert_eq!(with_default("", "x/y", "c"), "[Default Applications]\nx/y=c\n");
    }

    #[test]
    fn names_follow_the_language() {
        let f = Folder::new();
        entry(&f, "share/applications/a.desktop", "Files", "a", "Name[sv]=Filer");
        let mut dirs = f.dirs();
        dirs.locale = "sv_SE".into();
        assert_eq!(Apps::load(&dirs).get("a.desktop").unwrap().name, "Filer");
    }

    #[test]
    fn a_code_inside_a_word_still_takes_one_file_each() {
        let app = App { exec: words("p --file=%f %%F"), ..App::default() };
        let two = [Target::Path("/a".into()), Target::Path("/b".into())];
        let cmds = commands(&Dirs::default(), &app, &two).unwrap();
        let args: Vec<_> = cmds.iter().map(|c| c.args[0].to_str().unwrap()).collect();
        assert_eq!(args, ["--file=/a", "--file=/b"]);
    }

    #[test]
    fn an_entry_without_a_program_is_left_out() {
        let f = Folder::new();
        entry(&f, "share/applications/bad.desktop", "bad", "%F", "");
        assert_eq!(Apps::load(&f.dirs()).get("bad.desktop"), None);
        let app = App { exec: words("%F"), ..App::default() };
        assert_eq!(commands(&Dirs::default(), &app, &[]), None);
    }

    #[test]
    fn field_codes_become_arguments() {
        let app = |exec: &str| App {
            name: "N".into(),
            icon: "ic".into(),
            exec: words(exec),
            ..App::default()
        };
        let two = [Target::Path("/d/a b".into()), Target::Path("/d/-x;$(y)".into())];
        let run = |exec: &str| commands(&Dirs::default(), &app(exec), &two).unwrap();
        let args =
            |c: &Cmd| c.args.iter().map(|a| a.to_str().unwrap().to_string()).collect::<Vec<_>>();
        let all = run(r#"p %i --name=%c "a \"q\" %%" %F %m"#);
        assert_eq!(all.len(), 1);
        assert_eq!(
            args(&all[0]),
            ["--icon", "ic", "--name=N", "a \"q\" %", "/d/a b", "/d/-x;$(y)"]
        );
        assert_eq!(all[0].cwd.as_deref(), Some(Path::new("/d")));
        let each = run("p %f");
        assert_eq!(each.len(), 2);
        assert_eq!(args(&each[1]), ["/d/-x;$(y)"]);
        // none named: given at the end
        assert_eq!(args(&run("p -a")[0]), ["-a", "/d/a b", "/d/-x;$(y)"]);
    }
}
