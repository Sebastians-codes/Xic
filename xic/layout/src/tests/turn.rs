//! A whole workspace turned from tiles to floats and back.

use super::*;

fn turn_but(desk: &mut Desk, float: bool, but: &[WindowId]) {
    desk.act(Action::Turn {
        workspace: ws(1),
        float,
        but: but.to_vec(),
    });
}

fn turn(desk: &mut Desk, float: bool) {
    turn_but(desk, float, &[]);
}

fn floating(desk: &Desk, windows: &[WindowId]) -> Vec<bool> {
    let floats = |&w: &WindowId| desk.layout.is_floating(w);
    windows.iter().map(floats).collect()
}

/// Bottom to top.
fn above_each_other(desk: &Desk) -> Vec<WindowId> {
    desk.layout.workspace(ws(1)).unwrap().floating().to_vec()
}

#[test]
fn what_is_in_sight_stays_where_it_lies_and_does_not_move() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::CyclePresetWidth);
    let had = [a, b].map(|w| desk.rect(w));
    desk.act_moving(Action::Turn {
        workspace: ws(1),
        float: true,
        but: Vec::new(),
    });
    assert_eq!(floating(&desk, &[a, b]), [true; 2]);
    assert_eq!([a, b].map(|w| desk.rect(w)), had);
    let drawn = [a, b].map(|w| desk.layout.drawn(w).unwrap());
    assert_eq!(drawn, had, "nothing glides");
    assert_eq!(desk.focus(), Some(b));
    assert!(desk.strip(1).is_empty());
}

#[test]
fn a_scrolled_strip_stays_where_it_is_seen() {
    let mut desk = Desk::new();
    let [a, b, c, d] = desk.open_n();
    let had = [c, d].map(|w| desk.rect(w));
    assert!(desk.view(1) > 0);
    desk.act_moving(Action::Turn {
        workspace: ws(1),
        float: true,
        but: Vec::new(),
    });
    assert_eq!([c, d].map(|w| desk.layout.drawn(w).unwrap()), had);
    // Those out of sight come in at their side, beneath the ones there.
    for w in [a, b] {
        assert_eq!(desk.rect(w), had[0], "{w:?}");
    }
    let order = above_each_other(&desk);
    assert_eq!(order[2..], [c, d]);
}

#[test]
fn one_left_in_part_stays_and_one_all_but_gone_comes_in() {
    let mut desk = Desk::new();
    let [a, b, _] = desk.open_n();
    // Two thirds and two thirds: the last one leaves part of the other.
    desk.act(Action::Activate(b));
    desk.act(Action::CyclePresetWidth);
    desk.right();
    let (part, gone) = (desk.rect(b), desk.rect(a));
    assert!(part.loc.x < 0 && part.right() > 64, "{part:?}");
    assert!(gone.right() < 0, "{gone:?}");
    turn(&mut desk, true);
    assert_eq!(desk.rect(b), part);
    assert_eq!(desk.rect(a).loc.x, 4);
    assert_eq!(above_each_other(&desk)[..2], [a, b]);
}

#[test]
fn the_strip_comes_back_as_it_was() {
    let mut desk = Desk::new();
    let [_, b, c, d, _] = desk.open_n();
    // Three in one column, and one with a width of its own.
    desk.act(Action::Activate(c));
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::Activate(d));
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.left();
    desk.act(Action::CyclePresetWidth);
    let (strip, widths) = (desk.strip(1), [b, d].map(|w| desk.width(w)));
    assert_eq!(strip.iter().map(Vec::len).collect::<Vec<_>>(), [1, 3, 1]);
    turn(&mut desk, true);
    // Whichever was used last.
    for w in [d, b] {
        desk.act(Action::Activate(w));
    }
    turn(&mut desk, false);
    assert_eq!(desk.strip(1), strip);
    assert_eq!([b, d].map(|w| desk.width(w)), widths);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn it_comes_back_in_order_without_those_closed_meanwhile() {
    let mut desk = Desk::new();
    let [a, b, c, d, e] = desk.open_n();
    turn(&mut desk, true);
    for w in [b, d] {
        desk.act(Action::CloseWindow(w));
    }
    desk.act(Action::Activate(a));
    turn(&mut desk, false);
    assert_eq!(desk.strip(1), [[a], [c], [e]]);
}

#[test]
fn floats_that_never_were_tiles_follow_in_the_order_they_opened() {
    let mut desk = Desk::new();
    let tile = desk.open();
    let size = Size { w: 600, h: 400 };
    let floats = [(); 3].map(|()| {
        desk.act(Action::OpenFloating { parent: None, size });
        desk.focus().unwrap()
    });
    desk.act(Action::Activate(floats[0]));
    turn(&mut desk, false);
    let all = [tile, floats[0], floats[1], floats[2]];
    assert_eq!(desk.strip(1), all.map(|w| [w]));
    assert_eq!(desk.focus(), Some(floats[0]));
}

#[test]
fn floats_stay_above_the_tiles_that_come_to_float() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let size = Size { w: 600, h: 400 };
    desk.act(Action::OpenFloating {
        parent: Some(b),
        size,
    });
    let dialog = desk.focus().unwrap();
    let had = desk.rect(dialog);
    turn(&mut desk, true);
    assert_eq!(above_each_other(&desk), [a, b, dialog]);
    assert_eq!((desk.rect(dialog), desk.focus()), (had, Some(dialog)));
}

#[test]
fn the_only_window_stays_as_wide_and_is_not_maximized() {
    let mut desk = Desk::new();
    let window = desk.open();
    let had = desk.rect(window);
    turn(&mut desk, true);
    assert_eq!((desk.rect(window), had.size.w), (had, WHOLE));
    assert!(!desk.layout.is_maximized(window));
}

#[test]
fn a_maximized_one_is_that_still_and_has_a_size_to_go_back_to() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::TogglePinFull);
    let had = desk.rect(b);
    turn(&mut desk, true);
    assert_eq!(desk.rect(b), had);
    assert!(desk.layout.is_maximized(b) && !desk.layout.is_maximized(a));
    desk.act(Action::TogglePinFull);
    assert!(desk.width(b) < had.size.w);
    turn(&mut desk, false);
    assert!(desk.layout.is_maximized(b), "as its column was");
}

#[test]
fn a_fullscreen_one_covers_the_screen_still_and_is_the_other_after() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ToggleFullscreen);
    for float in [true, false, true] {
        turn(&mut desk, float);
        assert!(desk.layout.placement(b).unwrap().fullscreen);
        assert_eq!(floating(&desk, &[a, b]), [float, false]);
    }
    desk.act(Action::ToggleFullscreen);
    assert_eq!(floating(&desk, &[a, b]), [true; 2]);
    // One the view has left behind covers nothing: it floats at once.
    turn(&mut desk, false);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::Activate(a));
    turn(&mut desk, true);
    assert_eq!(floating(&desk, &[a, b]), [true; 2]);
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn a_minimized_one_comes_back_as_the_others_are() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.act(Action::Minimize(b));
    turn(&mut desk, true);
    desk.act(Action::Activate(b));
    assert_eq!(floating(&desk, &[a, b, c]), [true; 3]);
    desk.act(Action::Minimize(b));
    turn(&mut desk, false);
    desk.act(Action::Activate(b));
    assert_eq!(desk.strip(1), [[a], [b], [c]]);
}

#[test]
fn rejects_those_left_out_the_scratchpads_and_other_workspaces() {
    let mut desk = Desk::new();
    let [a, b, scratch] = desk.open_n();
    desk.act(Action::SendToScratchpad);
    desk.act(Action::ToggleScratchpad);
    desk.go(2);
    let other = desk.open();
    turn_but(&mut desk, true, &[a]);
    let all = [a, b, scratch, other];
    assert_eq!(floating(&desk, &all), [false, true, true, false]);
    turn_but(&mut desk, false, &[b]);
    assert_eq!(floating(&desk, &all), [false, true, true, false]);
    turn(&mut desk, false);
    assert_eq!(floating(&desk, &all), [false, false, true, false]);
    // One there is none of.
    desk.act(Action::Turn {
        workspace: WorkspaceId(99),
        float: true,
        but: Vec::new(),
    });
}

#[test]
fn a_client_has_no_less_than_it_takes() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let min = Size { w: 1500, h: 300 };
    let max = Size::default();
    desk.act(Action::SetLimits {
        window: b,
        min,
        max,
    });
    turn(&mut desk, true);
    assert_eq!(desk.width(b), 1500);
}
