//! Escape closes what is open, one thing a press, and then goes back through the folders.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use qxtui::core::Ui;
use qxtui::terminal::{Key, KeyEvent, KeyKind, MouseKind};

use super::Files;
use super::tests::{at, key, press, until, window};

/// A window that has gone from its home into `box`, where three files lie.
fn inside_box(test: &str) -> (Ui<Files>, Files, PathBuf) {
    let (mut ui, mut app, home) = window(test);
    for name in ["ant", "apt", "bee"] {
        std::fs::write(home.join("box").join(name), name).unwrap();
    }
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    key(&mut ui, &mut app, Key::Enter);
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    assert_eq!(app.tab().folder.path(), home.join("box"));
    (ui, app, home)
}

fn typed(ui: &mut Ui<Files>, app: &mut Files, text: &str) {
    for ch in text.chars() {
        press(ui, app, ch, false);
        ui.frame(app, &mut Vec::new());
    }
}

/// The folder's filter, asked for and confirmed.
fn narrow(ui: &mut Ui<Files>, app: &mut Files, words: &str) {
    press(ui, app, 'f', true);
    ui.frame(app, &mut Vec::new());
    typed(ui, app, words);
    key(ui, app, Key::Enter);
}

fn escape(ui: &mut Ui<Files>, app: &mut Files) {
    key(ui, app, Key::Escape);
}

fn shows(ui: &mut Ui<Files>, app: &mut Files, text: &str) -> bool {
    ui.frame(app, &mut Vec::new());
    (0..30).any(|y| ui.screen().row_text(y).contains(text))
}

/// The same, waiting for it: news and the frame that lays it out come in their own time.
fn wait_for(ui: &mut Ui<Files>, app: &mut Files, text: &str) {
    let limit = Instant::now() + Duration::from_secs(5);
    while !shows(ui, app, text) {
        assert!(Instant::now() < limit, "never showed: {text}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn filtered(app: &Files) -> &str {
    &app.listing().look.filter
}

fn here(app: &Files) -> &Path {
    app.tab().folder.path()
}

#[test]
fn each_press_closes_one_thing_and_then_goes_back() {
    let (mut ui, mut app, home) = inside_box("escape-order");
    narrow(&mut ui, &mut app, "a");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    press(&mut ui, &mut app, 'm', false);
    press(&mut ui, &mut app, 'l', true);
    assert!(shows(&mut ui, &mut app, "home/box") && app.writing.is_some());

    escape(&mut ui, &mut app);
    assert!(!shows(&mut ui, &mut app, "home/box") && app.writing.is_none());
    assert_eq!((filtered(&app), app.listing().marked()), ("a", true));

    escape(&mut ui, &mut app);
    assert_eq!((filtered(&app), app.listing().marked()), ("", true));
    assert_eq!(here(&app), home.join("box"));

    escape(&mut ui, &mut app);
    assert!(!app.listing().marked());
    assert_eq!(here(&app), home.join("box"));

    escape(&mut ui, &mut app);
    assert_eq!(here(&app), home);

    // back, not up: it is what went before that comes forward again
    let forward = KeyEvent { alt: true, ..KeyEvent::of(Key::Right) };
    ui.dispatch_key(&mut app, &forward);
    ui.frame(&mut app, &mut Vec::new());
    assert_eq!(here(&app), home.join("box"));
}

#[test]
fn the_menu_and_the_viewer_close_before_the_marks_under_them() {
    let (mut ui, mut app, home) = inside_box("escape-over");
    press(&mut ui, &mut app, 'm', false);

    wait_for(&mut ui, &mut app, "ant");
    let row = at(&mut ui, &mut app, "ant");
    for kind in [MouseKind::Press, MouseKind::Release] {
        let event = qxtui::terminal::MouseEvent {
            x: row.0,
            y: row.1,
            button: 2,
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        ui.dispatch_mouse(&mut app, &event);
        ui.turn(&mut app);
    }
    wait_for(&mut ui, &mut app, "Open with");
    escape(&mut ui, &mut app);
    assert!(!shows(&mut ui, &mut app, "Open with"));
    assert!(app.listing().marked());

    key(&mut ui, &mut app, Key::Space);
    until(&mut ui, &mut app, |app| app.open.is_some());
    escape(&mut ui, &mut app);
    until(&mut ui, &mut app, |app| app.open.is_none());
    assert!(app.listing().marked());
    assert_eq!(here(&app), home.join("box"));
}

#[test]
fn a_search_closes_and_leaves_the_filter_it_was_opened_over() {
    let (mut ui, mut app, home) = inside_box("escape-search");
    narrow(&mut ui, &mut app, "a");
    press(&mut ui, &mut app, 's', false);
    ui.frame(&mut app, &mut Vec::new());
    typed(&mut ui, &mut app, "bee");
    assert!(app.tab().find.is_some());

    escape(&mut ui, &mut app);
    assert!(app.tab().find.is_none());
    assert_eq!((filtered(&app), here(&app)), ("a", home.join("box").as_path()));

    escape(&mut ui, &mut app);
    assert_eq!((filtered(&app), here(&app)), ("", home.join("box").as_path()));
}

#[test]
fn a_range_being_marked_is_dropped_before_going_back() {
    let (mut ui, mut app, home) = inside_box("escape-range");
    press(&mut ui, &mut app, 'V', false);
    press(&mut ui, &mut app, 'j', false);
    assert!(app.listing().marked());
    escape(&mut ui, &mut app);
    assert!(!app.listing().marked());
    assert_eq!(here(&app), home.join("box"));
}

#[test]
fn giving_up_on_a_new_filter_keeps_the_one_before() {
    let (mut ui, mut app, _) = inside_box("escape-refilter");
    narrow(&mut ui, &mut app, "a");
    press(&mut ui, &mut app, 'f', true);
    ui.frame(&mut app, &mut Vec::new());
    typed(&mut ui, &mut app, "n");
    assert_eq!(filtered(&app), "an");
    escape(&mut ui, &mut app);
    assert_eq!(filtered(&app), "a");
}

#[test]
fn a_filter_emptied_and_confirmed_stays_away() {
    let (mut ui, mut app, _) = inside_box("escape-emptied");
    narrow(&mut ui, &mut app, "a");
    press(&mut ui, &mut app, 'f', true);
    ui.frame(&mut app, &mut Vec::new());
    key(&mut ui, &mut app, Key::Backspace);
    assert_eq!(filtered(&app), "");
    key(&mut ui, &mut app, Key::Enter);
    assert!(!shows(&mut ui, &mut app, "Find in this folder"));
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    assert_eq!(filtered(&app), "");
}

#[test]
fn disk_use_closes_to_the_list_and_adds_nothing_to_go_back_to() {
    let (mut ui, mut app, home) = inside_box("escape-usage");
    app.show_usage(&mut ui, home.join("box"));
    ui.frame(&mut app, &mut Vec::new());
    assert!(app.tab().usage.is_some());

    escape(&mut ui, &mut app);
    assert!(app.tab().usage.is_none());
    assert_eq!(here(&app), home.join("box"));
    // one press from here is the folder before: no second time through this one
    escape(&mut ui, &mut app);
    assert_eq!(here(&app), home);
}

#[test]
fn at_the_first_place_it_neither_quits_nor_forgets_what_was_cut() {
    let (mut ui, mut app, home) = window("escape-first");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    press(&mut ui, &mut app, 'j', false);
    press(&mut ui, &mut app, 'x', true);
    let cut = HashSet::from([home.join("note")]);
    assert_eq!(app.held, cut);

    for _ in 0..4 {
        escape(&mut ui, &mut app);
    }
    assert_eq!((app.asked_to_quit, here(&app)), (0, home.as_path()));
    assert_eq!(app.held, cut);
    assert!(app.tabs[app.current].back.is_empty() && app.tabs[app.current].forward.is_empty());
}

#[test]
fn a_held_escape_closes_one_thing_only() {
    let (mut ui, mut app, home) = inside_box("escape-held");
    press(&mut ui, &mut app, 'm', false);
    escape(&mut ui, &mut app);
    let held = KeyEvent { kind: KeyKind::Repeat, ..KeyEvent::of(Key::Escape) };
    for _ in 0..3 {
        ui.dispatch_key(&mut app, &held);
        ui.frame(&mut app, &mut Vec::new());
    }
    assert_eq!(here(&app), home.join("box"));
}

#[test]
fn at_a_copy_that_asks_it_passes_over_the_one_file_and_goes_on() {
    let (mut ui, mut app, home) = window("escape-copy");
    std::fs::write(home.join("more"), "more").unwrap();
    std::fs::write(home.join("box/more"), "old").unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    // the one that asks is copied first, so what comes after it shows that the copy went on
    app.held = HashSet::from([home.join("note"), home.join("more")]);
    // the cursor comes up on the first row, the folder
    press(&mut ui, &mut app, 'k', false);
    key(&mut ui, &mut app, Key::Enter);
    until(&mut ui, &mut app, |app| app.listing().len() == 1);
    press(&mut ui, &mut app, 'v', true);
    wait_for(&mut ui, &mut app, "is already there");

    escape(&mut ui, &mut app);
    until(&mut ui, &mut app, |app| app.jobs.is_empty());
    assert_eq!(std::fs::read_to_string(home.join("box/more")).unwrap(), "old");
    assert_eq!(std::fs::read_to_string(home.join("box/note")).unwrap(), "x");
    assert_eq!(here(&app), home.join("box"));
}
