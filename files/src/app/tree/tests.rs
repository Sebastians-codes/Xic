use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use qxtui::core::Ui;
use qxtui::terminal::{Key, MouseKind};

use super::super::Files;
use super::super::tests::{
    at, carry, click, env_at, frames, key, mouse, press, until, window_with,
};
use super::super::views::Pane;
use crate::settings::View as ViewKind;

/// A window over `box`, which holds `ant` and the folder `deep` with `bee` in it, and over `note`
/// and `other`, as a tree.
fn tree(test: &str) -> (Ui<Files>, Files, PathBuf) {
    let (mut ui, mut app, home) = window_with(test, "view = tree\n");
    fs::create_dir(home.join("box/deep")).unwrap();
    for file in ["box/deep/bee", "box/ant", "other"] {
        fs::write(home.join(file), "four").unwrap();
    }
    app.settings.ask_trash = false;
    ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
    rows(&mut ui, &mut app, "box note other");
    (ui, app, home)
}

/// The rows, a dot before the name for every folder they are unfolded in.
fn said(app: &Files) -> String {
    let Some(shown) = &app.listing().shown else { return String::new() };
    let said = |entry: crate::read::Entry<'_>| {
        let open = if shown.unfolded(&entry) == Some(true) { "/" } else { "" };
        format!("{}{}{open}", ".".repeat(shown.depth_of(&entry)), entry.name.display())
    };
    shown.iter().map(said).collect::<Vec<_>>().join(" ")
}

/// Waits until the rows are these.
#[track_caller]
fn rows(ui: &mut Ui<Files>, app: &mut Files, wanted: &str) {
    let limit = std::time::Instant::now() + Duration::from_secs(5);
    while said(app) != wanted {
        assert!(std::time::Instant::now() < limit, "{wanted} never came: {}", said(app));
        ui.frame(app, &mut Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    frames(ui, app);
}

fn here(app: &Files) -> PathBuf {
    app.here().expect("the cursor is on a row").0
}

/// Waits until the cursor is there: a job may report after the row it made has come.
#[track_caller]
fn goes(ui: &mut Ui<Files>, app: &mut Files, path: PathBuf) {
    until(ui, app, |app| app.jobs.is_empty() && app.here().is_some_and(|here| here.0 == path));
}

/// With `box` and `box/deep` unfolded by key, and the cursor on `box`.
fn unfolded(test: &str) -> (Ui<Files>, Files, PathBuf) {
    let (mut ui, mut app, home) = tree(test);
    key(&mut ui, &mut app, Key::Right);
    rows(&mut ui, &mut app, "box/ .deep .ant note other");
    key(&mut ui, &mut app, Key::Right);
    key(&mut ui, &mut app, Key::Right);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(said(&app), "box/ .deep .ant note other");
    key(&mut ui, &mut app, Key::Right);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");
    key(&mut ui, &mut app, Key::Home);
    (ui, app, home)
}

#[test]
fn a_click_on_the_mark_unfolds_a_folder_in_place_and_touches_nothing_else() {
    let (mut ui, mut app, home) = tree("tree-mark");
    let note = at(&mut ui, &mut app, "note");
    click(&mut ui, &mut app, note.0, note.1);
    let mark = at(&mut ui, &mut app, "▸");
    let name = at(&mut ui, &mut app, "box");
    assert_eq!((name.0 - mark.0, name.1), (5, mark.1));
    click(&mut ui, &mut app, mark.0, mark.1);
    rows(&mut ui, &mut app, "box/ .deep .ant note other");
    assert_eq!(app.listing().targets(), [home.join("note")], "what was chosen stays so");
    assert_eq!(at(&mut ui, &mut app, "▾"), mark);
    assert_eq!(at(&mut ui, &mut app, "ant").0, name.0 + 2, "a level deeper");

    // the second of two quick clicks folds it up, and enters nothing
    click(&mut ui, &mut app, mark.0, mark.1);
    rows(&mut ui, &mut app, "box note other");
    assert_eq!(app.tab().folder.path(), home);
    // beside the mark is the row itself
    click(&mut ui, &mut app, name.0, name.1);
    assert_eq!((said(&app).as_str(), here(&app)), ("box note other", home.join("box")));
}

#[test]
fn the_arrows_go_into_folders_and_out_and_the_letters_as_in_the_list() {
    let (mut ui, mut app, home) = unfolded("tree-keys");
    key(&mut ui, &mut app, Key::Right);
    key(&mut ui, &mut app, Key::Right);
    assert_eq!(here(&app), home.join("box/deep/bee"));
    key(&mut ui, &mut app, Key::Right);
    assert_eq!(here(&app), home.join("box/deep/bee"), "nothing to unfold");
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(here(&app), home.join("box/deep"));
    key(&mut ui, &mut app, Key::Down);
    key(&mut ui, &mut app, Key::Down);
    assert_eq!(here(&app), home.join("box/ant"));
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(here(&app), home.join("box"));
    // folded with all that is in it, which is unfolded again as it was
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(said(&app), "box note other");
    key(&mut ui, &mut app, Key::Left);
    assert_eq!(app.tab().folder.path(), home, "the first folder is no step to the one above");
    key(&mut ui, &mut app, Key::Right);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");

    // going in and out again finds it as it was, the cursor on the folder that was left
    app.open(&mut ui, home.join("box/deep"));
    rows(&mut ui, &mut app, "bee");
    press(&mut ui, &mut app, 'h', false);
    rows(&mut ui, &mut app, "deep/ .bee ant");
    assert_eq!(here(&app), home.join("box/deep"));
    app.open(&mut ui, home.join("box/deep"));
    rows(&mut ui, &mut app, "bee");
    app.open(&mut ui, home.clone());
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");
    assert_eq!(here(&app), home.join("box/deep"));
}

#[test]
fn a_folder_folded_over_the_cursor_gets_it_and_the_view_stays_where_it_is() {
    let (mut ui, mut app, home) = tree("tree-still");
    for n in 0..60 {
        fs::write(home.join(format!("box/b{n:02}")), "y").unwrap();
    }
    let other = at(&mut ui, &mut app, "other");
    click(&mut ui, &mut app, other.0, other.1);
    let mark = at(&mut ui, &mut app, "▸");
    click(&mut ui, &mut app, mark.0, mark.1);
    until(&mut ui, &mut app, |app| app.listing().len() == 65);
    frames(&mut ui, &mut app);
    // the cursor's row is pushed out of sight, and the folder clicked is not
    assert_eq!((here(&app), app.listing().offset), (home.join("other"), 0));
    assert_eq!(at(&mut ui, &mut app, "▾"), mark);

    let inside = at(&mut ui, &mut app, "b05");
    click(&mut ui, &mut app, inside.0, inside.1);
    click(&mut ui, &mut app, mark.0, mark.1);
    rows(&mut ui, &mut app, "box note other");
    assert_eq!(app.listing().targets(), [home.join("box")]);
}

#[test]
fn what_lies_in_a_chosen_folder_is_not_taken_twice() {
    let (mut ui, mut app, home) = unfolded("tree-taken");
    app.listing_mut().pick_all();
    assert_eq!(app.listing().targets(), ["box", "note", "other"].map(|name| home.join(name)));
    assert_eq!(app.listing().taken_bytes(), 1 + 4);
    app.listing_mut().clear();
    // the cursor is on the first: the second, and what is in it, and the last
    key(&mut ui, &mut app, Key::Down);
    for _ in 0..2 {
        press(&mut ui, &mut app, 'm', false);
    }
    key(&mut ui, &mut app, Key::End);
    press(&mut ui, &mut app, 'm', false);
    assert_eq!(app.listing().picked_count(), 3);
    assert_eq!(app.listing().targets(), ["box/deep", "other"].map(|name| home.join(name)));
    assert!(!app.listing().targets_all_folders() && app.listing().targets_hold_folder());
    // what goes out of sight is chosen no longer
    app.fold(1, false);
    assert_eq!(app.listing().picked_count(), 2);
}

#[test]
fn a_chosen_link_does_not_take_along_what_it_leads_to_which_goes_first() {
    let (mut ui, mut app, home) = tree("tree-link");
    let far = home.parent().unwrap().join("far");
    for folder in [&far, &home.join("sink")] {
        fs::create_dir(folder).unwrap();
    }
    for file in ["ant", "bee"] {
        fs::write(far.join(file), "x").unwrap();
    }
    let way = home.join("box/way");
    std::os::unix::fs::symlink(&far, &way).unwrap();
    app.fold(0, true);
    rows(&mut ui, &mut app, "box/ .deep .way .ant sink note other");
    app.fold(2, true);
    rows(&mut ui, &mut app, "box/ .deep .way/ ..ant ..bee .ant sink note other");
    app.listing_mut().pick_all();
    let all = ["box/way/ant", "box/way/bee", "box", "sink", "note", "other"];
    assert_eq!(app.listing().targets(), all.map(|name| home.join(name)));

    // the link and one file behind it, cut and pasted, and that undone
    app.listing_mut().clear();
    key(&mut ui, &mut app, Key::Home);
    for _ in 0..2 {
        key(&mut ui, &mut app, Key::Down);
    }
    for _ in 0..2 {
        press(&mut ui, &mut app, 'm', false);
    }
    assert_eq!(app.listing().targets(), [way.join("ant"), way.clone()]);
    app.hold(&mut ui, true);
    app.open(&mut ui, home.join("sink"));
    app.paste(&mut ui);
    rows(&mut ui, &mut app, "way ant");
    until(&mut ui, &mut app, |app| app.jobs.is_empty());
    assert!(!far.join("ant").exists() && far.join("bee").exists());
    assert!(home.join("sink/way").is_symlink() && !way.is_symlink());
    app.undo(&mut ui, false);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && far.join("ant").exists());
    assert!(way.is_symlink());
}

#[test]
fn a_group_counts_its_own_entries_and_not_what_is_unfolded_among_them() {
    let (mut ui, mut app, home) = window_with("tree-heads", "view = tree\ngroup = kind\n");
    fs::create_dir_all(home.join("box/deep/deeper")).unwrap();
    rows(&mut ui, &mut app, "box note");
    let head = at(&mut ui, &mut app, "Folders  1");
    app.fold(0, true);
    rows(&mut ui, &mut app, "box/ .deep note");
    app.fold(1, true);
    rows(&mut ui, &mut app, "box/ .deep/ ..deeper note");
    assert_eq!(at(&mut ui, &mut app, "Folders  1"), head);
    at(&mut ui, &mut app, "Other files  1");
}

#[test]
fn a_drag_goes_into_the_unfolded_folder_it_is_over_and_out_of_it() {
    let (mut ui, mut app, home) = unfolded("tree-drag");
    // over a file among those of `box`: into that, whose own row says so
    let ant = at(&mut ui, &mut app, "ant");
    carry(&mut ui, &mut app, "note", ant, false);
    assert!(ui.screen().row_text(29).contains("Move note to box"));
    let into = ui.get(app.pane()).and_then(Pane::into);
    assert_eq!(into, Some(0));
    mouse(&mut ui, &mut app, MouseKind::Release, ant, false);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant .note other");
    goes(&mut ui, &mut app, home.join("box/note"));

    let other = at(&mut ui, &mut app, "other");
    carry(&mut ui, &mut app, "bee", other, false);
    mouse(&mut ui, &mut app, MouseKind::Release, other, false);
    rows(&mut ui, &mut app, "box/ .deep/ .ant .note bee other");
    assert!(home.join("bee").exists());
}

#[test]
fn a_drag_rested_on_a_folder_unfolds_it_where_it_is() {
    let (mut ui, mut app, home) = tree("tree-rest");
    let onto = at(&mut ui, &mut app, "box");
    carry(&mut ui, &mut app, "note", onto, false);
    ui.clock_mut().advance(Duration::from_secs(1));
    rows(&mut ui, &mut app, "box/ .deep .ant note other");
    assert_eq!(app.tab().folder.path(), home);
    let deep = at(&mut ui, &mut app, "deep");
    mouse(&mut ui, &mut app, MouseKind::Motion, deep, false);
    mouse(&mut ui, &mut app, MouseKind::Release, deep, false);
    until(&mut ui, &mut app, |app| app.jobs.is_empty() && home.join("box/deep/note").exists());
}

#[test]
fn new_pasted_and_renamed_things_are_where_the_cursor_is() {
    let (mut ui, mut app, home) = unfolded("tree-new");
    key(&mut ui, &mut app, Key::End);
    app.hold(&mut ui, false);
    for _ in 0..2 {
        key(&mut ui, &mut app, Key::Up);
    }
    assert_eq!(here(&app), home.join("box/ant"));
    app.paste(&mut ui);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant .other note other");
    goes(&mut ui, &mut app, home.join("box/other"));

    app.make(&mut ui, true);
    ui.frame(&mut app, &mut Vec::new());
    at(&mut ui, &mut app, "New folder in box");
    for ch in "cup".chars() {
        press(&mut ui, &mut app, ch, false);
    }
    key(&mut ui, &mut app, Key::Enter);
    rows(&mut ui, &mut app, "box/ .cup .deep/ ..bee .ant .other note other");
    goes(&mut ui, &mut app, home.join("box/cup"));

    // an unfolded folder with another name is still unfolded, and still has the cursor
    app.renamed(&mut ui, home.join("box/deep"), "ends".to_owned());
    rows(&mut ui, &mut app, "box/ .cup .ends/ ..bee .ant .other note other");
    goes(&mut ui, &mut app, home.join("box/ends"));

    app.listing_mut().deselect();
    app.make(&mut ui, true);
    ui.frame(&mut app, &mut Vec::new());
    at(&mut ui, &mut app, "New folder ");
    assert_eq!(app.place(), home, "beside all of them is the folder itself");
}

#[test]
fn the_filter_leaves_the_way_to_what_it_finds() {
    let (mut ui, mut app, _) = unfolded("tree-filter");
    app.filter("bee".to_owned());
    app.changed(&mut ui);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee");
    app.filter(String::new());
    app.changed(&mut ui);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");
}

#[test]
fn the_view_is_kept_and_the_others_show_the_folder_alone() {
    let (mut ui, mut app, home) = unfolded("tree-kept");
    key(&mut ui, &mut app, Key::Down);
    key(&mut ui, &mut app, Key::Down);
    assert_eq!(here(&app), home.join("box/deep/bee"));
    press(&mut ui, &mut app, '1', true);
    rows(&mut ui, &mut app, "box note other");
    assert_eq!(here(&app), home.join("box"), "what the cursor was in");
    app.set_view(ViewKind::Tree);
    app.changed(&mut ui);
    rows(&mut ui, &mut app, "box/ .deep/ ..bee .ant note other");
    app.set_view(ViewKind::Compact);
    app.set_view(ViewKind::Tree);
    app.changed(&mut ui);

    // with it goes the thread that writes, once it is through
    drop(app);
    let mut again = Ui::new(100, 30);
    let next = super::super::build(&mut again, env_at(home.parent().unwrap()), home);
    assert_eq!(next.tab().view.view, ViewKind::Tree);
}
