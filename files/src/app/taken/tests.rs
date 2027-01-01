use std::process::Command;

use qxtui::core::DropEffect;
use qxtui::terminal::{Key, MouseKind};

use super::super::folder_art::Tones;
use super::super::paint::target_colors;
use super::super::tests::{at, carry, carrying, frames, key, mouse, two_halves, until};
use super::*;

fn rows(ui: &Ui<Files>) -> Vec<String> {
    (0..30).map(|y| ui.screen().row_text(y)).collect()
}

/// Where nothing of the window's is.
const FREE: (i32, i32) = (60, 20);

#[test]
fn what_is_taken_shows_at_the_pointer_and_what_a_drop_would_do() {
    let (mut ui, mut app, home) = carrying("app-taken");
    carry(&mut ui, &mut app, "note", FREE, false);
    assert!(app.is_pale(&home.join("note")) && !app.is_pale(&home.join("other")));
    assert!(ui.screen().row_text(29).contains("1 item taken · 1 B"));
    until(&mut ui, &mut app, |app| app.taken.running.is_some());
    let shown = |ui: &Ui<Files>, what: &str| rows(ui)[10..28].iter().any(|row| row.contains(what));
    while !shown(&ui, "note") {
        frames(&mut ui, &mut app);
    }
    let onto = at(&mut ui, &mut app, "box");
    mouse(&mut ui, &mut app, MouseKind::Motion, onto, false);
    let marked = rows(&ui).iter().any(|row| row.contains("→  note") || row.contains("→ note"));
    assert!(marked, "{:#?}", rows(&ui));
    key(&mut ui, &mut app, Key::Escape);
    frames(&mut ui, &mut app);
    assert!(!app.is_pale(&home.join("note")));
    assert!(!shown(&ui, "note"));
}

#[test]
fn a_look_that_takes_long_is_the_plain_one_and_one_of_an_earlier_drag_is_none() {
    let (mut ui, mut app, _) = carrying("app-taken-late");
    ui.hold_jobs();
    carry(&mut ui, &mut app, "note", FREE, false);
    let beside = |ui: &Ui<Files>| rows(ui)[10..28].iter().any(|row| row.contains("note"));
    let turn = app.taken.turn;
    app.dressed(&mut ui, turn - 1, None);
    frames(&mut ui, &mut app);
    assert!(!beside(&ui));
    ui.clock_mut().advance(WAIT);
    frames(&mut ui, &mut app);
    assert!(beside(&ui), "{:#?}", rows(&ui));
    key(&mut ui, &mut app, Key::Escape);
}

#[test]
fn a_place_that_cant_have_them_says_so() {
    let (mut ui, mut app, _) = two_halves("app-taken-refused");
    let recent = at(&mut ui, &mut app, "Recent");
    let refused = |ui: &Ui<Files>| {
        let drag = ui.drag().expect("no drag");
        (drag.refused, drag.answer())
    };
    carry(&mut ui, &mut app, "inner", recent, false);
    assert_eq!(refused(&ui), (true, Some(DropEffect::None)));
    // nobody's place
    mouse(&mut ui, &mut app, MouseKind::Motion, (0, 29), false);
    assert_eq!(refused(&ui), (false, None));
    key(&mut ui, &mut app, Key::Escape);
    // the folder that the other half shows, into itself
    let within = (at(&mut ui, &mut app, "inner").0, 20);
    let listed = rows(&ui).iter().rposition(|row| row.contains("box")).unwrap();
    let row = ui.screen().row_text(listed as i32);
    let from = (row[..row.find("box").unwrap()].chars().count() as i32, listed as i32);
    mouse(&mut ui, &mut app, MouseKind::Press, from, false);
    mouse(&mut ui, &mut app, MouseKind::Motion, (from.0 + 1, from.1), false);
    mouse(&mut ui, &mut app, MouseKind::Motion, within, false);
    assert_eq!(refused(&ui), (true, Some(DropEffect::None)));
}

#[test]
fn the_folder_a_drop_would_go_into_opens_and_closes_behind_the_pointer() {
    let (mut ui, mut app, home) = carrying("app-taken-opens");
    let mut theme = ui.theme().clone();
    theme.shapes.glide = 100;
    ui.set_theme(theme);
    let (folder, onto) = (home.join("box"), at(&mut ui, &mut app, "box"));
    carry(&mut ui, &mut app, "note", onto, false);
    let step = |ui: &mut Ui<Files>, app: &mut Files| {
        ui.clock_mut().advance(Duration::from_millis(50));
        frames(ui, app);
        app.openness(&folder)
    };
    let opens = [(); 3].map(|()| step(&mut ui, &mut app));
    assert!(opens[0] > 0.0 && opens[0] < opens[1] && opens[2] == 1.0, "{opens:?}");
    // half closed it opens again from there
    mouse(&mut ui, &mut app, MouseKind::Motion, FREE, false);
    let half = step(&mut ui, &mut app);
    assert!(half > 0.0 && half < 1.0);
    mouse(&mut ui, &mut app, MouseKind::Motion, onto, false);
    assert!(step(&mut ui, &mut app) > half);
    key(&mut ui, &mut app, Key::Escape);
    let closes = [(); 3].map(|()| step(&mut ui, &mut app));
    assert!(closes[2] == 0.0 && app.ajar.is_empty(), "{closes:?}");
}

#[test]
fn the_place_a_drop_would_go_into_looks_the_same_in_the_list_and_the_sidebar() {
    let (mut ui, mut app, _) = carrying("app-taken-target");
    let colors = |ui: &Ui<Files>, (x, y): (i32, i32)| {
        let cell = ui.screen().get(x, y).unwrap();
        (cell.fg, cell.bg)
    };
    let row = at(&mut ui, &mut app, "box");
    let trash = at(&mut ui, &mut app, "Trash");
    let calm = colors(&ui, row);
    carry(&mut ui, &mut app, "note", row, false);
    assert_eq!(colors(&ui, row), target_colors(ui.theme()));
    mouse(&mut ui, &mut app, MouseKind::Motion, trash, false);
    assert_eq!(colors(&ui, row), calm);
    assert_eq!(colors(&ui, trash), target_colors(ui.theme()));
    key(&mut ui, &mut app, Key::Escape);
}

#[test]
fn a_folder_that_is_taken_shows_as_one_in_cells_too() {
    let (mut ui, mut app, _) = carrying("app-taken-folder");
    let front = Tones::of(ui.theme().accent, ui.theme(), 0.0).front;
    let fronts = |ui: &Ui<Files>| {
        let near = (10..FREE.1).flat_map(|y| (FREE.0..FREE.0 + 9).map(move |x| (x, y)));
        near.filter_map(|(x, y)| ui.screen().get(x, y)).filter(|cell| cell.bg == front).count()
    };
    carry(&mut ui, &mut app, "box", FREE, false);
    ui.clock_mut().advance(WAIT);
    frames(&mut ui, &mut app);
    assert!(fronts(&ui) >= 6, "{}", fronts(&ui));
    key(&mut ui, &mut app, Key::Escape);
}

#[test]
fn a_photo_without_a_small_picture_is_a_page_until_that_is_made() {
    let (mut ui, mut app, home) = carrying("app-taken-photo");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=red:s=40x30"]);
    ffmpeg.args(["-frames:v", "1"]).arg(home.join("red.png"));
    assert!(ffmpeg.status().unwrap().success());
    until(&mut ui, &mut app, |app| app.listing().len() == 4);
    let red = |ui: &Ui<Files>| {
        let near = (10..FREE.1).flat_map(|y| (FREE.0..FREE.0 + 9).map(move |x| (x, y)));
        let cells = near.filter_map(|(x, y)| ui.screen().get(x, y));
        cells.filter(|cell| cell.fg.r() > 200 && cell.fg.g() < 60).count()
    };
    let drawn = |ui: &mut Ui<Files>, app: &mut Files, done: &dyn Fn(&Ui<Files>) -> bool| {
        let limit = std::time::Instant::now() + Duration::from_secs(5);
        while !done(ui) {
            assert!(std::time::Instant::now() < limit, "{:#?}", rows(ui));
            frames(ui, app);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let page = |ui: &Ui<Files>| {
        rows(ui)[10..20].iter().any(|row| row.chars().skip(60).collect::<String>().contains("PNG"))
    };
    // no picture is made while others have all the turns
    let (thumbs, cancel) = (app.thumbs.clone(), Cancel::default());
    let turns: Vec<_> = (0..thumbs.at_once()).map(|_| thumbs.turn(&cancel).unwrap()).collect();
    carry(&mut ui, &mut app, "red.png", FREE, false);
    drawn(&mut ui, &mut app, &page);
    assert_eq!(red(&ui), 0);
    drop(turns);
    drawn(&mut ui, &mut app, &|ui| red(ui) >= 20);
    assert!(!page(&ui), "{:#?}", rows(&ui));
    key(&mut ui, &mut app, Key::Escape);
}
