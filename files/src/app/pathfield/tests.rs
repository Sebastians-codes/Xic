use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use qxtui::core::Ui;
use qxtui::terminal::{HeadlessHandle, Key, KeyEvent};

use super::super::Files;
use super::super::tests::{cell_of, click, dropping, frames, key, press, two_halves, until};
use super::meant;

fn here(app: &Files) -> &Path {
    app.tab().folder.path()
}

/// What the field says, and what of it is selected.
fn said(ui: &Ui<Files>, app: &Files) -> Option<(String, String)> {
    let field = ui.get(app.writing.as_ref()?.field)?;
    Some((field.text().to_owned(), field.selected_text().unwrap_or("").to_owned()))
}

fn typed(ui: &mut Ui<Files>, app: &mut Files, text: &str) {
    for ch in text.chars() {
        press(ui, app, ch, false);
        ui.frame(app, &mut Vec::new());
    }
}

fn paste(ui: &mut Ui<Files>, app: &mut Files, input: &HeadlessHandle, text: &str) {
    input.input(format!("\x1b[200~{text}\x1b[201~").as_bytes());
    ui.turn(app);
}

/// Nothing comes of it: time for the disk to have answered, and the window to have gone.
fn stays_at(ui: &mut Ui<Files>, app: &mut Files, folder: &Path) {
    let limit = Instant::now() + Duration::from_millis(150);
    while Instant::now() < limit {
        ui.frame(app, &mut Vec::new());
        assert_eq!(here(app), folder);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn is_at(ui: &mut Ui<Files>, app: &mut Files, folder: &Path) {
    until(ui, app, |app| here(app) == folder && app.writing.is_none());
    frames(ui, app);
}

/// Clicks a row of the field's menu, opened on the field.
fn from_menu(ui: &mut Ui<Files>, app: &mut Files, input: &HeadlessHandle, row: &str) {
    for end in ['M', 'm'] {
        input.input(format!("\x1b[<2;40;2{end}").as_bytes());
        ui.turn(app);
    }
    let (x, y) = cell_of(ui, app, row);
    click(ui, app, x as i32, y as i32);
}

#[test]
fn the_path_is_written_over_from_a_click_beside_it_on_its_end_or_by_key() {
    let (mut ui, mut app, home, _, _) = dropping("path-open");
    let whole = home.to_string_lossy().into_owned();
    let own = cell_of(&mut ui, &mut app, "↑");
    let end = (own.0 as i32 + 7, own.1 as i32);
    for way in 0..3 {
        match way {
            0 => click(&mut ui, &mut app, 60, 1),
            1 => click(&mut ui, &mut app, end.0, end.1),
            _ => press(&mut ui, &mut app, 'l', true),
        }
        frames(&mut ui, &mut app);
        assert_eq!(said(&ui, &app), Some((whole.clone(), whole.clone())), "{way}");
        // the buttons are where they were, and the field is between them
        assert_eq!(cell_of(&mut ui, &mut app, "↑"), own);
        assert!(ui.screen().row_text(1).contains("/home"));
        key(&mut ui, &mut app, Key::Escape);
        assert!(app.writing.is_none() && ui.focused() == Some(app.pane().raw()));
        assert!(ui.screen().row_text(1).contains("Home"));
    }
}

#[test]
fn a_typed_path_waits_for_enter_and_one_that_is_not_there_stays_to_be_put_right() {
    let (mut ui, mut app, home, _, _) = dropping("path-typed");
    press(&mut ui, &mut app, 'l', true);
    typed(&mut ui, &mut app, "box");
    stays_at(&mut ui, &mut app, &home);
    typed(&mut ui, &mut app, "es");
    key(&mut ui, &mut app, Key::Enter);
    cell_of(&mut ui, &mut app, "boxes");
    stays_at(&mut ui, &mut app, &home);
    assert_eq!(said(&ui, &app).unwrap().0, "boxes");
    cell_of(&mut ui, &mut app, "No such file");

    for _ in 0..2 {
        key(&mut ui, &mut app, Key::Backspace);
    }
    key(&mut ui, &mut app, Key::Enter);
    is_at(&mut ui, &mut app, &home.join("box"));
    assert_eq!(ui.focused(), Some(app.pane().raw()));
}

#[test]
fn a_pasted_path_is_gone_to_at_once_and_nothing_is_copied() {
    let (mut ui, mut app, home, from, input) = dropping("path-paste");
    press(&mut ui, &mut app, 'l', true);
    paste(&mut ui, &mut app, &input, &format!("{}\n", from.display()));
    is_at(&mut ui, &mut app, &from);

    // one that only loses its end is no less a paste, nor is an address or a quoted one
    std::fs::create_dir_all(home.join("box/a b")).unwrap();
    let deep = home.join("box/a b");
    for (text, to) in [
        (format!("'{}'", deep.display()), &deep),
        (home.join("box").display().to_string(), &home.join("box")),
        (format!("file://{}/box/a%20b", home.display()), &deep),
        ("~".to_owned(), &home),
    ] {
        press(&mut ui, &mut app, 'l', true);
        paste(&mut ui, &mut app, &input, &text);
        is_at(&mut ui, &mut app, to);
    }

    // a file: its folder, with the cursor on it
    press(&mut ui, &mut app, 'l', true);
    paste(&mut ui, &mut app, &input, &from.join("c").display().to_string());
    is_at(&mut ui, &mut app, &from);
    until(&mut ui, &mut app, |app| app.here().is_some_and(|(path, _)| path == from.join("c")));

    assert!(app.jobs.is_empty() && !home.join("from").exists() && !home.join("c").exists());
}

#[test]
fn a_path_pasted_into_the_field_is_no_drop_where_the_pointer_is() {
    let (mut ui, mut app, home, from, input) = dropping("path-paste-pointer");
    let (x, y) = cell_of(&mut ui, &mut app, "box");
    press(&mut ui, &mut app, 'l', true);
    input.input(b"\x1b[<35;100;30M");
    ui.turn(&mut app);
    input.point_at(Some(qxtui::Point::new(x as i32, y as i32)));
    paste(&mut ui, &mut app, &input, &from.display().to_string());
    is_at(&mut ui, &mut app, &from);
    assert!(app.jobs.is_empty() && !home.join("box/from").exists());
}

#[test]
fn the_field_s_own_paste_goes_there_and_its_cut_does_not() {
    let (mut ui, mut app, home, from, input) = dropping("path-menu");
    let clipboard = from.display().to_string();
    ui.set_clipboard(|_| {}, move || Some(clipboard.clone()));
    press(&mut ui, &mut app, 'l', true);
    frames(&mut ui, &mut app);
    from_menu(&mut ui, &mut app, &input, "paste");
    is_at(&mut ui, &mut app, &from);

    press(&mut ui, &mut app, 'l', true);
    press(&mut ui, &mut app, 'v', true);
    // already there
    is_at(&mut ui, &mut app, &from);

    // what a cut leaves is a folder too, and was not asked for
    press(&mut ui, &mut app, 'l', true);
    key(&mut ui, &mut app, Key::End);
    for _ in 0.."/from".len() {
        let left = KeyEvent { shift: true, ..KeyEvent::of(Key::Left) };
        ui.dispatch_key(&mut app, &left);
    }
    frames(&mut ui, &mut app);
    assert_eq!(said(&ui, &app).unwrap().1, "/from");
    from_menu(&mut ui, &mut app, &input, "cut");
    let parent = home.parent().unwrap();
    assert_eq!(said(&ui, &app).unwrap().0, parent.to_string_lossy());
    stays_at(&mut ui, &mut app, &from);
}

#[test]
fn the_parts_come_back_when_the_keys_or_the_window_go_elsewhere() {
    let (mut ui, mut app, home, _, _) = dropping("path-left");
    press(&mut ui, &mut app, 'l', true);
    frames(&mut ui, &mut app);
    let (x, y) = cell_of(&mut ui, &mut app, "note");
    click(&mut ui, &mut app, x as i32, y as i32);
    assert!(app.writing.is_none() && ui.focused() == Some(app.pane().raw()));

    press(&mut ui, &mut app, 'l', true);
    app.open(&mut ui, home.join("box"));
    app.changed(&mut ui);
    assert!(app.writing.is_none());
    is_at(&mut ui, &mut app, &home.join("box"));

    // what was being looked for is not gone to once the field is left
    press(&mut ui, &mut app, 'l', true);
    typed(&mut ui, &mut app, "..");
    ui.dispatch_key(&mut app, &KeyEvent::of(Key::Enter));
    app.stop_writing(&mut ui);
    stays_at(&mut ui, &mut app, &home.join("box"));
    // nor once it says something else
    press(&mut ui, &mut app, 'l', true);
    typed(&mut ui, &mut app, "..");
    ui.dispatch_key(&mut app, &KeyEvent::of(Key::Enter));
    press(&mut ui, &mut app, 'x', false);
    app.went(&mut ui, &home.join("box/.."), Ok((home.clone(), true)));
    stays_at(&mut ui, &mut app, &home.join("box"));
    assert_eq!(said(&ui, &app).unwrap().0, "..x");
}

#[test]
fn each_half_s_own_path_is_written_in() {
    let (mut ui, mut app, home) = two_halves("path-halves");
    press(&mut ui, &mut app, 'l', true);
    frames(&mut ui, &mut app);
    let writing = app.writing.as_ref().unwrap();
    assert_eq!(writing.bar, app.panes.path[1]);
    let (bar, field) = (ui.rect(writing.bar), ui.rect(writing.field));
    assert!(field.x > bar.x && field.w > 0 && field.right() <= bar.right(), "{field:?} {bar:?}");
    assert_eq!((field.y, field.h), (bar.y, 1));

    // the other half's, which a press takes into use first
    let other = ui.rect(app.panes.path[0]);
    click(&mut ui, &mut app, other.x + field.x - bar.x + 9, other.y);
    let writing = app.writing.as_ref().unwrap();
    assert_eq!(writing.bar, app.panes.path[0]);
    typed(&mut ui, &mut app, "box");
    key(&mut ui, &mut app, Key::Enter);
    is_at(&mut ui, &mut app, &home.join("box"));
    assert!(!app.sides().right);
}

#[test]
fn the_field_keeps_to_its_room_as_the_buttons_change() {
    let (mut ui, mut app, _, _, _) = dropping("path-room");
    press(&mut ui, &mut app, 'l', true);
    frames(&mut ui, &mut app);
    let field = app.writing.as_ref().unwrap().field;
    let wide = ui.rect(field);
    // the grid has two buttons more
    app.toggle_grid();
    app.changed(&mut ui);
    frames(&mut ui, &mut app);
    let narrow = ui.rect(field);
    assert_eq!((narrow.x, narrow.w), (wide.x, wide.w - 7));
}

#[test]
fn a_path_is_meant_as_it_is_written() {
    let (home, folder) = (Path::new("/h"), Path::new("/f/g"));
    for (text, path) in [
        ("/a/b", "/a/b"),
        (" /a b", "/a b"),
        ("~/x", "/h/x"),
        ("sub", "/f/g/sub"),
        ("\"/a b\"", "/a b"),
        ("'~/x'", "/h/x"),
        ("file:///a%20b", "/a b"),
        ("/a%20b", "/a%20b"),
        ("it's", "/f/g/it's"),
        ("'", "/f/g/'"),
    ] {
        assert_eq!(meant(text, home, folder), PathBuf::from(path), "{text}");
    }
}
