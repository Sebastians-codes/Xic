use std::fs;
use std::path::{Path, PathBuf};

use qxtui::core::Ui;
use qxtui::terminal::MouseKind;

use super::super::Files;
use super::super::model::{Listing, Take};
use super::super::tests::{at, carry, click, frames, mouse, until, window_with};
use crate::read::{Facts, Hit, Kind, Look, Results, Sort, Within};

/// A window over what a search for "reef" found, all of it marked: the folder `reef`, the files
/// `reef-1` and `deep/reef-2` in it, and beside it `reefs/reef-3`, whose folder is not marked.
fn found(test: &str) -> (Ui<Files>, Files, PathBuf) {
    let (mut ui, mut app, home) = window_with(test, "view = details\n");
    app.settings.ask_trash = false;
    ui.set_clock(qxtui::anim::Clock::Virtual(std::time::Duration::ZERO));
    for folder in ["reef/deep", "reefs"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    for file in ["reef/reef-1", "reef/deep/reef-2", "reefs/reef-3"] {
        fs::write(home.join(file), "four").unwrap();
    }
    app.open_find(&mut ui, Within::Names);
    app.find_text("reef".to_owned());
    until(&mut ui, &mut app, |app| {
        app.tab().find.as_ref().unwrap().done(app.listing()) && app.listing().len() == 5
    });
    app.listing_mut().pick_all();
    let own = home.join("reefs");
    let shown = app.listing().shown.clone().unwrap();
    let row = shown.iter().position(|entry| shown.path_of(&entry) == own).unwrap();
    app.listing_mut().take(row, Take::Toggle);
    assert_eq!(app.listing().picked_count(), 4);
    frames(&mut ui, &mut app);
    (ui, app, home)
}

/// Waits for the jobs, none of which may ask anything or fail.
#[track_caller]
fn done(ui: &mut Ui<Files>, app: &mut Files) {
    until(ui, app, |app| app.jobs.is_empty());
    let screen: Vec<String> = (0..30).map(|y| ui.screen().row_text(y)).collect();
    assert!(!screen.iter().any(|line| line.contains("failed")), "{}", screen.join("\n"));
}

fn all_there(home: &Path) -> bool {
    ["reef/reef-1", "reef/deep/reef-2", "reefs/reef-3"].iter().all(|at| home.join(at).exists())
}

#[test]
fn a_folder_found_takes_along_what_was_found_in_it() {
    for cut in [true, false] {
        let (mut ui, mut app, home) = found(if cut { "find-cut" } else { "find-copy" });
        app.hold(&mut ui, cut);
        app.close_find(&mut ui);
        app.open(&mut ui, home.join("box"));
        app.paste(&mut ui);
        done(&mut ui, &mut app);
        for file in ["reef/reef-1", "reef/deep/reef-2", "reef-3"] {
            assert!(home.join("box").join(file).exists(), "{file}, cut: {cut}");
        }
        assert_eq!(fs::read_dir(home.join("box")).unwrap().count(), 2, "cut: {cut}");
        assert_eq!((home.join("reef").exists(), all_there(&home)), (!cut, !cut));
        app.undo(&mut ui, false);
        done(&mut ui, &mut app);
        assert!(all_there(&home) && fs::read_dir(home.join("box")).unwrap().count() == 0);
    }
}

#[test]
fn what_went_with_its_folder_is_not_asked_about() {
    let (mut ui, mut app, home) = found("find-trash");
    app.trash(&mut ui);
    done(&mut ui, &mut app);
    assert!(!home.join("reef").exists() && !home.join("reefs/reef-3").exists());
    app.undo(&mut ui, false);
    done(&mut ui, &mut app);
    assert!(all_there(&home));

    let (mut ui, mut app, home) = found("find-delete");
    app.delete(&mut ui);
    frames(&mut ui, &mut app);
    at(&mut ui, &mut app, "Delete 2 items for good?");
    let chip = at(&mut ui, &mut app, "This cannot be undone.");
    let row = (chip.1 + 1..30).find(|&y| ui.screen().row_text(y).contains("Delete"));
    let row = row.expect("the question has a button for it");
    let line = ui.screen().row_text(row);
    let column = line[..line.find("Delete").unwrap()].chars().count();
    click(&mut ui, &mut app, column as i32, row);
    until(&mut ui, &mut app, |_| !home.join("reefs/reef-3").exists());
    done(&mut ui, &mut app);
    assert!(!home.join("reef").exists() && home.join("reefs").exists());
}

#[test]
fn a_drag_of_what_was_found_carries_a_folder_whole() {
    let (mut ui, mut app, home) = found("find-drag");
    assert_eq!(app.listing().taken_bytes(), 4);
    let trash = at(&mut ui, &mut app, "Trash");
    carry(&mut ui, &mut app, "reef-3", trash, false);
    assert!(ui.screen().row_text(29).contains("Move 2 items to the Trash"));
    mouse(&mut ui, &mut app, MouseKind::Release, trash, false);
    until(&mut ui, &mut app, |_| !home.join("reefs/reef-3").exists());
    done(&mut ui, &mut app);
    assert!(!home.join("reef").exists());
}

#[test]
fn only_what_is_surely_in_a_marked_folder_goes_along_with_it() {
    let taken = |hits: &[(&str, Kind, bool)]| {
        let hit = |&(path, kind, link): &(&str, Kind, bool)| Hit {
            path: Path::new(path).into(),
            kind,
            link,
            facts: Some(Facts::default()),
            spots: Vec::new(),
            lines: Default::default(),
            line_count: 0,
        };
        let mut results = Results::new(Path::new("/r"));
        results.take(&hits.iter().map(hit).collect::<Vec<_>>(), true);
        let mut listing = Listing::new(Look { sort: Sort::Found, ..Look::default() });
        listing.update(results.shown(&listing.look));
        listing.pick_all();
        // what is done to each by itself is done to every one
        assert_eq!(listing.targets().len(), hits.len());
        let paths = listing.targets_whole();
        paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>()
    };
    let (file, folder) = (Kind::File, Kind::Folder);
    assert_eq!(
        taken(&[("/r/a/b/c", file, false), ("/r/a", folder, false), ("/r/ab", file, false)]),
        ["/r/a", "/r/ab"]
    );
    // seen through a link, which goes without what it leads to
    let through = [("/r/way", folder, true), ("/r/way/a", file, false)];
    assert_eq!(taken(&through), ["/r/way", "/r/way/a"]);
    // not below the folder searched, as in the recent files: there may be a link between them
    let recent = [("/s/a", folder, false), ("/s/a/way/b", file, false)];
    assert_eq!(taken(&recent), ["/s/a", "/s/a/way/b"]);
}
