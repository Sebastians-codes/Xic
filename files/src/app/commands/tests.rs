use qxtui::core::Ui;
use qxtui::terminal::{Key, KeyEvent};

use super::super::tests::{at, click, frames, key, until, window, window_with};
use super::{Do, ENTRIES, Files, keymap};
use crate::settings::{self, Settings};

fn typed(ui: &mut Ui<Files>, app: &mut Files, ch: char, ctrl: bool) {
    let event = KeyEvent { ch, ctrl, ..KeyEvent::of(Key::Char) };
    ui.dispatch_key(app, &event);
    frames(ui, app);
}

fn screen(ui: &Ui<Files>) -> String {
    (0..ui.size().h).map(|y| ui.screen().row_text(y) + "\n").collect()
}

/// Opens the list, narrows it to `words` and returns the line of the first left.
fn listed(ui: &mut Ui<Files>, app: &mut Files, words: &str) -> String {
    typed(ui, app, '\x10', true);
    for ch in words.chars() {
        typed(ui, app, ch, false);
    }
    screen(ui).lines().find(|line| line.contains('▌')).unwrap_or_default().to_owned()
}

fn hidden_shown(app: &Files) -> bool {
    app.hidden
}

#[test]
fn every_command_has_its_place_and_no_key_means_two_of_them_as_they_come() {
    for keys in [settings::Keys::Files, settings::Keys::Vi] {
        for (enter, space, backspace) in [
            (settings::Enter::Open, settings::Space::Preview, settings::Backspace::Up),
            (settings::Enter::Rename, settings::Space::Mark, settings::Backspace::Back),
        ] {
            let said = Settings { keys, enter, space, backspace, ..Settings::default() };
            let (map, problems) = keymap(&said);
            assert!(problems.is_empty(), "{problems:?}");
            for (at, command) in map.commands().iter().enumerate() {
                assert_eq!(ENTRIES[at].what as usize, at);
                let other: Vec<_> =
                    map.clashes(at).map(|other| &map.commands()[other].name).collect();
                assert!(other.is_empty(), "{keys:?} {enter:?}: {} and {other:?}", command.name);
            }
        }
    }
}

#[test]
fn the_list_shows_each_key_runs_a_command_and_takes_new_ones_that_are_kept() {
    let (mut ui, mut app, home) = window("commands-bind");
    let line = listed(&mut ui, &mut app, "hidden");
    assert!(line.contains("Show or hide hidden files"), "{line}");
    assert!(line.contains('.'), "{line}");
    let before = hidden_shown(&app);
    key(&mut ui, &mut app, Key::Enter);
    frames(&mut ui, &mut app);
    assert_ne!(hidden_shown(&app), before);
    assert!(app.command_list.is_none());

    // Ctrl+E waits for the new key, which the list then shows and the window obeys
    listed(&mut ui, &mut app, "hidden");
    typed(&mut ui, &mut app, '\x05', true);
    assert!(screen(&ui).contains("New key for"), "{}", screen(&ui));
    typed(&mut ui, &mut app, 'n', false);
    assert!(app.capture.is_none());
    let line = screen(&ui).lines().find(|l| l.contains('▌')).unwrap().to_owned();
    assert!(line.trim_end_matches([' ', '│']).ends_with('n'), "{line}");
    key(&mut ui, &mut app, Key::Escape);
    frames(&mut ui, &mut app);
    typed(&mut ui, &mut app, '.', false);
    assert_ne!(hidden_shown(&app), before, "the key taken away still works");
    typed(&mut ui, &mut app, 'n', false);
    assert_eq!(hidden_shown(&app), before);

    // Esc while it waits leaves the key as it is
    listed(&mut ui, &mut app, "hidden");
    typed(&mut ui, &mut app, '\x05', true);
    key(&mut ui, &mut app, Key::Escape);
    frames(&mut ui, &mut app);
    assert!(app.capture.is_none() && app.command_list.is_some());
    assert_eq!(app.settings.bound.get("hidden").map(String::as_str), Some("n"));

    // a key used twice is said
    typed(&mut ui, &mut app, '\x05', true);
    typed(&mut ui, &mut app, 'q', false);
    let line = screen(&ui).lines().find(|l| l.contains('▌')).unwrap().to_owned();
    assert!(line.contains("also Quit"), "{line}");

    // kept in the config, and gone from it once set back
    let file = home.parent().unwrap().join("config/files/settings");
    let kept = |ui: &mut Ui<Files>, app: &mut Files, want: bool| {
        until(ui, app, |_| {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            text.contains("key.hidden = q") == want
        });
    };
    kept(&mut ui, &mut app, true);
    typed(&mut ui, &mut app, '\x12', true);
    assert!(app.settings.bound.is_empty());
    kept(&mut ui, &mut app, false);
}

#[test]
fn a_key_from_the_file_works_and_one_that_cannot_be_read_is_said() {
    let (mut ui, mut app, _) =
        window_with("commands-file", "key.hidden = F9\nkey.quit = Hyper+q\nkey.nothing = a\n");
    let before = hidden_shown(&app);
    key(&mut ui, &mut app, Key::F9);
    assert_ne!(hidden_shown(&app), before);
    frames(&mut ui, &mut app);
    let said = screen(&ui);
    assert!(said.contains("no command “nothing”") && said.contains("and 1 more"), "{said}");
    // the command whose line is bad keeps its usual key
    assert_eq!(app.keymap.commands()[Do::Quit as usize].keys().len(), 1);
}

#[test]
fn keys_are_changed_and_set_back_by_the_mouse_alone() {
    let (mut ui, mut app, _) = window("commands-mouse");
    app.open_commands(&mut ui, true);
    frames(&mut ui, &mut app);
    let press = |ui: &mut Ui<Files>, app: &mut Files, word: &str| {
        let (x, y) = at(ui, app, word);
        click(ui, app, x, y);
        frames(ui, app);
    };
    press(&mut ui, &mut app, "Go to your home");
    press(&mut ui, &mut app, "No key");
    assert_eq!(app.settings.bound.get("home").map(String::as_str), Some(""));
    press(&mut ui, &mut app, "Go to your home");
    press(&mut ui, &mut app, "Set back");
    assert!(app.settings.bound.is_empty());
    assert!(app.command_list.is_some());

    // the window for a new key shows no number: a digit and Enter are keys like any other
    press(&mut ui, &mut app, "Go to your home");
    assert!(!screen(&ui).contains("1 Cancel") && !screen(&ui).contains("1  Cancel"));
    typed(&mut ui, &mut app, '2', false);
    assert_eq!(app.settings.bound.get("home").map(String::as_str), Some("2"));
    // the list's own key leaves a command without one
    typed(&mut ui, &mut app, '\x18', true);
    assert_eq!(app.settings.bound.get("home").map(String::as_str), Some(""));
}

#[test]
fn shift_takes_what_a_move_passes_but_nothing_else() {
    let (mut ui, mut app, _) = window("commands-shift");
    frames(&mut ui, &mut app);
    let shift = KeyEvent { shift: true, ..KeyEvent::of(Key::Down) };
    ui.dispatch_key(&mut app, &shift);
    assert_eq!(app.listing().picked_count(), 2);
    // G goes to the last entry and takes nothing, though a capital comes with Shift
    app.listing_mut().clear();
    ui.dispatch_key(&mut app, &KeyEvent { ch: 'G', shift: true, ..KeyEvent::of(Key::Char) });
    assert_eq!(app.listing().cursor, app.listing().len() - 1);
    assert_eq!(app.listing().picked_count(), 0);
    let tabs = app.tabs.len();
    let shift = KeyEvent { shift: true, ..KeyEvent::of(Key::F3) };
    ui.dispatch_key(&mut app, &shift);
    assert!(app.tab().other.is_none() && app.tabs.len() == tabs);
}

#[test]
fn a_gallery_is_walked_by_the_keys_and_gone_up_from_by_a_minus() {
    let (mut ui, mut app, home) = window_with("commands-gallery", "view = gallery\n");
    until(&mut ui, &mut app, |app| app.listing().len() == 2);
    key(&mut ui, &mut app, Key::Right);
    assert_eq!(app.listing().cursor, 1);
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(app.listing().cursor, 0);
    typed(&mut ui, &mut app, '-', false);
    assert_eq!(app.tab().folder.path(), home.parent().unwrap());
}
