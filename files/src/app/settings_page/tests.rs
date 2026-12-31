use std::fs::{File, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use qxtui::Size;
use qxtui::core::App;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};

use super::super::carry::Carried;
use super::super::start::{Begin, begin};
use super::super::tests::{at, carry, click, env_at, frames, key, until};
use super::super::{build, views};
use super::*;
use crate::read::{Shown, State};
use crate::settings::GridSize;

/// A window over a folder with some of everything.
struct Room {
    ui: Ui<Files>,
    app: Files,
    home: PathBuf,
}

/// One option, and what shows that it is heard.
struct Probe {
    option: &'static str,
    /// Settings without which it has nothing to do.
    beside: &'static str,
    /// Values to try, where the option doesn't name them itself or not all of them show here.
    values: &'static [&'static str],
    /// What comes of it: something else for each value.
    look: fn(Room) -> String,
}

const fn probe(option: &'static str, beside: &'static str, look: fn(Room) -> String) -> Probe {
    Probe { option, beside, values: &[], look }
}

/// No thumbnails are asked for where the pictures are none.
const GRID: &str = "view = grid\nthumbnails = off\n";
const LIST: &str = "view = details\n";
const WIDE: &str = "view = details\ncolumns = size,modified,kind,accessed,owner,permissions\n";

const PROBES: &[Probe] = &[
    probe("view", "thumbnails = off\n", Room::folder),
    probe("grid-size", GRID, |mut room| {
        // three of the largest beside each other
        room.ui.resize(200, 40);
        room.folder()
    }),
    probe("rows", LIST, Room::folder),
    probe("rows", GRID, Room::folder),
    probe("preview", LIST, Room::folder),
    Probe {
        values: &["20", "40"],
        ..probe("preview-width", "view = details\npreview = right\n", Room::folder)
    },
    Probe {
        values: &["8", "14"],
        ..probe("preview-height", "view = details\npreview = below\n", Room::folder)
    },
    Probe {
        values: &["20", "40"],
        ..probe("split-width", "view = details\nsplit = on\n", Room::folder)
    },
    probe("cursor-details", LIST, Room::folder),
    // where no pictures are drawn, blocks stand for the rings
    Probe { values: &["blocks", "graph"], ..probe("disk-look", "", Room::disk_use) },
    Probe { values: &["1", "2"], ..probe("disk-levels", "disk-look = graph\n", Room::disk_use) },
    probe("thumbnails", LIST, Room::pictures),
    Probe { values: &["0", "1"], ..probe("thumbnail-limit", LIST, Room::pictures) },
    probe("folder-pictures", LIST, Room::pictures),
    probe("grid-for-pictures", "view = details\nthumbnails = off\n", |mut room| {
        room.open("shots", 5);
        room.folder()
    }),
    probe("folder-views", "view = details\nthumbnails = off\n", |mut room| {
        room.open("box", 2);
        room.app.toggle_grid();
        room.app.changed(&mut room.ui);
        room.open("", 8);
        room.folder()
    }),
    probe("sort", WIDE, Room::folder),
    probe("descending", LIST, Room::folder),
    probe("folders-first", LIST, Room::folder),
    probe("group", LIST, Room::folder),
    probe("hidden", LIST, Room::folder),
    probe("endings", LIST, Room::folder),
    probe("endings", GRID, Room::folder),
    probe("sizes", LIST, Room::folder),
    probe("dates", LIST, Room::folder),
    Probe { values: &["size", "kind,modified"], ..probe("columns", LIST, Room::folder) },
    probe("open", LIST, |mut room| {
        room.click("box");
        room.place()
    }),
    probe("files", LIST, |mut room| {
        // by its first bytes a song, which the viewer has a view for
        std::fs::write(room.home.join("Aria.mp3"), b"ID3").unwrap();
        room.press("Aria", Key::Enter);
        let limit = Instant::now() + Duration::from_secs(5);
        while room.app.open.is_none() && !room.screen().contains("No program opens") {
            assert!(Instant::now() < limit, "nothing opened it\n{}", room.screen());
            frames(&mut room.ui, &mut room.app);
        }
        format!("in the viewer: {}", room.app.open.is_some())
    }),
    probe("enter", LIST, |mut room| {
        room.press("box", Key::Enter);
        room.place()
    }),
    probe("space", LIST, |mut room| {
        room.press("note", Key::Space);
        let marked = |app: &Files| app.listing().picked_count() > 0;
        until(&mut room.ui, &mut room.app, |app| app.open.is_some() || marked(app));
        format!("in the viewer: {}", room.app.open.is_some())
    }),
    probe("backspace", LIST, |mut room| {
        room.open("box/deep", 0);
        key(&mut room.ui, &mut room.app, Key::Backspace);
        room.place()
    }),
    // in the grid vi's "l" goes right, where files' own opens
    probe("keys", GRID, |mut room| {
        room.click("box");
        let l = KeyEvent { ch: 'l', ..KeyEvent::of(Key::Char) };
        room.ui.dispatch_key(&mut room.app, &l);
        room.place()
    }),
    probe("middle-click", LIST, |mut room| {
        let (x, y) = at(&mut room.ui, &mut room.app, "box");
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (px, py, button, shift, ctrl, alt) = (-1, -1, 1, false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            room.ui.dispatch_mouse(&mut room.app, &event);
        }
        room.place()
    }),
    probe("folders", LIST, |mut room| {
        room.press("box", Key::Enter);
        room.place()
    }),
    probe("start", "start-folder = ~/box/deep\n", Room::next),
    Probe {
        values: &["~/box", "~/shots"],
        ..probe("start-folder", "start = folder\n", Room::next)
    },
    probe("ask-trash", LIST, |mut room| {
        room.press("note", Key::Delete);
        let begun = !room.app.jobs.is_empty();
        until(&mut room.ui, &mut room.app, |app| app.jobs.is_empty());
        format!("done without a word: {begun}")
    }),
    probe("drag", LIST, |mut room| {
        let to = at(&mut room.ui, &mut room.app, "box");
        carry(&mut room.ui, &mut room.app, "note", to, false);
        let into = room.home.join("box");
        let drag = room.ui.drag().unwrap();
        let carried = drag.payload().downcast_ref::<Carried>().unwrap().across(&into);
        let across = room.app.carried_effect(&carried, drag, &into);
        format!("{across:?} to another disk; {}", room.ui.screen().row_text(29))
    }),
    probe("split", LIST, Room::folder),
    probe("follow-links", LIST, |mut room| {
        room.press("way", Key::Enter);
        let home = room.home.clone();
        until(&mut room.ui, &mut room.app, |app| app.tab().folder.path() != home);
        room.place()
    }),
];

impl Room {
    fn new(test: &str, settings: &str) -> Room {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(test);
        let _ = std::fs::remove_dir_all(&at);
        let home = at.join("home");
        // the kernel's clock for new files stands still for up to 10 ms
        let pause = Duration::from_millis(if test.ends_with("sort") { 12 } else { 0 });
        let made = || std::thread::sleep(pause);
        for folder in ["box/deep", "shots", "../config/files"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            made();
        }
        // made in an order no other sorting has
        let files = [
            ("note", 3_000, 40, 0o600),
            ("table.ods", 12_000, 700, 0o644),
            ("big.png", 2_500_000, 90, 0o640),
            (".secret", 10, 5, 0o644),
            ("Aria.mp3", 70_000, 2_000, 0o755),
            ("small.png", 800, 300, 0o444),
            ("box/inner", 1, 1, 0o644),
        ];
        // of today's minutes nothing shows: they may turn while the test runs
        let day = Duration::from_hours(24);
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
        let now = SystemTime::UNIX_EPOCH + day * u32::try_from(since / day.as_secs()).unwrap();
        for (name, size, days, mode) in files {
            use std::os::unix::fs::PermissionsExt;
            let file = File::create(home.join(name)).unwrap();
            file.set_len(size).unwrap();
            if name == "note" {
                std::fs::write(home.join(name), "word ".repeat(600)).unwrap();
            }
            made();
            let changed = now - day * days;
            let read = now - day * (days * 7 % 11);
            file.set_times(FileTimes::new().set_modified(changed).set_accessed(read)).unwrap();
            file.set_permissions(std::fs::Permissions::from_mode(mode)).unwrap();
        }
        for n in 0..5 {
            File::create(home.join(format!("shots/{n}.jpg"))).unwrap();
        }
        std::os::unix::fs::symlink("box", home.join("way")).unwrap();
        let long_ago = rustix::fs::Timespec { tv_sec: 1_000_000_000, tv_nsec: 0 };
        let times = rustix::fs::Timestamps { last_access: long_ago, last_modification: long_ago };
        for name in ["box", "shots", "way"] {
            let flags = rustix::fs::AtFlags::SYMLINK_NOFOLLOW;
            rustix::fs::utimensat(rustix::fs::CWD, home.join(name), &times, flags).unwrap();
        }
        std::fs::write(at.join("config/files/settings"), settings).unwrap();
        let mut ui = Ui::new(100, 30);
        let app = build(&mut ui, env_at(&at), home.clone());
        let mut room = Room { ui, app, home };
        room.rest();
        room
    }

    /// Draws until what is open has been read, sizes and times too, and shows.
    fn rest(&mut self) {
        let read = |app: &Files| {
            let shown = app.listing().shown.as_ref();
            let known = |shown: &Shown| shown.iter().all(|entry| entry.facts.is_some());
            shown.is_some_and(|shown| {
                shown.settled && matches!(shown.state, State::Ready) && known(shown)
            })
        };
        until(&mut self.ui, &mut self.app, read);
        frames(&mut self.ui, &mut self.app);
    }

    fn open(&mut self, below: &str, rows: usize) {
        let path = if below.is_empty() { self.home.clone() } else { self.home.join(below) };
        self.app.open(&mut self.ui, path);
        self.app.changed(&mut self.ui);
        until(&mut self.ui, &mut self.app, |app| app.listing().len() == rows);
        self.rest();
    }

    fn click(&mut self, name: &str) {
        let (x, y) = at(&mut self.ui, &mut self.app, name);
        click(&mut self.ui, &mut self.app, x, y);
    }

    /// Chooses the entry of this name and presses a key.
    fn press(&mut self, name: &str, key: Key) {
        self.click(name);
        self.ui.dispatch_key(&mut self.app, &KeyEvent::of(key));
    }

    fn screen(&self) -> String {
        (0..30).map(|y| self.ui.screen().row_text(y) + "\n").collect()
    }

    /// The folder open now, and in which tab.
    fn place(mut self) -> String {
        frames(&mut self.ui, &mut self.app);
        let path = self.app.tab().folder.path().strip_prefix(&self.home).unwrap().to_owned();
        format!("{} of {}: {path:?}", self.app.current + 1, self.app.tabs.len())
    }

    /// Where the folder shows, what is in it, and the line at the bottom.
    fn folder(mut self) -> String {
        self.rest();
        if self.home == self.app.tab().folder.path() {
            // sorted anew the cursor stays on its file, so it has to be the same one
            self.click("note");
        }
        let pane = self.ui.rect(self.app.pane());
        let row = |y: i32| {
            let row = self.ui.screen().row_text(y);
            row.chars().skip(pane.x as usize).take(pane.w as usize).collect::<String>() + "\n"
        };
        let rows: String = (pane.y..pane.bottom()).map(row).collect();
        format!("{pane:?}\n{rows}{}", self.ui.screen().row_text(self.ui.size().h - 1))
    }

    /// The picture of what takes the room in it.
    fn disk_use(mut self) -> String {
        self.app.update(&mut self.ui, Msg::ShowUsage(self.home.clone()));
        until(&mut self.ui, &mut self.app, |app| app.viewing.is_some());
        // the graph's dots glide to their places
        let limit = Instant::now() + Duration::from_secs(5);
        let mut last = String::new();
        while last != self.screen() {
            assert!(Instant::now() < limit, "it never rests\n{last}");
            last = self.screen();
            super::super::tests::settle(&mut self.ui, &mut self.app);
        }
        last
    }

    /// The files whose pictures the grid asks for, and which folders are to show theirs.
    fn pictures(mut self) -> String {
        let mut wanted = views::Wanted::default();
        let all = 0..self.app.listing().len();
        views::want(&mut self.app, GridSize::Medium, Size::new(8, 16), all, &mut wanted);
        wanted.said()
    }

    /// What the next window begins with after this one had a second tab.
    fn next(mut self) -> String {
        self.app.new_tab(&mut self.ui, self.home.join("box"));
        self.app.changed(&mut self.ui);
        self.rest();
        // with it goes the thread that writes, once it is through
        drop(self.app);
        let env = env_at(self.home.parent().unwrap());
        match begin(&env, Some(self.home.join("shots/.."))) {
            Begin::Tabs(kept) => format!("{} of {:?}", kept.current, kept.tabs),
            Begin::On(path) | Begin::Asked(path) => path.display().to_string(),
        }
    }
}

fn position(name: &str) -> usize {
    OPTIONS.iter().position(|option| option.name == name).unwrap()
}

fn set(room: &mut Room, name: &str, word: &str) {
    room.app.update(&mut room.ui, Msg::Set(position(name), word.to_owned()));
}

/// Tries every value: in the file the window starts with and, where the page has a row for it,
/// set while the window is open.
fn check(probe: &Probe) {
    let Probe { option, beside, values, look } = probe;
    let values: Vec<&str> = match (OPTIONS[position(option)].values)() {
        Values::Switch => vec!["on", "off"],
        Values::Choice(_) if !values.is_empty() => values.to_vec(),
        Values::Choice(all) => all.into_iter().map(|(word, _)| word).collect(),
        Values::Number | Values::Text => values.to_vec(),
    };
    assert!(values.len() > 1, "{option} has nothing to choose from");
    let mut said: Vec<(&str, String)> = Vec::new();
    for word in values {
        // its folders are the same each time: what a view says of them must not depend on it
        let view = if *beside == GRID { "-grid" } else { "" };
        let test = format!("setting-{option}{view}");
        let begun = look(Room::new(&test, &format!("{beside}{option} = {word}\n")));
        if !OPTIONS[position(option)].group.is_empty() {
            let mut room = Room::new(&test, beside);
            set(&mut room, option, word);
            let open = look(room);
            assert!(open == begun, "{option} = {word} set in the open window:\n{open}\n{begun}");
        }
        if let Some((other, _)) = said.iter().find(|(_, one)| *one == begun) {
            panic!("{option} does the same as {word} and as {other}:\n{begun}");
        }
        said.push((word, begun));
    }
}

#[test]
fn every_setting_does_something_and_something_else_for_each_value() {
    for option in OPTIONS {
        let probed = PROBES.iter().any(|probe| probe.option == option.name);
        let waits = NOT_YET.contains(&option.name);
        assert!(probed != waits, "{}: probed or not there yet", option.name);
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(probe) = PROBES.get(next.fetch_add(1, Ordering::Relaxed)) {
                    check(probe);
                }
            });
        }
    });
}

fn at_of(room: &Room) -> PathBuf {
    room.home.parent().unwrap().to_owned()
}

#[test]
fn the_last_tabs_are_not_those_of_a_window_opened_for_a_folder_nor_ones_that_are_gone() {
    let mut room = Room::new("start-last", "view = details\nstart = last\n");
    for below in ["shots", "box/deep", "box"] {
        room.app.new_tab(&mut room.ui, room.home.join(below));
    }
    room.app.changed(&mut room.ui);
    let (at, home) = (at_of(&room), room.home.clone());
    drop(room);

    let mut ui = Ui::new(100, 30);
    let mut asked = build(&mut ui, env_at(&at), Begin::Asked(home.join("shots")));
    frames(&mut ui, &mut asked);
    assert_eq!(asked.tabs.len(), 1);
    drop(asked);
    std::fs::remove_dir_all(home.join("shots")).unwrap();
    let Begin::Tabs(kept) = begin(&env_at(&at), None) else { panic!("no tabs were kept") };
    let left: Vec<PathBuf> = kept.tabs.iter().map(|tab| tab.path.clone()).collect();
    assert_eq!(left, [home.clone(), home.join("box/deep"), home.join("box")]);
    assert_eq!(kept.current, 2);

    let mut ui = Ui::new(100, 30);
    let app = build(&mut ui, env_at(&at), Begin::Tabs(kept));
    assert_eq!((app.tabs.len(), app.current), (3, 2));
}

#[test]
fn a_folder_to_start_in_and_starting_in_a_folder_go_together() {
    let mut room = Room::new("start-in", LIST);
    room.open("box", 2);
    let said = |room: &Room| (room.app.settings.start, room.app.settings.start_folder.clone());
    set(&mut room, "start", "folder");
    assert_eq!(said(&room), (Start::Folder, "~/box".to_owned()));
    set(&mut room, "start-folder", "");
    assert_eq!(said(&room), (Start::Here, String::new()));
    set(&mut room, "start-folder", "~/shots");
    assert_eq!(said(&room), (Start::Folder, "~/shots".to_owned()));
    // another start leaves the name for later
    set(&mut room, "start", "home");
    assert_eq!(said(&room), (Start::Home, "~/shots".to_owned()));
}

/// Chooses a row of the open page and draws it.
fn choose(room: &mut Room, option: &str) {
    let view = room.ui.get_mut(room.app.page.unwrap()).unwrap();
    assert!(view.select(OPTIONS[position(option)].title), "{option}");
    frames(&mut room.ui, &mut room.app);
}

/// The line of the screen this option's row is on.
fn line_of(room: &mut Room, option: &str) -> i32 {
    at(&mut room.ui, &mut room.app, OPTIONS[position(option)].title).1
}

#[test]
fn the_page_says_a_new_text_and_no_row_moves_under_the_pointer() {
    let mut room = Room::new("page-says", LIST);
    room.open("box", 2);
    room.app.open_settings(&mut room.ui);
    // from the end of the page, where a new page would not have begun
    choose(&mut room, "follow-links");
    choose(&mut room, "start");
    let rows = ["space", "folders", "start", "start-folder"];
    let lines = rows.map(|row| line_of(&mut room, row));
    for _ in 0..4 {
        if room.app.settings.start != Start::Folder {
            key(&mut room.ui, &mut room.app, Key::Right);
        }
    }
    frames(&mut room.ui, &mut room.app);
    assert_eq!(room.app.settings.start, Start::Folder);
    assert_eq!(rows.map(|row| line_of(&mut room, row)), lines, "{}", room.screen());
    assert_eq!(at(&mut room.ui, &mut room.app, "~/box").1, lines[3] + 1);
    let page = room.ui.get(room.app.page.unwrap()).unwrap();
    assert_eq!(page.selected().map(|row| row.title.as_str()), Some("Start in"));
}

#[test]
fn the_start_folder_is_named_and_emptied_from_the_page() {
    let mut room = Room::new("page-empties", LIST);
    room.app.open_settings(&mut room.ui);
    choose(&mut room, "start-folder");
    let said = |room: &Room| (room.app.settings.start, room.app.settings.start_folder.clone());
    let answer = |room: &mut Room, text: &str, with: Key| {
        key(&mut room.ui, &mut room.app, Key::Enter);
        for _ in 0..room.app.settings.start_folder.len() {
            key(&mut room.ui, &mut room.app, Key::Backspace);
        }
        for ch in text.chars() {
            room.ui.dispatch_key(&mut room.app, &KeyEvent { ch, ..KeyEvent::of(Key::Char) });
        }
        key(&mut room.ui, &mut room.app, with);
        frames(&mut room.ui, &mut room.app);
    };
    answer(&mut room, " ~/shots ", Key::Enter);
    assert_eq!(said(&room), (Start::Folder, "~/shots".to_owned()));
    assert!(room.screen().contains("~/shots"), "{}", room.screen());
    answer(&mut room, "", Key::Escape);
    assert_eq!(said(&room), (Start::Folder, "~/shots".to_owned()));
    answer(&mut room, "", Key::Enter);
    assert_eq!(said(&room), (Start::Here, String::new()));
    assert!(!room.screen().contains("~/shots"), "{}", room.screen());
}

#[test]
fn a_folder_whose_name_the_file_cannot_hold_is_not_taken_to_start_in() {
    use std::os::unix::ffi::OsStrExt;
    for name in [&b"two\nhidden = on"[..], b"not \xff text", b"blank "] {
        let mut room = Room::new("start-odd", LIST);
        let odd = room.home.join(std::ffi::OsStr::from_bytes(name));
        std::fs::create_dir(&odd).unwrap();
        room.app.open(&mut room.ui, odd.clone());
        until(&mut room.ui, &mut room.app, |app| app.tab().folder.path() == odd);
        set(&mut room, "start", "folder");
        frames(&mut room.ui, &mut room.app);
        let now = &room.app.settings;
        assert_eq!((now.start, now.start_folder.as_str()), (Start::Here, ""));
        assert!(room.screen().contains("can't hold this folder's name"), "{}", room.screen());
    }
}

#[test]
fn each_column_has_a_switch_and_the_widths_written_by_hand_stay() {
    let mut room = Room::new("column-switches", "view = details\ncolumns = kind:8,size:12\n");
    room.app.open_settings(&mut room.ui);
    let columns = |room: &Room| room.app.settings.columns.clone();
    for (title, now) in [
        ("Modified", "modified,kind:8,size:12"),
        ("Kind", "modified,size:12"),
        ("Permissions", "modified,size:12,permissions"),
        ("Modified", "size:12,permissions"),
    ] {
        let view = room.ui.get_mut(room.app.page.unwrap()).unwrap();
        assert!(view.select(title), "{title}");
        key(&mut room.ui, &mut room.app, Key::Space);
        assert_eq!(columns(&room), now);
    }
    key(&mut room.ui, &mut room.app, Key::Escape);
    room.rest();
    let head = room.screen();
    assert!(head.contains("Permissions") && !head.contains("Modified"), "{head}");
}

#[test]
fn a_view_chosen_for_a_folder_of_pictures_stays_and_is_nobody_elses() {
    use crate::settings::View;
    // where all folders share one view, there is none of its own to keep
    for (own, again) in [("on", View::Details), ("off", View::Grid)] {
        let settings =
            format!("{LIST}grid-for-pictures = on\nthumbnails = off\nfolder-views = {own}\n");
        let mut room = Room::new("pictures-by-hand", &settings);
        let view = |room: &Room| room.app.tab().view.view;
        assert_eq!(view(&room), View::Details);
        room.open("shots", 5);
        assert_eq!(view(&room), View::Grid);
        // sorted another way it is a grid still, and the others are lists still
        room.app.sort_by(crate::read::Sort::Size);
        room.app.changed(&mut room.ui);
        room.rest();
        assert_eq!(view(&room), View::Grid);
        room.open("box", 2);
        assert_eq!(view(&room), View::Details);
        room.open("shots", 5);
        room.app.toggle_grid();
        room.app.changed(&mut room.ui);
        assert_eq!(view(&room), View::Details);
        room.open("box", 2);
        room.open("shots", 5);
        assert_eq!(view(&room), again, "folder-views = {own}");
    }
}

#[test]
fn an_ending_is_left_out_only_where_the_sign_says_it_too() {
    use super::super::kind::Kind;
    use super::super::without_ending;
    for (name, kind, said) in [
        ("a.b.png", Kind::Picture, "a.b"),
        ("old.tar.gz", Kind::Archive, "old"),
        (".tar.gz", Kind::Archive, ".tar"),
        (".png", Kind::Picture, ".png"),
        ("notes.v2", Kind::File, "notes.v2"),
        ("photos.png", Kind::Folder, "photos.png"),
        ("lost.png", Kind::Broken, "lost.png"),
        ("README", Kind::Text, "README"),
    ] {
        assert_eq!(without_ending(name.into(), kind), said, "{name}");
    }
}

#[test]
fn what_is_known_of_a_file_gives_way_to_what_the_folder_says() {
    let mut room = Room::new("status-line", LIST);
    room.click("note");
    let mut line = |w| {
        room.ui.resize(w, 30);
        frames(&mut room.ui, &mut room.app);
        room.ui.screen().row_text(29)
    };
    let (wide, narrow, least) = (line(100), line(40), line(14));
    assert!(wide.contains("8 items") && wide.contains("3.0 kB") && wide.contains("rw-------"));
    assert!(narrow.contains("8 items") && narrow.contains("3.0 kB"), "{narrow}");
    assert!(!narrow.contains("rw-------"), "{narrow}");
    assert!(least.contains("8 items") && !least.contains("3.0"), "{least}");
}
