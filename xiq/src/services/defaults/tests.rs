use super::*;

/// Folders of a test's own, gone with it.
pub struct Home(pub PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Home {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xiq-defaults-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        Self(dir)
    }

    pub fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap_or_default()
    }

    /// An app whose program is there, with these lines too.
    pub fn app(&self, id: &str, name: &str, more: &str) {
        let program = self.0.join("bin").join(id);
        self.put(&format!("bin/{id}"), "");
        self.put(&format!("data/applications/{id}.desktop"), &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={}\n{more}\n", program.display()));
    }

    pub fn terminal(&self, id: &str, more: &str) {
        self.app(id, id, &format!("Categories=System;TerminalEmulator;\n{more}"));
    }

    pub fn places(&self) -> Places {
        Places { config: vec![self.0.join("config"), self.0.join("etc")], data: vec![self.0.join("data")], desktops: vec!["xic".into(), "gnome".into()], terminal: None }
    }

    pub fn apps(&self) -> Vec<App> {
        desktop::scan_in(&[self.0.join("data")], &[])
    }

    /// The program of the terminal taken, by its name.
    fn takes(&self, asked: Option<&str>) -> Option<String> {
        let places = Places { terminal: asked.map(String::from), ..self.places() };
        let argv = places.terminal(&self.apps())?.argv;
        Some(argv[0].rsplit('/').next().unwrap().to_string())
    }

    fn row(&self, kind: &str) -> Row {
        self.places().rows(&self.apps()).swap_remove(at(kind))
    }

    fn choose(&self, kind: &str, id: &str) -> Result<(), String> {
        let apps = self.apps();
        self.places().choose(at(kind), apps.iter().find(|a| a.id == id).unwrap())
    }
}

pub fn at(kind: &str) -> usize {
    KINDS.iter().position(|k| k.name == kind).unwrap()
}

#[test]
fn the_terminal_is_the_first_of_the_list_that_is_there() {
    let home = Home::new("list");
    for id in ["ghostty", "foot", "hyq", "kitty"] {
        home.terminal(id, "");
    }
    home.put("etc/xdg-terminals.list", "foot.desktop\n");
    assert_eq!(home.takes(None).as_deref(), Some("foot"), "the system's");
    home.put("config/xdg-terminals.list", "# mine\n\n-ghostty.desktop\ngone.desktop\nkitty:new-window\nfoot\n");
    assert_eq!(home.takes(Some("hyq")).as_deref(), Some("kitty"), "the user's, before $TERMINAL");
    std::fs::remove_file(home.0.join("bin/kitty")).unwrap();
    assert_eq!(home.takes(None).as_deref(), Some("foot"), "an entry whose program is gone starts nothing");
    home.put("config/gnome-xdg-terminals.list", "ghostty.desktop");
    assert_eq!(home.takes(None).as_deref(), Some("ghostty"), "the desktop's own before everybody's");
}

#[test]
fn with_no_list_it_is_what_terminal_says_and_else_one_that_is_there() {
    let home = Home::new("none");
    assert_eq!(home.takes(None), None);
    home.app("htop", "htop", "Categories=System;Monitor;\nTerminal=true");
    assert_eq!(home.takes(Some("xiq-test-not-installed")), None);
    assert_eq!(home.takes(Some("/bin/sh")).as_deref(), Some("sh"), "one without an entry");
    home.terminal("alacritty", "");
    assert_eq!(home.takes(Some("xiq-test-not-installed")).as_deref(), Some("alacritty"));
    home.terminal("hyq", "");
    assert_eq!(home.takes(None).as_deref(), Some("hyq"));
    // (Not on the PATH, but its entry says where it is.)
    assert_eq!(home.takes(Some("alacritty")).as_deref(), Some("alacritty"));
}

#[test]
fn a_command_follows_what_the_terminal_wants_before_it() {
    let home = Home::new("before");
    home.terminal("hyq", "X-TerminalArgExec=-e");
    home.terminal("kitty", "X-TerminalArgExec=");
    home.terminal("gnome-terminal", "");
    home.terminal("foot", "");
    let before = |id: &str| {
        let apps = home.apps();
        let app = apps.iter().find(|a| a.exec_name == id).unwrap();
        Terminal::of(app).running(vec!["top".into()])[1..].join(" ")
    };
    assert_eq!(["hyq", "kitty", "gnome-terminal", "foot"].map(before), ["-e top", "top", "-- top", "-e top"]);
}

#[test]
fn a_window_goes_by_the_app_id_it_is_given_where_the_terminal_takes_one() {
    let home = Home::new("named");
    home.terminal("hyq", "X-TerminalArgExec=-e\nX-TerminalArgAppId=--class");
    home.terminal("ghostty", "X-TerminalArgAppId=--class=");
    home.terminal("foot", "");
    home.terminal("xterm", "");
    home.app("copies", "copies", "Terminal=true\nStartupWMClass=xic.copies");
    home.app("top", "top", "Terminal=true\nStartupWMClass=top");
    let apps = home.apps();
    let called = |id: &str| apps.iter().find(|a| a.exec_name == id).unwrap();
    let started = |terminal: &str, app: &str| {
        let argv = called(app).clone().started_in(&Terminal::of(called(terminal)));
        argv[1..argv.len() - 1].join(" ")
    };
    assert_eq!(
        ["hyq", "ghostty", "foot", "xterm"].map(|t| started(t, "copies")),
        ["--class xic.copies -e", "--class=xic.copies -e", "--app-id=xic.copies -e", "-e"]
    );
    assert_eq!(started("hyq", "top"), "-e", "what is no whole app id is a name for its title alone");
}

#[test]
fn a_command_is_looked_for_beside_xiq_first() {
    let home = Home::new("beside");
    home.put("bin/pulse", "");
    let bin = home.0.join("bin");
    let found = |command: &[&str]| {
        let command: Vec<String> = command.iter().map(|s| s.to_string()).collect();
        beside(&command, Some(&bin))
    };
    assert_eq!(found(&["pulse", "--record"]), [bin.join("pulse").to_str().unwrap(), "--record"]);
    assert_eq!(found(&["top"]), ["top"]);
    assert_eq!(found(&["/usr/bin/pulse"]), ["/usr/bin/pulse"]);
    assert!(found(&[]).is_empty());
}

#[test]
fn only_what_opens_a_window_by_itself_can_be_the_terminal() {
    let home = Home::new("which");
    home.terminal("foot", "");
    home.terminal("footclient", "");
    home.app("foot-server", "Foot Server", "Categories=TerminalEmulator;");
    let entry = home.text("data/applications/foot-server.desktop").replace("bin/foot-server", "bin/foot-server --server");
    home.put("data/applications/foot-server.desktop", &entry);
    home.terminal("tmux", "Terminal=true");
    let row = home.row("Terminal");
    assert_eq!(row.choices.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["foot.desktop"]);
    assert_eq!((row.now.as_deref(), row.on), (Some("foot"), Some(0)));
}

#[test]
fn a_terminal_that_is_chosen_goes_first_and_the_others_stay() {
    let home = Home::new("choose-terminal");
    for id in ["ghostty", "foot", "hyq"] {
        home.terminal(id, "");
    }
    home.choose("Terminal", "foot.desktop").unwrap();
    assert_eq!(home.text("config/xdg-terminals.list"), "foot.desktop\n");
    home.put("config/xdg-terminals.list", "# mine\nhyq.desktop\nghostty\n");
    home.choose("Terminal", "ghostty.desktop").unwrap();
    assert_eq!(home.text("config/xdg-terminals.list"), "# mine\nghostty.desktop\nhyq.desktop\n");
    assert_eq!(home.takes(None).as_deref(), Some("ghostty"));
    // The one that is read first is the one that is changed.
    home.put("config/xic-xdg-terminals.list", "hyq.desktop\n");
    home.choose("Terminal", "foot.desktop").unwrap();
    assert_eq!(home.takes(None).as_deref(), Some("foot"));
}

#[test]
fn what_opens_a_kind_is_what_the_other_programs_find_too() {
    let home = Home::new("opens");
    home.app("firefox", "Firefox", "MimeType=x-scheme-handler/http;text/html;");
    home.app("brave", "Brave", "MimeType=x-scheme-handler/http;");
    home.app("imv", "imv", "MimeType=image/png;");
    assert_eq!(home.row("Web browser"), Row { now: None, on: None, choices: home.row("Web browser").choices });
    home.put("data/applications/mimeinfo.cache", "[MIME Cache]\nx-scheme-handler/http=gone.desktop;brave.desktop;firefox.desktop;\n");
    let browser = home.row("Web browser");
    assert_eq!((browser.now.as_deref(), browser.on, browser.choices.len()), (Some("Brave"), Some(0), 2), "none chosen: the first that is there");
    home.put("config/mimeapps.list", "[Removed Associations]\nx-scheme-handler/http=brave.desktop;\n");
    assert_eq!(home.row("Web browser").now.as_deref(), Some("Firefox"));
    home.put("config/mimeapps.list", "[Added Associations]\nx-scheme-handler/http=firefox.desktop\n[Default Applications]\nx-scheme-handler/http=gone.desktop;brave.desktop;\n");
    assert_eq!(home.row("Web browser").now.as_deref(), Some("Brave"));
    // One that is for another desktop is still what opens it.
    home.app("gwenview", "Gwenview", "OnlyShowIn=KDE;\nMimeType=image/png;");
    home.put("config/mimeapps.list", "[Default Applications]\nimage/png=gwenview.desktop\n");
    let pictures = home.row("Pictures");
    assert_eq!((pictures.now.as_deref(), pictures.on, pictures.choices.len()), (Some("gwenview"), None, 1));
}

const LIST: &str = "\
# by hand
[Added Associations]
image/png=imv.desktop;

[Default Applications]
inode/directory=nautilus.desktop
image/png = gimp.desktop;imv.desktop
x-scheme-handler/discord=vesktop.desktop

[Removed Associations]
image/png=brave.desktop
";

#[test]
fn a_choice_changes_its_own_lines_and_nothing_else() {
    let home = Home::new("choose");
    home.app("imv", "imv", "MimeType=image/png;image/jpeg;");
    home.put("config/mimeapps.list", LIST);
    home.choose("Pictures", "imv.desktop").unwrap();
    let expected = LIST.replace("image/png = gimp.desktop;imv.desktop", "image/png=imv.desktop").replace("discord=vesktop.desktop\n", "discord=vesktop.desktop\nimage/jpeg=imv.desktop\n");
    assert_eq!(home.text("config/mimeapps.list"), expected, "and only what it says it opens");
    assert_eq!(home.row("Pictures").on, Some(0));
}

#[test]
fn a_choice_is_kept_where_there_was_no_file_and_where_the_desktops_own_goes_first() {
    let home = Home::new("fresh");
    home.app("files", "files", "Categories=System;FileManager;");
    home.app("code", "Code", "MimeType=inode/directory;");
    let row = home.row("File manager");
    assert_eq!(row.choices.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["files"], "by its category: it names no folders");
    home.choose("File manager", "files.desktop").unwrap();
    assert_eq!(home.text("config/mimeapps.list"), "[Default Applications]\ninode/directory=files.desktop\n");
    home.put("config/gnome-mimeapps.list", "[Default Applications]\ninode/directory=code.desktop\n");
    assert_eq!(home.row("File manager").now.as_deref(), Some("Code"));
    home.choose("File manager", "files.desktop").unwrap();
    assert_eq!(home.row("File manager").now.as_deref(), Some("files"));
    assert!(!home.0.join("config/xic-mimeapps.list").exists());
}

/// As files is, by the entry it is installed with.
#[test]
fn one_that_opens_pictures_only_if_chosen_can_be_chosen_for_them() {
    let home = Home::new("if-chosen");
    let entry = include_str!("../../../../files/assets/files.desktop");
    home.put("bin/files", "");
    home.put("data/applications/files.desktop", &entry.replace("@BIN@", &home.0.join("bin/files").display().to_string()));
    assert!(!entry.contains("\nMimeType"), "it would be the default where nothing was chosen");
    for (kind, kinds_first) in [("Pictures", "image/png"), ("Videos", "video/mp4"), ("PDF documents", "application/pdf")] {
        let row = home.row(kind);
        assert_eq!((row.now, row.on), (None, None), "{kind}: not by itself");
        assert_eq!(row.choices.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["files"], "{kind}");
        home.choose(kind, "files.desktop").unwrap();
        assert_eq!(home.row(kind).on, Some(0), "{kind}");
        let text = home.text("config/mimeapps.list");
        assert!(text.contains(&format!("\n{kinds_first}=files.desktop\n")), "{text}");
    }
    assert!(home.row("Music").choices.is_empty() && home.row("Text editor").choices.is_empty());
    assert!(!home.text("config/mimeapps.list").contains("inode/directory"), "folders are another choice");
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone_and_a_link_stays_one() {
    let home = Home::new("safe");
    home.app("mail", "Mail", "MimeType=x-scheme-handler/mailto;");
    std::fs::write(home.0.join("config/mimeapps.list"), b"[Default Applications]\nx=\xff.desktop\n").unwrap();
    assert!(home.choose("Email", "mail.desktop").is_err());
    assert_eq!(std::fs::read(home.0.join("config/mimeapps.list")).unwrap(), b"[Default Applications]\nx=\xff.desktop\n");
    std::fs::remove_file(home.0.join("config/mimeapps.list")).unwrap();
    home.put("dotfiles/mimeapps.list", "");
    std::os::unix::fs::symlink(home.0.join("dotfiles/mimeapps.list"), home.0.join("config/mimeapps.list")).unwrap();
    home.choose("Email", "mail.desktop").unwrap();
    assert!(home.0.join("config/mimeapps.list").is_symlink());
    assert!(home.text("dotfiles/mimeapps.list").contains("mailto=mail.desktop"));
    assert!(Places::default().choose(at("Email"), &home.apps()[0]).is_err(), "nowhere to keep it");
}

/// As imv is: nothing to start from a menu, as it wants a picture to show.
#[test]
fn one_that_menus_leave_out_can_open_files_but_is_no_terminal() {
    let home = Home::new("unlisted");
    home.app("imv", "imv", "NoDisplay=true\nMimeType=image/png;");
    home.terminal("dropdown", "NoDisplay=true");
    let names = |kind: &str| home.row(kind).choices.into_iter().map(|c| c.name).collect::<Vec<_>>();
    assert_eq!(names("Pictures"), ["imv"]);
    assert!(names("Terminal").is_empty());
    home.choose("Pictures", "imv.desktop").unwrap();
    assert_eq!(home.row("Pictures").now.as_deref(), Some("imv"));
}

#[test]
fn two_of_one_name_are_told_apart() {
    let home = Home::new("twice");
    home.app("imv", "imv", "GenericName=Viewer\nMimeType=image/png;");
    home.app("imv-dir", "imv", "MimeType=image/png;");
    home.app("gimp", "GIMP", "GenericName=Editor\nMimeType=image/png;");
    let says: Vec<String> = home.row("Pictures").choices.into_iter().map(|c| c.says).collect();
    assert_eq!(says.len(), 3);
    assert!(says.contains(&"imv".into()) && says.contains(&"imv-dir".into()) && says.contains(&"Editor".into()), "{says:?}");
}
