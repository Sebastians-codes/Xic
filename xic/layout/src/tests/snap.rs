//! Windows put against an edge of the screen: the top takes all of it, a side
//! that half; tiles as columns, floats as floats.

use super::*;

/// A's work area without the gaps, and its halves.
const ALL: Rect = Rect::new(4, 36, WHOLE, 1560);
const LEFT: Rect = Rect::new(4, 36, HALF, 1560);
const RIGHT: Rect = Rect::new(2560 - 4 - HALF, 36, HALF, 1560);

const TOP: (i32, i32) = (1200, 3);
const LEFT_SIDE: (i32, i32) = (2, 700);
const RIGHT_SIDE: (i32, i32) = (2557, 700);

fn carry(desk: &mut Desk, window: WindowId, (x, y): (i32, i32)) {
    let size = desk.rect(window).size;
    let rect = Rect::new(x - 10, y - 10, size.w, size.h);
    let at = Point { x, y };
    desk.act(Action::Carry { window, rect, at });
}

/// Carries a tile there and lets go: the hint it had, which must be where it
/// then is.
fn drop_tile(desk: &mut Desk, window: WindowId, (x, y): (i32, i32)) {
    carry(desk, window, (x, y));
    let hint = desk.layout.drop_hint().expect("hinted");
    let at = Point { x, y };
    desk.act(Action::Drop { window, at });
    assert_eq!(desk.rect(window), hint, "{}", desk.layout.dump());
    assert_eq!((desk.focus(), desk.layout.carried()), (Some(window), None));
}

/// A float of its own size in the middle of A.
fn float(desk: &mut Desk) -> (WindowId, Rect) {
    let window = desk.open();
    desk.act(Action::ToggleFloating);
    (window, desk.rect(window))
}

fn moved(desk: &Desk, window: WindowId, (x, y): (i32, i32)) -> (Rect, Point) {
    let size = desk.rect(window).size;
    let rect = Rect::new(x - size.w / 2, y - 10, size.w, size.h);
    (rect, Point { x, y })
}

fn drop_float(desk: &mut Desk, window: WindowId, to: (i32, i32)) {
    let (rect, at) = moved(desk, window, to);
    desk.act(Action::DragFloating { window, rect, at });
    let (rect, at) = moved(desk, window, to);
    desk.act(Action::DropFloating { window, rect, at });
}

#[test]
fn a_tile_let_go_of_at_the_top_is_pinned_to_full_width_where_it_was() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    drop_tile(&mut desk, b, TOP);
    assert_eq!(desk.rect(b), ALL);
    assert_eq!(desk.strip(1), [vec![a], vec![b], vec![c]]);
    assert!(desk.layout.workspace(ws(1)).unwrap().columns()[1].pinned());
    // The same as `Mod+F` does, which undoes it.
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.width(b), HALF);
}

#[test]
fn one_out_of_a_stack_is_full_beside_it() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    drop_tile(&mut desk, b, TOP);
    assert_eq!(desk.rect(b), ALL);
    assert_eq!(desk.strip(1), [vec![a], vec![b]]);
}

#[test]
fn a_tile_let_go_of_at_a_side_has_that_half_of_the_screen() {
    for (side, half) in [(LEFT_SIDE, LEFT), (RIGHT_SIDE, RIGHT)] {
        for windows in 1..=5 {
            for at in 0..windows {
                let mut desk = Desk::new();
                let mut opened = Vec::new();
                opened.resize_with(windows, || desk.open());
                desk.act(Action::Activate(opened[at]));
                drop_tile(&mut desk, opened[at], side);
                assert_eq!(desk.rect(opened[at]), half, "{at} of {windows}");
            }
        }
    }
}

/// Also beside columns that leave little room, and in the mode that centres.
#[test]
fn a_side_is_taken_whatever_the_columns_are() {
    for view_mode in [ViewMode::SnapToEdge, ViewMode::Center] {
        for (side, half) in [(LEFT_SIDE, LEFT), (RIGHT_SIDE, RIGHT)] {
            for width in [100, 700, 1700, 2552] {
                for at in 0..3 {
                    let mut desk = Desk::with(Config {
                        view_mode,
                        ..config(5)
                    });
                    let windows: [WindowId; 3] = desk.open_n();
                    let others = windows.iter().filter(|&&w| w != windows[at]);
                    for &window in others {
                        desk.act(Action::ResizeTiled {
                            window,
                            width: Some((Horizontal::Right, width)),
                            height: None,
                        });
                    }
                    desk.act(Action::Activate(windows[at]));
                    drop_tile(&mut desk, windows[at], side);
                    assert_eq!(desk.rect(windows[at]), half, "{width} {at}");
                }
            }
        }
    }
}

#[test]
fn halves_let_go_of_at_both_sides_share_the_screen() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    drop_tile(&mut desk, a, RIGHT_SIDE);
    drop_tile(&mut desk, b, LEFT_SIDE);
    assert_eq!((desk.rect(b), desk.rect(a)), (LEFT, RIGHT));
}

#[test]
fn one_alone_on_the_right_stays_there_and_the_next_opens_in_the_blank() {
    let mut desk = Desk::new();
    let a = desk.open();
    drop_tile(&mut desk, a, RIGHT_SIDE);
    desk.act(Action::PointerFocus(a));
    desk.go(2);
    desk.go(1);
    assert_eq!(desk.rect(a), RIGHT);
    let b = desk.open();
    assert_eq!((desk.rect(b), desk.rect(a)), (LEFT, RIGHT));
    // With the screen full it was a strip like any other again.
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.rect(a), LEFT);
}

#[test]
fn an_edge_of_the_other_monitor_is_of_that_one() {
    let mut desk = Desk::new();
    let a = desk.open();
    drop_tile(&mut desk, a, (2562, 500));
    let work = monitor_b().work;
    let rect = desk.rect(a);
    assert_eq!((rect.loc.x, rect.loc.y), (work.loc.x + 4, work.loc.y + 4));
    assert_eq!(rect.size.w, (1920 - 4) / 2 - 4);
    drop_tile(&mut desk, a, (3000, 5));
    assert_eq!(desk.width(a), 1920 - 8);
}

#[test]
fn just_inside_the_edges_a_tile_lands_among_the_columns() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    for (x, y) in [(20, 700), (2539, 700), (1280, 17)] {
        carry(&mut desk, b, (x, y));
        let at = Point { x, y };
        desk.act(Action::Drop { window: b, at });
        let mut columns = desk.layout.workspace(ws(1)).unwrap().columns().iter();
        let as_ever = columns.all(|c| !c.pinned() && c.width() == Width::Auto);
        assert!(as_ever, "{x} {y}");
    }
}

#[test]
fn a_float_let_go_of_by_an_edge_takes_that_part_and_stays_a_float() {
    for (to, part) in [(TOP, ALL), (LEFT_SIDE, LEFT), (RIGHT_SIDE, RIGHT)] {
        let mut desk = Desk::new();
        let a = desk.open();
        let (window, own) = float(&mut desk);
        let (rect, at) = moved(&desk, window, to);
        desk.act(Action::DragFloating { window, rect, at });
        assert_eq!(desk.layout.drop_hint(), Some(part));
        assert_eq!(desk.layout.hovering(), Some(window));
        desk.act(Action::DropFloating { window, rect, at });
        assert_eq!(desk.layout.drop_hint(), None);
        assert_eq!(desk.rect(window), part);
        assert!(desk.layout.is_floating(window));
        assert_eq!(desk.width(a), WHOLE, "the strip is as it was");
        // Its client is told what a tile is: to fill just that.
        let told = Effect::Configure {
            window,
            size: part.size,
            fullscreen: false,
            floating: false,
        };
        assert!(desk.effects.contains(&told), "{:?}", desk.effects);
        // Filled or not, its own size is the one it had.
        assert_eq!(desk.layout.loose_size(window), Some(own.size));
    }
}

#[test]
fn a_float_let_go_of_elsewhere_takes_nothing() {
    let mut desk = Desk::new();
    let (window, own) = float(&mut desk);
    drop_float(&mut desk, window, (900, 700));
    assert_eq!(desk.rect(window).size, own.size);
    assert_eq!(desk.layout.loose_size(window), None);
    assert_eq!(desk.layout.hovering(), None);
}

#[test]
fn full_width_on_a_float_fills_the_screen_and_gives_its_place_back() {
    let mut desk = Desk::new();
    let (window, own) = float(&mut desk);
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.rect(window), ALL);
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.rect(window), own);
    // Dragged there it has the place from before the drag, not its last.
    drop_float(&mut desk, window, TOP);
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.rect(window), own);
}

#[test]
fn a_float_dragged_from_its_edge_is_loose_again() {
    let mut desk = Desk::new();
    let (window, _) = float(&mut desk);
    drop_float(&mut desk, window, LEFT_SIDE);
    let rect = Rect::new(300, 300, 640, 480);
    let at = Point { x: 400, y: 310 };
    desk.act(Action::DragFloating { window, rect, at });
    assert_eq!(desk.rect(window), rect);
    assert_eq!(desk.layout.loose_size(window), None);
}

#[test]
fn a_filled_float_keeps_its_edge_through_what_its_client_and_the_keys_do() {
    let mut desk = Desk::new();
    let (window, own) = float(&mut desk);
    drop_float(&mut desk, window, LEFT_SIDE);
    desk.act(Action::ClientResized {
        window,
        size: Size { w: 640, h: 480 },
        answer: true,
    });
    desk.act(Action::SetFullscreen { window, on: true });
    assert_eq!(desk.rect(window), monitor_a().rect);
    desk.act(Action::SetFullscreen { window, on: false });
    assert_eq!(desk.rect(window), LEFT);
    desk.act(Action::MoveColumnToWorkspace(ws(3)));
    desk.go(3);
    assert_eq!(desk.rect(window), LEFT);
    // To the next monitor, where it is that half of that one.
    let to = Horizontal::Right;
    desk.act(Action::MoveColumn { to, cross: true });
    assert_eq!(desk.rect(window).loc.x, monitor_b().work.loc.x + 4);
    desk.act(Action::MoveColumn {
        to: Horizontal::Left,
        cross: true,
    });
    assert_eq!(desk.rect(window), LEFT);
    // Put into the strip and out again it is where it floated.
    desk.act(Action::ToggleFloating);
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.rect(window), own);
}

#[test]
fn a_hint_goes_with_whatever_ends_the_drag() {
    for end in [
        Action::KeepFloating as fn(WindowId) -> Action,
        |_| Action::ToggleFloating,
        Action::CloseWindow,
    ] {
        let mut desk = Desk::new();
        let (window, _) = float(&mut desk);
        let (rect, at) = moved(&desk, window, LEFT_SIDE);
        desk.act(Action::DragFloating { window, rect, at });
        assert!(desk.layout.drop_hint().is_some());
        desk.act(end(window));
        assert_eq!(desk.layout.drop_hint(), None);
    }
}

#[test]
fn a_strip_at_the_right_side_is_held_by_fingers_and_let_go_there() {
    let mut desk = Desk::new();
    let a = desk.open();
    drop_tile(&mut desk, a, RIGHT_SIDE);
    desk.act_moving(Action::Grab(Swipe::Strip));
    desk.act_moving(Action::Drag(40.0));
    let pulled = desk.rect(a).loc.x - RIGHT.loc.x;
    assert!((1..=40).contains(&pulled), "{pulled}");
    desk.act(Action::LetGo {
        velocity: 0.0,
        throw: Duration::ZERO,
    });
    assert_eq!(desk.rect(a), RIGHT);
}
