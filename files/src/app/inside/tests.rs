use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use qxtui::core::{App, Ui};
use qxtui::terminal::{Key, MouseKind};

use super::super::tests::{at, carry, key, mouse, press, until, window};
use super::super::{Files, Msg};
use super::*;
use crate::settings;

/// A home with `box/pack.zip`, which holds `top`, `d/f` and `d/g`, and no entry for `d` itself.
fn packed(test: &str) -> (Ui<Files>, Files, PathBuf) {
    let (ui, app, home) = window(test);
    let from = home.parent().unwrap().join("from");
    std::fs::create_dir_all(from.join("d")).unwrap();
    for (name, text) in [("top", "one"), ("d/f", "two"), ("d/g", "three")] {
        std::fs::write(from.join(name), text).unwrap();
    }
    let done = Command::new("bsdtar")
        .arg("-acf")
        .arg(home.join("box/pack.zip"))
        .arg("-C")
        .arg(&from)
        .args(["top", "d/f", "d/g"])
        .status()
        .unwrap();
    assert!(done.success());
    (ui, app, home)
}

fn names(app: &Files) -> Vec<String> {
    let listing = app.listing();
    let entry = |at| listing.entry(at).map(|e| e.name.to_string_lossy().into_owned());
    (0..listing.len()).filter_map(entry).collect()
}

fn lists(ui: &mut Ui<Files>, app: &mut Files, expected: &[&str]) {
    until(ui, app, |app| names(app) == expected);
}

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

/// Goes into the zip from the home folder.
fn inside(ui: &mut Ui<Files>, app: &mut Files, home: &Path) {
    app.open(ui, home.join("box"));
    lists(ui, app, &["pack.zip"]);
    go_to(ui, app, &home.join("box/pack.zip"));
    key(ui, app, Key::Enter);
    lists(ui, app, &["d", "top"]);
}

#[test]
fn an_archive_is_gone_into_and_out_of_like_a_folder() {
    let (mut ui, mut app, home) = packed("app-inside-walk");
    inside(&mut ui, &mut app, &home);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/d"));
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    app.update(&mut ui, Msg::Set(view, "details".to_owned()));
    ui.frame(&mut app, &mut Vec::new());
    let rows =
        (0..30).map(|y| (0..100).map(|x| ui.screen().get(x, y).unwrap().ch()).collect::<String>());
    let text = rows.collect::<String>();
    assert!(text.contains("Modified"), "{text}");
    // the zip has no entry for this folder
    assert!(!text.contains("1970"));
    key(&mut ui, &mut app, Key::Enter);
    lists(&mut ui, &mut app, &["f", "g"]);
    key(&mut ui, &mut app, Key::Backspace);
    lists(&mut ui, &mut app, &["d", "top"]);
    key(&mut ui, &mut app, Key::Backspace);
    lists(&mut ui, &mut app, &["pack.zip"]);
    assert!(!app.in_archive());
}

#[test]
fn what_is_copied_in_an_archive_is_unpacked_where_it_is_pasted() {
    let (mut ui, mut app, home) = packed("app-inside-copy");
    inside(&mut ui, &mut app, &home);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/d"));
    press(&mut ui, &mut app, 'c', true);
    app.open(&mut ui, home.clone());
    until(&mut ui, &mut app, |app| !app.in_archive() && app.listing().len() == 2);
    press(&mut ui, &mut app, 'v', true);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("d/g").exists());
    assert_eq!(std::fs::read_to_string(home.join("d/f")).unwrap(), "two");

    // one file comes without the folders it lay in
    inside(&mut ui, &mut app, &home);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/d"));
    key(&mut ui, &mut app, Key::Enter);
    lists(&mut ui, &mut app, &["f", "g"]);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/d/g"));
    press(&mut ui, &mut app, 'c', true);
    app.open(&mut ui, home.clone());
    until(&mut ui, &mut app, |app| !app.in_archive());
    press(&mut ui, &mut app, 'v', true);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("g").exists());
    assert_eq!(std::fs::read_to_string(home.join("g")).unwrap(), "three");
}

#[test]
fn nothing_in_an_archive_can_be_changed() {
    let (mut ui, mut app, home) = packed("app-inside-kept");
    let before = std::fs::read(home.join("box/pack.zip")).unwrap();
    inside(&mut ui, &mut app, &home);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/top"));
    for letter in ['r', 'a', 'A', 'D', 'X', 'I'] {
        press(&mut ui, &mut app, letter, false);
        ui.frame(&mut app, &mut Vec::new());
    }
    press(&mut ui, &mut app, 'x', true);
    assert!(app.held.is_empty() && app.held_inside.is_none() && app.jobs.is_empty());
    assert!(app.properties.is_none());
    // a window asking for a name would take these keys
    key(&mut ui, &mut app, Key::Backspace);
    lists(&mut ui, &mut app, &["pack.zip"]);
    assert_eq!(std::fs::read(home.join("box/pack.zip")).unwrap(), before);
}

#[test]
fn a_file_of_an_archive_is_taken_out_to_be_looked_at() {
    let (mut ui, mut app, home) = packed("app-inside-view");
    // left by a run that has ended, and by a window that is still open
    let under = home.parent().unwrap().join("cache/inside");
    let (ended, open) = (under.join("4294967295/1"), under.join("1/1"));
    for folder in [&ended, &open] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("top"), "before").unwrap();
        let kept = std::fs::Permissions::from_mode(0o400);
        std::fs::set_permissions(folder.join("top"), kept).unwrap();
    }
    // and by this one, as a second window of it would
    let own = under.join(std::process::id().to_string());
    std::fs::create_dir_all(own.join("1")).unwrap();
    inside(&mut ui, &mut app, &home);
    go_to(&mut ui, &mut app, &home.join("box/pack.zip/top"));
    key(&mut ui, &mut app, Key::Space);
    until(&mut ui, &mut app, |app| app.open.is_some());
    assert_eq!(std::fs::read_to_string(own.join("2/top")).unwrap(), "one");
    assert!(open.join("top").exists() && !ended.exists());
}

#[test]
fn what_is_copied_out_of_an_encrypted_archive_asks_for_the_passphrase() {
    let (mut ui, mut app, home) = window("app-inside-locked");
    let made = Command::new("7z")
        .args(["a", "-tzip", "-psecret", "box/enc.zip", "note"])
        .current_dir(&home)
        .output()
        .unwrap();
    assert!(made.status.success());
    app.open(&mut ui, home.join("box/enc.zip"));
    lists(&mut ui, &mut app, &["note"]);
    go_to(&mut ui, &mut app, &home.join("box/enc.zip/note"));
    press(&mut ui, &mut app, 'c', true);
    app.open(&mut ui, home.join("box"));
    lists(&mut ui, &mut app, &["enc.zip"]);
    press(&mut ui, &mut app, 'v', true);
    until(&mut ui, &mut app, |app| app.jobs.is_empty());
    ui.frame(&mut app, &mut Vec::new());
    for ch in "secret".chars() {
        press(&mut ui, &mut app, ch, false);
    }
    key(&mut ui, &mut app, Key::Enter);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/note").exists());
    assert_eq!(std::fs::read_to_string(home.join("box/note")).unwrap(), "x");
}

#[test]
fn a_broken_archive_says_why_it_shows_nothing() {
    let (mut ui, mut app, home) = window("app-inside-broken");
    std::fs::write(home.join("box/bad.zip"), "no zip at all").unwrap();
    app.open(&mut ui, home.join("box/bad.zip"));
    until(&mut ui, &mut app, |app| {
        app.tab().shelf.as_ref().is_some_and(|shelf| shelf.failed.is_some())
    });
    ui.frame(&mut app, &mut Vec::new());
    let said: String = (0..30).map(|y| ui.screen().row_text(y) + "\n").collect();
    assert!(said.contains("This archive cannot be read"), "{said}");
}

#[test]
fn only_what_holds_files_is_looked_into() {
    for name in ["a.zip", "a.TAR.GZ", "a.7z"] {
        assert!(browsable(Path::new(name)), "{name}");
    }
    for name in ["a.gz", "a.txt", "zip"] {
        assert!(!browsable(Path::new(name)), "{name}");
    }
}

#[test]
fn what_is_dragged_out_of_an_archive_is_unpacked_and_nothing_is_dropped_into_one() {
    let (mut ui, mut app, home) = packed("app-inside-drag");
    inside(&mut ui, &mut app, &home);
    // onto a folder of the archive: said, and not done
    let folder = at(&mut ui, &mut app, " d ");
    let folder = (folder.0 + 1, folder.1);
    carry(&mut ui, &mut app, "top", folder, false);
    assert!(ui.screen().row_text(29).contains(ONLY_LOOKED_INTO));
    mouse(&mut ui, &mut app, MouseKind::Release, folder, false);
    assert!(app.jobs.is_empty());
    // onto the folder the archive is in, in the line of where we are: moved by no key
    let onto = at(&mut ui, &mut app, "box");
    carry(&mut ui, &mut app, "top", onto, false);
    assert!(ui.screen().row_text(29).contains("Copy top to box"));
    mouse(&mut ui, &mut app, MouseKind::Release, onto, false);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/top").exists());
    assert_eq!(std::fs::read_to_string(home.join("box/top")).unwrap(), "one");
}

#[test]
fn a_folder_of_an_archive_is_no_bookmark() {
    let (mut ui, mut app, home) = packed("app-inside-mark");
    inside(&mut ui, &mut app, &home);
    app.mark(&mut ui, &home.join("box"));
    app.changed(&mut ui);
    ui.frame(&mut app, &mut Vec::new());
    let head = at(&mut ui, &mut app, "BOOKMARKS");
    let folder = at(&mut ui, &mut app, " d ");
    mouse(&mut ui, &mut app, MouseKind::Press, (folder.0 + 1, folder.1), false);
    mouse(&mut ui, &mut app, MouseKind::Motion, (folder.0 + 2, folder.1), false);
    mouse(&mut ui, &mut app, MouseKind::Motion, head, false);
    mouse(&mut ui, &mut app, MouseKind::Release, head, false);
    assert_eq!(app.marks.len(), 1);
}

#[test]
fn an_archive_that_hides_its_names_asks_for_the_passphrase() {
    let (mut ui, mut app, home) = window("app-inside-sealed");
    let made = Command::new("7z")
        .args(["a", "-psecret", "-mhe=on", "box/h.7z", "note"])
        .current_dir(&home)
        .output()
        .unwrap();
    assert!(made.status.success());
    app.open(&mut ui, home.join("box/h.7z"));
    until(&mut ui, &mut app, |app| {
        app.tab().shelf.as_ref().is_some_and(|shelf| shelf.failed.is_some())
    });
    for word in ["guess", "secret"] {
        until(&mut ui, &mut app, |app| app.keys.is_empty());
        ui.frame(&mut app, &mut Vec::new());
        for ch in word.chars() {
            press(&mut ui, &mut app, ch, false);
        }
        key(&mut ui, &mut app, Key::Enter);
    }
    lists(&mut ui, &mut app, &["note"]);
    go_to(&mut ui, &mut app, &home.join("box/h.7z/note"));
    key(&mut ui, &mut app, Key::Space);
    until(&mut ui, &mut app, |app| app.open.is_some());
}

#[test]
fn a_gallery_in_an_archive_draws_each_row_large_from_what_the_listing_says() {
    let (mut ui, mut app, home) = packed("app-inside-gallery");
    inside(&mut ui, &mut app, &home);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    app.update(&mut ui, Msg::Set(view, "gallery".to_owned()));
    for (row, words) in [("d", "A folder"), ("top", "No preview inside an archive")] {
        match row {
            "d" => go_to(&mut ui, &mut app, &home.join("box/pack.zip/d")),
            _ => {
                key(&mut ui, &mut app, Key::Right);
            }
        }
        assert_eq!(app.listing().targets(), [home.join("box/pack.zip").join(row)]);
        ui.frame(&mut app, &mut Vec::new());
        let rows = (0..30)
            .map(|y| (0..100).map(|x| ui.screen().get(x, y).unwrap().ch()).collect::<String>());
        let text = rows.collect::<Vec<_>>().join("\n");
        assert!(text.contains(words), "{text}");
        // the size and date of its row, and no size for a folder
        assert_eq!(text.contains("3 B · "), row == "top", "{text}");
    }
}
