use qxtui::terminal::MouseKind::{Motion, Press, Release, WheelDown};

use super::super::tests::{at, carrying, frames, key, mouse, numbered, two_halves, until};
use super::*;

type Place = (i32, i32);

/// The names selected, or the one that shows as if it were.
fn chosen(app: &Files) -> Vec<String> {
    let listing = app.listing();
    let rows = (0..listing.len()).filter(|&at| listing.is_selected(at));
    let name = |at| listing.entry(at).unwrap().name.to_string_lossy().into_owned();
    rows.map(name).collect()
}

fn laid(ui: &Ui<Files>, app: &Files) -> (Laid, Rect) {
    let pane = ui.rect(app.pane());
    (app.laid(Size::new(pane.w, pane.h)), pane)
}

/// The cell right of the name of the entry `at`, still in its row.
fn beside(ui: &Ui<Files>, app: &Files, at: usize) -> Place {
    let (laid, pane) = laid(ui, app);
    let room = laid.flow.rect(at, laid.offset);
    let air = |x: &i32| !views::holds(app, laid.mode, &laid.flow, at, (*x, room.bottom() - 1));
    let x = (room.x + 1..room.right()).rev().find(air).expect("no air");
    (pane.x + x, pane.y + room.bottom() - 1)
}

fn draw(ui: &mut Ui<Files>, app: &mut Files, from: Place, to: Place, ctrl: bool) {
    mouse(ui, app, Press, from, ctrl);
    mouse(ui, app, Motion, (from.0 - 1, from.1), ctrl);
    mouse(ui, app, Motion, to, ctrl);
}

/// Waits until the clock has moved `steps` steps of the scrolling.
fn creep(ui: &mut Ui<Files>, app: &mut Files, steps: u32) {
    for _ in 0..steps {
        ui.clock_mut().advance(STEP);
        ui.frame(app, &mut Vec::new());
    }
}

#[test]
fn a_box_selects_what_it_touches_and_lets_go_of_it_again() {
    let (mut ui, mut app, _) = numbered("band-live", "view = details\n", 9);
    let from = beside(&ui, &app, 1);
    draw(&mut ui, &mut app, from, (from.0 - 9, from.1 + 2), false);
    assert_eq!(chosen(&app), ["n000", "n001", "n002"]);
    assert!(ui.screen().row_text(29).contains("3 selected"));
    mouse(&mut ui, &mut app, Motion, (from.0 - 9, from.1 + 1), false);
    assert_eq!(chosen(&app), ["n000", "n001"]);
    // over to the other side of where it began
    mouse(&mut ui, &mut app, Motion, (from.0, from.1 - 1), false);
    assert_eq!(chosen(&app), ["box", "n000"]);
    mouse(&mut ui, &mut app, Release, (from.0, from.1 - 1), false);
    assert_eq!(chosen(&app), ["box", "n000"]);
    assert!(app.band.is_none() && !app.listing().is_boxed());
    assert_eq!(app.listing().cursor, 0);
    assert_eq!(app.listing().targets().len(), 2);
    // Ctrl adds to them
    let from = beside(&ui, &app, 5);
    draw(&mut ui, &mut app, from, (from.0, from.1 + 1), true);
    assert_eq!(chosen(&app), ["box", "n000", "n004", "n005"]);
    mouse(&mut ui, &mut app, Motion, from, true);
    mouse(&mut ui, &mut app, Release, from, true);
    assert_eq!(chosen(&app), ["box", "n000", "n004"]);
    // and a plain one begins anew
    let from = beside(&ui, &app, 8);
    draw(&mut ui, &mut app, from, (from.0, from.1 - 1), false);
    mouse(&mut ui, &mut app, Release, (from.0, from.1 - 1), false);
    assert_eq!(chosen(&app), ["n006", "n007"]);
}

#[test]
fn escape_gives_back_what_was_selected_and_a_click_does_what_it_did() {
    let (mut ui, mut app, _) = numbered("band-escape", "view = details\n", 5);
    let old = beside(&ui, &app, 2);
    draw(&mut ui, &mut app, old, (old.0, old.1 + 1), false);
    mouse(&mut ui, &mut app, Release, (old.0, old.1 + 1), false);
    let cursor = app.listing().cursor;
    let empty = (old.0, 20);
    for (from, ctrl) in [(empty, false), (empty, true), (beside(&ui, &app, 5), false)] {
        let first = beside(&ui, &app, 0);
        draw(&mut ui, &mut app, from, first, ctrl);
        assert!(chosen(&app).len() > 5, "{from:?} {ctrl} {:?}", chosen(&app));
        key(&mut ui, &mut app, Key::Escape);
        assert_eq!(chosen(&app), ["n001", "n002"]);
        assert_eq!(app.listing().cursor, cursor);
        // the button is still held, and that is over
        mouse(&mut ui, &mut app, Motion, old, ctrl);
        mouse(&mut ui, &mut app, Release, old, ctrl);
        assert_eq!(chosen(&app), ["n001", "n002"]);
    }
    // another key keeps it, and does what it does
    let last = beside(&ui, &app, 5);
    draw(&mut ui, &mut app, empty, last, false);
    key(&mut ui, &mut app, Key::Up);
    assert!(!app.boxes());
    mouse(&mut ui, &mut app, Release, empty, false);
    let row = beside(&ui, &app, 4);
    mouse(&mut ui, &mut app, Press, row, false);
    mouse(&mut ui, &mut app, Release, row, false);
    assert_eq!(chosen(&app), ["n003"]);
    for ctrl in [false, true] {
        app.listing_mut().pick_all();
        mouse(&mut ui, &mut app, Press, empty, ctrl);
        mouse(&mut ui, &mut app, Release, empty, ctrl);
        assert_eq!(chosen(&app), Vec::<String>::new());
    }
}

#[test]
fn a_file_is_dragged_by_its_name_and_one_that_is_selected_by_all_of_its_row() {
    let (mut ui, mut app, _) = carrying("band-drag");
    let name = at(&mut ui, &mut app, "note");
    for from in [name, (name.0 - 3, name.1), (name.0 + 3, name.1)] {
        draw(&mut ui, &mut app, from, (60, 20), false);
        assert!(ui.drag().is_some() && !app.boxes(), "{from:?}");
        key(&mut ui, &mut app, Key::Escape);
        mouse(&mut ui, &mut app, Release, (60, 20), false);
        app.listing_mut().deselect();
    }
    let air = (name.0 + 4, name.1);
    draw(&mut ui, &mut app, air, (60, 20), false);
    assert!(ui.drag().is_none() && app.boxes());
    mouse(&mut ui, &mut app, Release, (60, 20), false);
    assert_eq!(chosen(&app), ["note", "other"]);
    draw(&mut ui, &mut app, air, (60, 20), false);
    assert!(ui.drag().is_some_and(|drag| drag.count() == 2) && !app.boxes());
}

/// Each view against the places its entries are shown at.
#[test]
fn a_box_selects_in_every_view() {
    for view in ["details", "grid", "compact", "columns", "gallery"] {
        let settings = format!("view = {view}\nthumbnails = off\n");
        let (mut ui, mut app, _) = numbered("band-views", &settings, 40);
        let (seen, pane) = laid(&ui, &app);
        let field = Rect { x: pane.x + seen.field.x, y: pane.y + seen.field.y, ..seen.field };
        for (first, to) in [
            (1, (field.x + field.w / 2, field.y + field.h / 2)),
            (4, (field.x, field.y)),
            (3, (field.right() - 1, field.bottom() - 1)),
        ] {
            app.listing_mut().deselect();
            let (seen, _) = laid(&ui, &app);
            let from = beside(&ui, &app, first);
            draw(&mut ui, &mut app, from, to, false);
            assert!(app.boxes(), "{view}: no box from {from:?}");
            let low = (from.0.min(to.0), from.1.min(to.1));
            let high = (from.0.max(to.0), from.1.max(to.1));
            let area = Rect::new(low.0, low.1, high.0 - low.0 + 1, high.1 - low.1 + 1);
            let touched = |at: &usize| {
                let room = seen.flow.rect(*at, seen.offset);
                let room = Rect { x: room.x + pane.x, y: room.y + pane.y, ..room };
                !room.intersect(area).is_empty()
            };
            let rows: Vec<usize> = (0..42).filter(touched).collect();
            let listing = app.listing();
            let picked: Vec<usize> = (0..42).filter(|&at| listing.is_selected(at)).collect();
            assert_eq!(picked, rows, "{view} from {from:?} to {to:?}");
            mouse(&mut ui, &mut app, Release, to, false);
            assert!(rows.contains(&app.listing().cursor));
        }
    }
}

#[test]
fn the_list_scrolls_at_its_edge_and_the_box_stays_with_the_files() {
    for view in ["details", "grid", "compact"] {
        let settings = format!("view = {view}\nthumbnails = off\n");
        let (mut ui, mut app, _) = numbered("band-edge", &settings, 400);
        ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
        frames(&mut ui, &mut app);
        let from = beside(&ui, &app, 1);
        let (seen, pane) = laid(&ui, &app);
        let beyond = match seen.along() {
            1 => (from.0, pane.bottom()),
            _ => (pane.right() + 1, from.1),
        };
        draw(&mut ui, &mut app, from, beyond, false);
        let before = app.listing().picked_count();
        creep(&mut ui, &mut app, 40);
        let (offset, picked) = (app.listing().offset, app.listing().picked_count());
        assert!(offset > 0 && picked > before, "{view}: {offset} {before} {picked}");
        assert!(app.listing().is_selected(1) && !app.listing().is_selected(0));
        // as far as it goes
        creep(&mut ui, &mut app, 4000);
        let (seen, _) = laid(&ui, &app);
        let scroll = seen.flow.scroll(seen.offset, seen.height);
        assert_eq!(scroll.offset, scroll.total - scroll.visible, "{view}");
        assert!(!app.band_creeps(&mut ui));
        // and back to where it began
        let before = match seen.along() {
            1 => (from.0, pane.y - 1),
            _ => (pane.x - 1, from.1),
        };
        mouse(&mut ui, &mut app, Motion, before, false);
        creep(&mut ui, &mut app, 4000);
        assert_eq!(app.listing().offset, 0, "{view}");
        mouse(&mut ui, &mut app, Motion, from, false);
        assert_eq!(chosen(&app), ["n000"], "{view}");
        // inside it stays where it is
        creep(&mut ui, &mut app, 40);
        assert_eq!(app.listing().offset, 0);
        // the wheel moves the files under a pointer that rests
        mouse(&mut ui, &mut app, WheelDown, from, false);
        assert!(app.listing().offset > 0 && app.listing().picked_count() > 1, "{view}");
        mouse(&mut ui, &mut app, Release, from, false);
    }
}

#[test]
fn a_box_begun_on_the_last_row_does_not_scroll_until_it_leaves_it() {
    let (mut ui, mut app, _) = numbered("band-last", "view = details\n", 99);
    ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
    let (seen, pane) = laid(&ui, &app);
    let last = seen.flow.at(3, pane.h - 1, 0).unwrap();
    let from = beside(&ui, &app, last);
    draw(&mut ui, &mut app, from, (from.0 - 9, from.1), false);
    creep(&mut ui, &mut app, 40);
    assert_eq!(app.listing().offset, 0);
    mouse(&mut ui, &mut app, Motion, (from.0, from.1 + 1), false);
    creep(&mut ui, &mut app, 40);
    assert!(app.listing().offset > 0);
}

#[test]
fn a_box_in_one_half_leaves_the_other_alone() {
    let (mut ui, mut app, _) = two_halves("band-halves");
    let right = ui.rect(app.pane());
    let left = ui.rect(app.panes.folder[usize::from(!app.sides().right)]);
    draw(&mut ui, &mut app, (left.right() - 4, 20), (left.x + 2, left.y), false);
    assert_eq!(chosen(&app), ["box", "note"]);
    // over the other half it goes on in its own
    mouse(&mut ui, &mut app, Motion, (right.x + 5, 20), false);
    assert_eq!(ui.rect(app.pane()), left);
    mouse(&mut ui, &mut app, Release, (right.x + 5, 20), false);
    assert!(app.band.is_none());
    let other = app.half(!app.sides().right);
    assert_eq!(other.listing.picked_count(), 1);
}

#[test]
fn what_comes_and_goes_under_a_box_is_selected_by_where_it_lies() {
    let (mut ui, mut app, home) = numbered("band-news", "view = details\n", 4);
    let from = beside(&ui, &app, 1);
    draw(&mut ui, &mut app, from, (from.0, from.1 + 1), false);
    assert_eq!(chosen(&app), ["n000", "n001"]);
    std::fs::write(home.join("n000b"), "x").unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 7);
    assert_eq!(chosen(&app), ["n000", "n000b"]);
    std::fs::remove_file(home.join("n000")).unwrap();
    until(&mut ui, &mut app, |app| app.listing().len() == 6);
    assert_eq!(chosen(&app), ["n000b", "n001"]);
    key(&mut ui, &mut app, Key::Escape);
    assert!(!app.boxes() && !app.listing().is_boxed());
}

#[test]
fn a_box_is_seen_in_plain_cells() {
    let (mut ui, mut app, _) = carrying("band-seen");
    ui.allow_shapes(false);
    let ground = |ui: &Ui<Files>, at: Place| ui.screen().get(at.0, at.1).unwrap().bg;
    let (inside, outside) = ((60, 19), (60, 22));
    let before = ground(&ui, inside);
    draw(&mut ui, &mut app, (70, 21), (50, 18), false);
    assert_ne!(ground(&ui, inside), before);
    assert_eq!(ground(&ui, outside), before);
    mouse(&mut ui, &mut app, Release, (50, 18), false);
    assert_eq!(ground(&ui, inside), before);
}
