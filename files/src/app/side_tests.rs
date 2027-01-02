//! The mouse's side buttons go back and forward, from the bytes a terminal sends for them.

use std::path::PathBuf;

use qxtui::Size;
use qxtui::core::Ui;
use qxtui::terminal::{HeadlessHandle, HeadlessTerminal, Key, KeyEvent};

use super::Files;
use super::tests::{at, frames, key, press, two_halves, until, window};
use crate::settings::View as ViewKind;

const BACK: u8 = 128;
const FORWARD: u8 = 129;

fn connect(ui: &mut Ui<Files>) -> HeadlessHandle {
    let terminal = HeadlessTerminal::new(Size::new(100, 30)).unwrap();
    let input = terminal.handle();
    ui.connect(terminal).unwrap();
    input
}

/// The window in `box`, reached from its home.
fn inside_box(test: &str) -> (Ui<Files>, Files, PathBuf, HeadlessHandle) {
    let (mut ui, mut app, home) = window(test);
    std::fs::write(home.join("box/inner"), "words").unwrap();
    let input = connect(&mut ui);
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    key(&mut ui, &mut app, Key::Enter);
    until(&mut ui, &mut app, |app| app.listing().len() == 1);
    frames(&mut ui, &mut app);
    (ui, app, home, input)
}

fn side(ui: &mut Ui<Files>, app: &mut Files, input: &HeadlessHandle, button: u8, at: (i32, i32)) {
    for end in ['M', 'm'] {
        input.input(format!("\x1b[<{button};{};{}{end}", at.0 + 1, at.1 + 1).as_bytes());
        ui.turn(app);
        frames(ui, app);
    }
}

fn folder(app: &Files) -> PathBuf {
    app.tab().folder.path().to_owned()
}

#[test]
fn they_go_back_and_forward_wherever_the_pointer_is_in_every_view() {
    let (mut ui, mut app, home, input) = inside_box("side-views");
    use ViewKind::{Columns, Compact, Details, Gallery, Grid, Tree};
    for view in [Details, Grid, Tree, Columns, Gallery, Compact] {
        app.set_view(view);
        app.changed(&mut ui);
        frames(&mut ui, &mut app);
        let pane = ui.rect(app.pane());
        // the folder, the sidebar, the path above and the line below
        for at in [(pane.x + pane.w / 2, pane.y + pane.h / 2), (2, 3), (50, 1), (50, 29)] {
            side(&mut ui, &mut app, &input, BACK, at);
            assert_eq!(folder(&app), home, "{view:?} {at:?}");
            side(&mut ui, &mut app, &input, FORWARD, at);
            assert_eq!(folder(&app), home.join("box"), "{view:?} {at:?}");
        }
    }
}

#[test]
fn over_the_preview_and_in_the_disk_use_view_they_do_the_same() {
    let (mut ui, mut app, home, input) = inside_box("side-usage");
    press(&mut ui, &mut app, 'i', false);
    frames(&mut ui, &mut app);
    let side_pane = ui.rect(app.panes.side);
    assert!(side_pane.w > 0);
    let at = (side_pane.x + side_pane.w / 2, side_pane.y + 3);
    side(&mut ui, &mut app, &input, BACK, at);
    assert_eq!(folder(&app), home);
    side(&mut ui, &mut app, &input, FORWARD, at);

    app.show_usage(&mut ui, home.join("box"));
    frames(&mut ui, &mut app);
    assert!(app.tab().usage.is_some());
    side(&mut ui, &mut app, &input, BACK, (50, 15));
    assert!(app.tab().usage.is_none());
    side(&mut ui, &mut app, &input, FORWARD, (50, 15));
    assert!(app.tab().usage.is_some());
}

#[test]
fn in_two_halves_the_one_under_the_pointer_moves() {
    let (mut ui, mut app, home) = two_halves("side-two");
    let input = connect(&mut ui);
    frames(&mut ui, &mut app);
    let half = |ui: &Ui<Files>, app: &Files, right: usize| {
        let pane = ui.rect(app.panes.folder[right]);
        (pane.x + pane.w / 2, pane.y + pane.h / 2)
    };
    let (left, right) = (half(&ui, &app, 0), half(&ui, &app, 1));
    // the left half has been nowhere
    side(&mut ui, &mut app, &input, BACK, left);
    assert!(!app.sides().right);
    assert_eq!(folder(&app), home);
    side(&mut ui, &mut app, &input, BACK, right);
    assert!(app.sides().right);
    assert_eq!(folder(&app), home);
    side(&mut ui, &mut app, &input, FORWARD, right);
    assert_eq!(folder(&app), home.join("box"));
    assert_eq!(app.half(false).folder.path(), home);
}

#[test]
fn back_closes_the_viewer_and_nothing_more_and_alt_left_does_the_same() {
    let (mut ui, mut app, home, input) = inside_box("side-viewer");
    for by_key in [false, true] {
        key(&mut ui, &mut app, Key::Enter);
        until(&mut ui, &mut app, |app| app.open.is_some());
        frames(&mut ui, &mut app);
        side(&mut ui, &mut app, &input, FORWARD, (50, 15));
        assert!(app.open.is_some());
        if by_key {
            ui.dispatch_key(&mut app, &KeyEvent { alt: true, ..KeyEvent::of(Key::Left) });
            frames(&mut ui, &mut app);
        } else {
            side(&mut ui, &mut app, &input, BACK, (50, 15));
        }
        until(&mut ui, &mut app, |app| app.open.is_none());
        assert_eq!(folder(&app), home.join("box"), "by key: {by_key}");
        assert_eq!(app.listing().cursor_row(), Some(0));
    }
}

#[test]
fn a_menu_a_dialog_or_a_drag_holds_them_and_a_toast_does_not() {
    let (mut ui, mut app, home, input) = inside_box("side-held");
    let row = at(&mut ui, &mut app, "inner");
    let held = |ui: &mut Ui<Files>, app: &mut Files, what: &str| {
        for button in [BACK, FORWARD] {
            side(ui, app, &input, button, (2, 20));
            side(ui, app, &input, button, row);
            assert_eq!(folder(app), home.join("box"), "{what}");
        }
    };

    app.menu(&mut ui, qxtui::Point::new(row.0, row.1), true, Default::default());
    frames(&mut ui, &mut app);
    assert!(ui.overlay_count() > 0);
    held(&mut ui, &mut app, "menu");
    key(&mut ui, &mut app, Key::Escape);

    press(&mut ui, &mut app, 'f', true);
    frames(&mut ui, &mut app);
    assert!(ui.overlay_count() > 0);
    held(&mut ui, &mut app, "dialog");
    key(&mut ui, &mut app, Key::Escape);

    // the list of commands and the settings
    for (ch, ctrl) in [('p', true), (',', false)] {
        press(&mut ui, &mut app, ch, ctrl);
        frames(&mut ui, &mut app);
        assert!(ui.overlay_count() > 0, "{ch}");
        held(&mut ui, &mut app, &ch.to_string());
        key(&mut ui, &mut app, Key::Escape);
        assert_eq!(ui.overlay_count(), 0, "{ch}");
    }

    // a box drawn from the empty space below the file
    let empty = (row.0, row.1 + 8);
    for (button, end, to) in [(0, 'M', empty), (32, 'M', (row.0 + 10, row.1))] {
        input.input(format!("\x1b[<{button};{};{}{end}", to.0 + 1, to.1 + 1).as_bytes());
        ui.turn(&mut app);
        frames(&mut ui, &mut app);
    }
    assert!(app.boxes());
    held(&mut ui, &mut app, "box");
    input.input(format!("\x1b[<0;{};{}m", row.0 + 11, row.1 + 1).as_bytes());
    ui.turn(&mut app);
    frames(&mut ui, &mut app);

    ui.toast("said");
    frames(&mut ui, &mut app);
    assert!(ui.overlay_count() > 0);
    side(&mut ui, &mut app, &input, BACK, row);
    assert_eq!(folder(&app), home);
}

#[test]
fn a_file_held_while_the_folder_is_left_moves_nothing() {
    for by_key in [false, true] {
        let (mut ui, mut app, home, input) = inside_box(&format!("side-grab-{by_key}"));
        std::fs::create_dir(home.join("zz")).unwrap();
        app.open(&mut ui, home.clone());
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        frames(&mut ui, &mut app);
        let onto = at(&mut ui, &mut app, "zz");
        app.open(&mut ui, home.join("box"));
        until(&mut ui, &mut app, |app| app.listing().len() == 1);
        frames(&mut ui, &mut app);
        let row = at(&mut ui, &mut app, "inner");
        let report = |ui: &mut Ui<Files>, app: &mut Files, button: u8, to: (i32, i32), end| {
            input.input(format!("\x1b[<{button};{};{}{end}", to.0 + 1, to.1 + 1).as_bytes());
            ui.turn(app);
            frames(ui, app);
        };
        report(&mut ui, &mut app, 0, row, 'M');
        if by_key {
            ui.dispatch_key(&mut app, &KeyEvent { alt: true, ..KeyEvent::of(Key::Left) });
        } else {
            side(&mut ui, &mut app, &input, BACK, row);
        }
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        frames(&mut ui, &mut app);
        report(&mut ui, &mut app, 32, onto, 'M');
        assert!(ui.drag().is_none(), "by key: {by_key}");
        report(&mut ui, &mut app, 0, onto, 'm');
        assert_eq!(folder(&app), home, "by key: {by_key}");
        assert!(app.jobs.is_empty());
        assert!(home.join("box/inner").exists() && home.join("note").exists());
    }
}

#[test]
fn a_file_held_while_one_leaves_and_comes_back_is_not_swapped_for_another() {
    for one_click in [false, true] {
        let (mut ui, mut app, home, input) = inside_box(&format!("side-return-{one_click}"));
        std::fs::create_dir(home.join("zz")).unwrap();
        if one_click {
            app.settings.clicks = crate::settings::Clicks::One;
        }
        // home, with `box` ahead
        side(&mut ui, &mut app, &input, BACK, (50, 15));
        until(&mut ui, &mut app, |app| app.listing().len() == 3);
        frames(&mut ui, &mut app);
        let (onto, row) = (at(&mut ui, &mut app, "zz"), at(&mut ui, &mut app, "note"));
        let report = |ui: &mut Ui<Files>, app: &mut Files, button: u8, to: (i32, i32), end| {
            input.input(format!("\x1b[<{button};{};{}{end}", to.0 + 1, to.1 + 1).as_bytes());
            ui.turn(app);
            frames(ui, app);
        };
        for drags in [true, false] {
            report(&mut ui, &mut app, 0, row, 'M');
            side(&mut ui, &mut app, &input, FORWARD, row);
            until(&mut ui, &mut app, |app| app.listing().len() == 1);
            side(&mut ui, &mut app, &input, BACK, row);
            until(&mut ui, &mut app, |app| app.listing().len() == 3);
            frames(&mut ui, &mut app);
            if drags {
                report(&mut ui, &mut app, 32, onto, 'M');
                assert!(ui.drag().is_none(), "one click: {one_click}");
                report(&mut ui, &mut app, 0, onto, 'm');
            } else {
                report(&mut ui, &mut app, 0, row, 'm');
            }
            assert_eq!(folder(&app), home, "one click: {one_click}, drags: {drags}");
            assert!(app.jobs.is_empty());
            assert!(home.join("box/inner").exists() && home.join("note").exists());
        }
    }
}
