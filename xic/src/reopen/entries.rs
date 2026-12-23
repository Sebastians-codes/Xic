//! Which command starts an app, by its app id: from the desktop entries
//! installed (freedesktop's Desktop Entry specification). Pure: finding and
//! reading the files is `backend/desktop_entries.rs`'s.

/// What is needed of a desktop entry to start its app again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// Its file's name without `.desktop`, folders joined by `-`.
    pub id: String,
    /// `StartupWMClass`, or empty.
    pub class: String,
    pub argv: Vec<String>,
    /// A terminal: started once more it opens one more window, and brings
    /// none of the others back.
    pub terminal: bool,
}

/// The entry in `text`; `None` for one that starts no window of its own.
pub fn parse(id: &str, text: &str) -> Option<Entry> {
    let mut entry = Entry {
        id: id.to_owned(),
        ..Entry::default()
    };
    let (mut kind, mut name, mut exec) = ("", String::new(), None);
    let lines = text.lines().map(str::trim);
    let mut lines = lines.skip_while(|&l| l != "[Desktop Entry]").skip(1);
    // Up to the next group.
    while let Some(line) = lines.next().filter(|l| !l.starts_with('[')) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim_start();
        match key.trim_end() {
            "Type" => kind = value,
            "Name" => name = unescaped(value),
            "Exec" => exec = Some(unescaped(value)),
            "StartupWMClass" => entry.class = unescaped(value),
            "Categories" => entry.terminal = value.split(';').any(|c| c == "TerminalEmulator"),
            // Deleted by the user, or run inside whatever terminal there is.
            "Hidden" | "Terminal" if value == "true" => return None,
            _ => {}
        }
    }
    entry.argv = command(&exec?, &name)?;
    (kind == "Application" && !entry.argv.is_empty()).then_some(entry)
}

/// The entry of the app that calls itself `app`: of those equally good the
/// first, so the user's own are to come before the system's.
pub fn find<'a>(entries: &'a [Entry], app: &str) -> Option<&'a Entry> {
    let first = |fits: &dyn Fn(&Entry) -> bool| entries.iter().find(|e| fits(e));
    first(&|e| e.id == app)
        .or_else(|| first(&|e| e.class == app))
        // X11 programs seldom write their class as their file.
        .or_else(|| first(&|e| e.id.eq_ignore_ascii_case(app) || e.class.eq_ignore_ascii_case(app)))
}

fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        out.extend(match c {
            '\\' => chars.next().map(|escaped| match escaped {
                's' => ' ',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                other => other,
            }),
            c => Some(c),
        });
    }
    out
}

/// The words of an `Exec` line, started with no file or address; `None` if a
/// quote is left open.
fn command(exec: &str, name: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    // The word being read, once it has begun; a lone field code begins none.
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().push(chars.next()?),
            ' ' | '\t' | '\n' if !quoted => words.extend(word.take()),
            '%' => match chars.next()? {
                '%' => word.get_or_insert_default().push('%'),
                'c' => word.get_or_insert_default().push_str(name),
                _ => {}
            },
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    (!quoted).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, more: &str) -> Option<Entry> {
        parse(
            id,
            &format!("[Desktop Entry]\nType=Application\nName=An App\n{more}\n"),
        )
    }

    #[test]
    fn accepts_an_app_also_one_not_shown_in_menus() {
        let more = "NoDisplay=true\nStartupWMClass=App\nCategories=System;TerminalEmulator;\n\
                    Exec=/opt/app --new %U\n[Desktop Action other]\nExec=other";
        let found = entry("org.example.app", more).unwrap();
        assert_eq!(found.argv, ["/opt/app", "--new"]);
        assert_eq!((found.class.as_str(), found.terminal), ("App", true));
    }

    #[test]
    fn rejects_what_opens_no_window_of_its_own() {
        for more in [
            "Exec=app\nHidden=true",
            "Exec=app\nTerminal=true",
            "Exec=app\nType=Link",
            "Exec=\"app",
            "Exec=%U",
            "",
        ] {
            assert_eq!(entry("app", more), None, "{more}");
        }
        assert_eq!(parse("app", "Exec=app\nType=Application"), None);
    }

    #[test]
    fn a_command_is_split_as_the_specification_says() {
        let said = |exec| command(exec, "An App").unwrap();
        assert_eq!(
            said(r#"sh -c "echo \"hi\" \$HOME" %F"#),
            ["sh", "-c", r#"echo "hi" $HOME"#]
        );
        assert_eq!(
            said(r#"app %i --title=%c 100%% "" --file=%f"#),
            ["app", "--title=An App", "100%", "", "--file="]
        );
    }

    #[test]
    fn an_app_is_found_by_its_file_then_its_class_then_whatever_the_case() {
        let entries = [
            entry("one", "Exec=1\nStartupWMClass=two").unwrap(),
            entry("two", "Exec=2").unwrap(),
            entry("three", "Exec=3\nStartupWMClass=Drei").unwrap(),
        ];
        let found = |app| find(&entries, app).map(|e| e.argv[0].as_str());
        assert_eq!(found("two"), Some("2"));
        assert_eq!(found("Drei"), Some("3"));
        assert_eq!(found("Three"), Some("3"));
        assert_eq!(found("four"), None);
        let nameless = [entry("one", "Exec=1").unwrap()];
        assert_eq!(find(&nameless, "other"), None);
    }
}
