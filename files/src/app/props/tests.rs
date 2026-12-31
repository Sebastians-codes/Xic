use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use qxtui::core::Ui;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};

use super::super::Files;
use super::super::tests::{key, press, until, window};
use super::*;

fn screen(ui: &Ui<Files>) -> String {
    (0..30).map(|y| ui.screen().row_text(y) + "\n").collect()
}

fn alt_enter(ui: &mut Ui<Files>, app: &mut Files) {
    ui.dispatch_key(app, &KeyEvent { alt: true, ..KeyEvent::of(Key::Enter) });
    ui.frame(app, &mut Vec::new());
}

/// Puts the cursor on `path`, wherever the view has it.
fn go_to(ui: &mut Ui<Files>, app: &mut Files, path: &Path) {
    for at in 0..app.listing().len() {
        app.listing_mut().point(at);
        if app.listing().targets() == [path] {
            break;
        }
    }
    assert_eq!(app.listing().targets(), [path]);
    ui.frame(app, &mut Vec::new());
}

/// Waits for the window to have looked everything up, and gives a row of it.
fn row(ui: &mut Ui<Files>, app: &mut Files, label: &str) -> Option<String> {
    until(ui, app, |app| {
        app.properties.as_ref().is_some_and(|shown| !shown.counting && !shown.rows.is_empty())
    });
    let lines = app.properties.as_ref().unwrap().lines();
    lines.into_iter().find(|(said, _)| *said == label).map(|(_, value)| value)
}

#[test]
fn a_folder_is_added_up_with_what_it_holds() {
    let (mut ui, mut app, home) = window("app-props-folder");
    std::fs::create_dir(home.join("box/sub")).unwrap();
    std::fs::write(home.join("box/a"), vec![0; 1000]).unwrap();
    std::fs::write(home.join("box/sub/b"), vec![0; 500]).unwrap();
    // a second name for a file, and a link, which is not followed
    std::fs::hard_link(home.join("box/a"), home.join("box/sub/a-again")).unwrap();
    symlink("sub", home.join("box/to-sub")).unwrap();
    std::fs::set_permissions(home.join("box"), PermissionsExt::from_mode(0o750)).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    key(&mut ui, &mut app, Key::Home);

    alt_enter(&mut ui, &mut app);
    let size = row(&mut ui, &mut app, "Size").unwrap();
    assert!(size.ends_with("(1 503 bytes)"), "{size}");
    assert_eq!(row(&mut ui, &mut app, "Holds").unwrap(), "3 files, 1 folder");
    assert_eq!(row(&mut ui, &mut app, "Kind").unwrap(), "Folder");
    assert_eq!(row(&mut ui, &mut app, "Where").unwrap(), home.display().to_string());
    assert_eq!(row(&mut ui, &mut app, "Rights").unwrap(), "rwxr-x---  750");
    assert!(row(&mut ui, &mut app, "Modified").is_some());
    assert_eq!(row(&mut ui, &mut app, "Opens with"), None);
    ui.frame(&mut app, &mut Vec::new());
    let said = screen(&ui);
    assert!(said.contains("Properties of “box”") && said.contains("3 files, 1 folder"), "{said}");

    key(&mut ui, &mut app, Key::Escape);
    until(&mut ui, &mut app, |app| app.properties.is_none());
}

#[test]
fn several_are_added_up_and_say_where_they_differ() {
    let (mut ui, mut app, home) = window("app-props-several");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    press(&mut ui, &mut app, 'a', true);
    ui.frame(&mut app, &mut Vec::new());

    alt_enter(&mut ui, &mut app);
    assert_eq!(row(&mut ui, &mut app, "Name").unwrap(), "2 items");
    assert_eq!(row(&mut ui, &mut app, "Kind").unwrap(), "Mixed");
    assert_eq!(row(&mut ui, &mut app, "Holds").unwrap(), "1 file, 1 folder");
    assert_eq!(row(&mut ui, &mut app, "Where").unwrap(), home.display().to_string());
    assert_eq!(row(&mut ui, &mut app, "Modified"), None);
}

#[test]
fn a_link_says_where_it_leads_and_a_file_what_opens_it() {
    let (mut ui, mut app, home) = window("app-props-link");
    symlink("gone", home.join("a-link")).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 3);
    go_to(&mut ui, &mut app, &home.join("a-link"));

    alt_enter(&mut ui, &mut app);
    assert_eq!(row(&mut ui, &mut app, "Kind").unwrap(), "Broken link");
    assert_eq!(row(&mut ui, &mut app, "Links to").unwrap(), "gone  (nothing there)");
    assert_eq!(row(&mut ui, &mut app, "Rights"), None);
    key(&mut ui, &mut app, Key::Escape);

    go_to(&mut ui, &mut app, &home.join("note"));
    alt_enter(&mut ui, &mut app);
    // no program is installed in the test's folders
    assert_eq!(row(&mut ui, &mut app, "Opens with").unwrap(), "No program");
    assert_eq!(row(&mut ui, &mut app, "Holds"), None);
}

/// Clicks where the screen first says `words`.
fn click(ui: &mut Ui<Files>, app: &mut Files, words: &str) {
    ui.frame(app, &mut Vec::new());
    let (x, y) = (0..30)
        .find_map(|y| {
            let row = ui.screen().row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as i32, y))
        })
        .unwrap();
    for kind in [MouseKind::Press, MouseKind::Release] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
    }
    ui.frame(app, &mut Vec::new());
}

#[test]
fn the_window_leads_on_to_the_permissions() {
    let (mut ui, mut app, home) = window("app-props-on");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    go_to(&mut ui, &mut app, &home.join("note"));
    alt_enter(&mut ui, &mut app);
    row(&mut ui, &mut app, "Name");

    click(&mut ui, &mut app, "Permissions…");
    until(&mut ui, &mut app, |app| app.properties.is_none());
    ui.frame(&mut app, &mut Vec::new());
    let said = screen(&ui);
    assert!(said.contains("Permissions of"), "{said}");
}

/// hyq keeps Alt+Enter for itself, so there is a plain key too.
#[test]
fn a_plain_key_opens_it_as_well() {
    let (mut ui, mut app, home) = window("app-props-key");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    go_to(&mut ui, &mut app, &home.join("note"));
    press(&mut ui, &mut app, 'I', false);
    assert_eq!(row(&mut ui, &mut app, "Name").unwrap(), "note");
}

#[test]
fn numbers_and_rights_are_said_as_read() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_234_567), "1 234 567");
    assert_eq!(rights(0o100_644), "rw-r--r--  644");
    assert_eq!(rights(0o104_755), "rwxr-xr-x  4755");
    assert_eq!(name_of("root:x:0:0::/root:/bin/sh\nme:x:1000:1000::/h:/bin/sh\n", 1000), "me");
    assert_eq!(name_of("wheel:x:10:me\n", 11), "11");
}
