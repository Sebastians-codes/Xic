use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use qxtui::core::{App, Ui};
use qxtui::terminal::{Key, KeyEvent};

use super::super::tests::{at, click, frames, key, right_click, until, window};
use super::Files;
use crate::app::model::Take;
use crate::app::{Msg, build};
use crate::read::Within;

/// Puts a terminal of this name in the window's way, which writes down what it was asked
/// to run and then does `then`.
fn terminal(app: &mut Files, home: &Path, name: &str, then: &str) -> PathBuf {
    let bin = home.parent().unwrap().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > \"${{0%/*}}/said.$$\"\n{then}\n");
    std::fs::write(bin.join(name), script).unwrap();
    std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    app.env.desktop.path = vec![bin.clone()];
    bin
}

/// The folders of the windows asked for so far, once there are `many`.
fn asked(ui: &mut Ui<Files>, app: &mut Files, bin: &Path, many: usize) -> Vec<String> {
    let said = || -> Vec<String> {
        let files = std::fs::read_dir(bin).unwrap().flatten();
        let said = files.filter(|file| file.file_name().to_string_lossy().starts_with("said."));
        let mut folders: Vec<String> = said
            .filter_map(|file| {
                let words = std::fs::read_to_string(file.path()).ok()?;
                let (_, folder) = words.split_once("\n--at\n")?;
                Some(folder.strip_suffix('\n')?.to_owned())
            })
            .collect();
        folders.sort();
        folders
    };
    until(ui, app, |_| said().len() >= many);
    said()
}

fn screen(ui: &Ui<Files>) -> String {
    (0..ui.size().h).map(|y| ui.screen().row_text(y) + "\n").collect()
}

fn choose(ui: &mut Ui<Files>, app: &mut Files, word: &str) {
    let (x, y) = at(ui, app, word);
    click(ui, app, x, y);
    frames(ui, app);
}

fn menu_on(ui: &mut Ui<Files>, app: &mut Files, word: &str) {
    frames(ui, app);
    let (x, y) = at(ui, app, word);
    right_click(ui, app, x, y);
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

#[test]
fn a_folder_opens_in_a_window_from_its_menu_and_the_shown_one_by_its_key() {
    let (mut ui, mut app, home) = window("windows-menu");
    let odd = home.join("it's \"a\" $box");
    std::fs::create_dir(&odd).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    let bin = terminal(&mut app, &home, "hyq", "");

    menu_on(&mut ui, &mut app, "it's");
    choose(&mut ui, &mut app, "Open in new window");
    assert_eq!(asked(&mut ui, &mut app, &bin, 1), [text(&odd)]);

    let ctrl_n = KeyEvent { ch: '\x0e', ctrl: true, ..KeyEvent::of(Key::Char) };
    ui.dispatch_key(&mut app, &ctrl_n);
    assert_eq!(asked(&mut ui, &mut app, &bin, 2), [text(&home), text(&odd)]);
}

#[test]
fn a_window_is_of_the_program_that_was_started() {
    let (mut ui, mut app, home) = window("windows-kept");
    let bin = terminal(&mut app, &home, "hyq", "");
    app.env.program = home.join("as started");
    app.update(&mut ui, Msg::NewWindow(vec![home.clone()]));
    asked(&mut ui, &mut app, &bin, 1);
    let said = std::fs::read_dir(&bin).unwrap().flatten().map(|file| file.path());
    let words: String = said.filter_map(|path| std::fs::read_to_string(path).ok()).collect();
    let run = format!("{}\n--at\n", text(&app.env.program));
    assert!(words.contains(&run), "{words}");
}

#[test]
fn the_sidebar_and_the_path_offer_it_too() {
    let (mut ui, mut app, home) = window("windows-places");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    let bin = terminal(&mut app, &home, "hyq", "");
    app.open(&mut ui, home.join("box"));
    until(&mut ui, &mut app, |app| app.listing().len() == 0);

    // the part of the path that leads home, then the sidebar's entry
    frames(&mut ui, &mut app);
    let row = ui.screen().row_text(1);
    let from = row.find("Home ›").expect("a path");
    let x = row[..from].chars().count() as i32;
    right_click(&mut ui, &mut app, x, 1);
    choose(&mut ui, &mut app, "Open in new window");
    assert_eq!(asked(&mut ui, &mut app, &bin, 1), [text(&home)]);
    menu_on(&mut ui, &mut app, "⌂");
    choose(&mut ui, &mut app, "Open in new window");
    assert_eq!(asked(&mut ui, &mut app, &bin, 2).len(), 2);
}

#[test]
fn what_is_found_in_a_marked_folder_is_still_a_row_of_its_own() {
    let (mut ui, mut app, home) = window("windows-found");
    std::fs::create_dir_all(home.join("reef/reef-in")).unwrap();
    std::fs::write(home.join("reef/reef-file"), "x").unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    let bin = terminal(&mut app, &home, "hyq", "");
    app.open_find(&mut ui, Within::Names);
    app.find_text("reef".to_owned());
    until(&mut ui, &mut app, |app| {
        app.tab().find.as_ref().unwrap().done(app.listing()) && app.listing().len() == 3
    });
    app.listing_mut().pick_all();

    menu_on(&mut ui, &mut app, "reef-in");
    choose(&mut ui, &mut app, "Open in new window");
    assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 1, "one of the rows is a file");

    key(&mut ui, &mut app, Key::Escape);
    let shown = app.listing().shown.clone().unwrap();
    let file = home.join("reef/reef-file");
    let row = shown.iter().position(|entry| shown.path_of(&entry) == file).unwrap();
    app.listing_mut().take(row, Take::Toggle);
    menu_on(&mut ui, &mut app, "reef-in");
    choose(&mut ui, &mut app, "Open in new window");
    let both = [text(&home.join("reef")), text(&home.join("reef/reef-in"))];
    assert_eq!(asked(&mut ui, &mut app, &bin, 2), both);
}

#[test]
fn more_than_five_at_once_are_asked_about() {
    let (mut ui, mut app, home) = window("windows-many");
    let bin = terminal(&mut app, &home, "hyq", "");
    let folders: Vec<PathBuf> = (0..6).map(|n| home.join(format!("f{n}"))).collect();
    app.update(&mut ui, Msg::NewWindow(folders.clone()));
    frames(&mut ui, &mut app);
    assert!(screen(&ui).contains("Open 6 windows?"), "{}", screen(&ui));
    key(&mut ui, &mut app, Key::Enter);
    frames(&mut ui, &mut app);
    assert!(!screen(&ui).contains("Open 6 windows?"));
    assert!(std::fs::read_dir(&bin).unwrap().count() == 1, "Enter is Cancel");

    app.update(&mut ui, Msg::NewWindow(folders.clone()));
    choose(&mut ui, &mut app, "Open them");
    let want: Vec<String> = folders.iter().map(|folder| text(folder)).collect();
    assert_eq!(asked(&mut ui, &mut app, &bin, 6), want);
}

#[test]
fn a_window_that_can_not_be_had_is_said() {
    let (mut ui, mut app, home) = window("windows-none");
    app.env.desktop.path = Vec::new();
    app.update(&mut ui, Msg::NewWindow(vec![home.clone()]));
    frames(&mut ui, &mut app);
    assert!(screen(&ui).contains("No new window: no terminal found"), "{}", screen(&ui));

    let (mut ui, mut app, home) = window("windows-broken");
    terminal(&mut app, &home, "hyq", "exit 3");
    app.update(&mut ui, Msg::NewWindow(vec![home.clone()]));
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !screen(&ui).contains("hyq failed") {
        assert!(std::time::Instant::now() < limit, "{}", screen(&ui));
        ui.turn(&mut app);
        frames(&mut ui, &mut app);
    }
}

#[test]
fn a_window_told_to_be_in_an_archive_shows_what_is_in_it() {
    let (_, _, home) = window("windows-archive");
    let from = home.parent().unwrap().join("from");
    std::fs::create_dir_all(from.join("d")).unwrap();
    std::fs::write(from.join("d/f"), "x").unwrap();
    let zip = home.join("pack.zip");
    let made = Command::new("bsdtar").arg("-acf").arg(&zip).arg("-C").arg(&from).arg("d").status();
    assert!(made.unwrap().success());
    let mut ui = Ui::new(100, 30);
    let env = super::super::tests::env_at(home.parent().unwrap());
    let mut app = build(&mut ui, env, super::super::start::Begin::Asked(zip.join("d")));
    until(&mut ui, &mut app, |app| app.listing().len() == 1);
    assert!(app.in_archive());
}
