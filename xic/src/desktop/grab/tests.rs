use layout::{Config, Effect, Layout, Logical};

use super::*;

const MONITOR: u32 = 0;
const T: Duration = Duration::from_secs(1);

fn window() -> WindowId {
    let mut layout = Layout::new(Config::default());
    let mut effects = Vec::new();
    layout.apply(Action::OpenWindow, T, &mut effects);
    let opened = effects.iter().find_map(|e| match e {
        Effect::Opened(window) => Some(*window),
        _ => None,
    });
    opened.expect("a window")
}

type Asked = (Option<(Horizontal, Logical)>, Option<(Vertical, Logical)>);

fn tile(row: usize, rows: usize) -> Target {
    Target {
        window: window(),
        rect: Rect::new(100, 100, 400, 300),
        floating: false,
        loose: None,
        zoomed: false,
        row,
        rows,
    }
}

fn float() -> Target {
    Target {
        floating: true,
        ..tile(0, 1)
    }
}

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn resized(action: Option<Action>) -> Asked {
    match action {
        Some(Action::ResizeTiled { width, height, .. }) => (width, height),
        other => panic!("{other:?}"),
    }
}

#[test]
fn takes_the_nearest_side_and_the_edge_with_a_neighbour() {
    let top_left = at(110, 110);
    let bottom_right = at(490, 390);
    let edges_of = |row, rows, p| match tile_edges(&tile(row, rows), p) {
        Part::Tile(Some(side), edge) => (side, edge),
        other => panic!("{other:?}"),
    };
    use Horizontal::{Left, Right};
    use Vertical::{Down, Up};
    assert_eq!(edges_of(0, 1, top_left), (Left, None));
    assert_eq!(edges_of(1, 3, top_left), (Left, Some(Up)));
    assert_eq!(edges_of(1, 3, bottom_right), (Right, Some(Down)));
    assert_eq!(edges_of(0, 3, top_left), (Left, Some(Down)));
    assert_eq!(edges_of(2, 3, bottom_right), (Right, Some(Up)));
}

#[test]
fn a_drag_grows_towards_the_pointer_from_the_side_taken() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(1, 2), at(110, 110), MONITOR, T);
    let asked = resized(grab.motion(at(90, 150), MONITOR));
    assert_eq!(asked.0, Some((Horizontal::Left, 420)));
    assert_eq!(asked.1, Some((Vertical::Up, 260)));
}

#[test]
fn accepts_motion_past_the_threshold_and_rejects_less() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(0, 2), at(490, 110), MONITOR, T);
    assert_eq!(grab.motion(at(493, 113), MONITOR), None);
    assert!(!grab.wants_frame());
    let asked = resized(grab.motion(at(494, 113), MONITOR));
    assert_eq!(asked, (Some((Horizontal::Right, 404)), None));
}

#[test]
fn one_change_per_picture_however_many_motions() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(0, 1), at(490, 110), MONITOR, T);
    assert!(grab.motion(at(500, 110), MONITOR).is_some());
    for x in 501..600 {
        assert_eq!(grab.motion(at(x, 110), MONITOR), None);
    }
    assert!(grab.wants_frame());
    assert_eq!(grab.frame(1), None, "another monitor's");
    let asked = resized(grab.frame(MONITOR));
    assert_eq!(asked.0, Some((Horizontal::Right, 509)));
    // Nothing new: the next motion goes at once.
    assert_eq!(grab.frame(MONITOR), None);
    assert!(!grab.wants_frame());
    assert!(grab.motion(at(610, 110), MONITOR).is_some());
}

#[test]
fn a_frame_of_the_monitor_left_behind_lets_the_change_go() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(0, 1), at(490, 110), MONITOR, T);
    assert!(grab.motion(at(500, 110), MONITOR).is_some());
    // The other monitor's frame comes, then the pointer crosses to it.
    assert_eq!(grab.frame(1), None);
    assert_eq!(grab.motion(at(520, 110), 1), None);
    let asked = resized(grab.frame(MONITOR));
    assert_eq!(asked.0, Some((Horizontal::Right, 430)));
}

#[test]
fn release_applies_what_was_held_back_and_ends_the_drag() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(0, 1), at(490, 110), MONITOR, T);
    grab.motion(at(500, 110), MONITOR);
    grab.motion(at(520, 110), MONITOR);
    let (kept, last) = grab.release(RIGHT, T);
    assert!(kept);
    assert_eq!(resized(last).0, Some((Horizontal::Right, 430)));
    assert_eq!(grab.window(), None);
    assert_eq!(grab.motion(at(600, 110), MONITOR), None);
}

#[test]
fn a_cancelled_drag_still_keeps_the_release() {
    let mut grab = Grab::default();
    grab.press(RIGHT, tile(0, 1), at(490, 110), MONITOR, T);
    grab.cancel();
    assert_eq!(grab.motion(at(600, 110), MONITOR), None);
    assert_eq!(grab.release(RIGHT, T), (true, None));
    assert_eq!(grab.release(RIGHT, T), (false, None));
}

#[test]
fn accepts_two_clicks_as_a_reset_and_rejects_slow_or_dragged_ones() {
    let tile = tile(0, 1);
    let click = |grab: &mut Grab, now| {
        let press = grab.press(RIGHT, tile, at(490, 110), MONITOR, now);
        grab.release(RIGHT, now);
        press
    };
    let mut grab = Grab::default();
    assert_eq!(click(&mut grab, T), Some(Press::Grabbed));
    let second = click(&mut grab, T + DOUBLE);
    assert_eq!(second, Some(Press::Reset(Action::ResetSize(tile.window))));
    // A third is a first again.
    assert_eq!(click(&mut grab, T + DOUBLE), Some(Press::Grabbed));
    let late = T + DOUBLE * 2 + Duration::from_millis(1);
    assert_eq!(click(&mut grab, late), Some(Press::Grabbed));
    grab.press(RIGHT, tile, at(490, 110), MONITOR, late);
    grab.motion(at(600, 110), MONITOR);
    grab.release(RIGHT, late);
    assert_eq!(click(&mut grab, late), Some(Press::Grabbed));
}

#[test]
fn other_buttons_are_kept_only_during_a_drag() {
    let mut grab = Grab::default();
    assert!(!grab.pressed(LEFT));
    grab.press(RIGHT, tile(0, 1), at(490, 110), MONITOR, T);
    assert!(grab.pressed(LEFT));
    assert_eq!(grab.release(LEFT, T), (true, None));
    assert!(grab.window().is_some());
}

#[test]
fn the_left_button_moves_a_float_one_to_one() {
    let mut grab = Grab::default();
    let float = float();
    grab.press(LEFT, float, at(200, 200), MONITOR, T);
    assert_eq!(grab.cursor(), Some(17));
    assert_eq!(grab.motion(at(203, 198), MONITOR), None);
    let moved = grab.motion(at(250, 190), MONITOR);
    let rect = Rect::new(150, 90, 400, 300);
    let window = float.window;
    let at = at(250, 190);
    assert_eq!(moved, Some(Action::DragFloating { window, rect, at }));
    assert_eq!(grab.release(RIGHT, T), (false, None), "another button");
    let dropped = Some(Action::DropFloating { window, rect, at });
    assert_eq!(grab.release(LEFT, T), (true, dropped));
    assert_eq!(grab.window(), None);
}

#[test]
fn a_floats_side_or_corner_is_taken_by_thirds() {
    use Horizontal::{Left, Right};
    use Vertical::{Down, Up};
    let rect = Rect::new(0, 0, 300, 300);
    let sides = |x, y| float_sides(rect, at(x, y));
    assert_eq!(sides(10, 150), Part::Float(Some(Left), None));
    assert_eq!(sides(290, 150), Part::Float(Some(Right), None));
    assert_eq!(sides(150, 10), Part::Float(None, Some(Up)));
    assert_eq!(sides(150, 290), Part::Float(None, Some(Down)));
    assert_eq!(sides(290, 290), Part::Float(Some(Right), Some(Down)));
    assert_eq!(sides(140, 160), Part::Float(Some(Left), Some(Down)));
}

#[test]
fn a_floats_far_side_stays_put() {
    let mut grab = Grab::default();
    let float = float();
    grab.press(RIGHT, float, at(110, 110), MONITOR, T);
    let asked = grab.motion(at(80, 130), MONITOR);
    let Some(Action::SizeFloating { rect, .. }) = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(rect, Rect::new(70, 120, 430, 280));
}

/// A tile taken with the left button and dragged past the threshold.
fn lifted(grab: &mut Grab) -> WindowId {
    let tile = tile(0, 1);
    grab.press(LEFT, tile, at(200, 200), MONITOR, T);
    let asked = grab.motion(at(250, 190), MONITOR);
    let rect = Rect::new(150, 90, 400, 300);
    let window = tile.window;
    let at = at(250, 190);
    assert_eq!(asked, Some(Action::Carry { window, rect, at }));
    window
}

#[test]
fn a_lifted_tile_is_dropped_where_the_pointer_lets_go() {
    let mut grab = Grab::default();
    let window = lifted(&mut grab);
    assert_eq!(grab.motion(at(600, 190), MONITOR), None, "gated");
    let at = at(600, 190);
    let dropped = Some(Action::Drop { window, at });
    assert_eq!(grab.release(LEFT, T), (true, dropped));
}

#[test]
fn a_tile_only_clicked_is_not_lifted() {
    let mut grab = Grab::default();
    grab.press(LEFT, tile(0, 1), at(200, 200), MONITOR, T);
    assert_eq!(grab.keep(), None);
    assert_eq!(grab.release(LEFT, T), (true, None));
    grab.press(LEFT, tile(0, 1), at(200, 200), MONITOR, T);
    assert_eq!(grab.cancel(), None);
}

#[test]
fn a_cancelled_lift_goes_back_and_a_kept_one_stays() {
    let mut grab = Grab::default();
    let window = lifted(&mut grab);
    assert_eq!(grab.cancel(), Some(Action::PutBack(window)));
    let window = lifted(&mut grab);
    assert_eq!(grab.keep(), Some(Action::KeepFloating(window)));
    assert_eq!(grab.keep(), None, "it is kept already");
    // Where it is, asked again as a float's; then the next motion.
    grab.frame(MONITOR);
    grab.frame(MONITOR);
    let moved = grab.motion(at(260, 190), MONITOR);
    assert!(matches!(moved, Some(Action::DragFloating { .. })));
    let stays = Some(Action::KeepFloating(window));
    assert_eq!(grab.cancel(), stays, "a float stays where it is");
}

#[test]
fn a_float_is_let_go_of_where_the_pointer_is_and_one_only_clicked_is_not() {
    let mut grab = Grab::default();
    let float = float();
    let window = float.window;
    grab.press(LEFT, float, at(200, 200), MONITOR, T);
    assert_eq!(grab.release(LEFT, T), (true, None));
    grab.press(LEFT, float, at(200, 200), MONITOR, T);
    grab.motion(at(300, 210), MONITOR);
    let still = grab.motion(at(2, 210), MONITOR);
    assert_eq!(still, None, "its picture has not been taken");
    let (rect, at) = (Rect::new(-98, 110, 400, 300), at(2, 210));
    let dropped = Action::DropFloating { window, rect, at };
    assert_eq!(grab.release(LEFT, T), (true, Some(dropped)));
}

#[test]
fn a_float_dragged_from_its_edge_has_its_own_size_under_the_pointer() {
    let mut grab = Grab::default();
    let size = Size { w: 200, h: 100 };
    let float = Target {
        loose: Some(size),
        ..float()
    };
    grab.press(LEFT, float, at(400, 103), MONITOR, T);
    assert_eq!(grab.motion(at(402, 104), MONITOR), None, "not far enough");
    // Three quarters along the top, as it was held.
    let asked = grab.motion(at(410, 113), MONITOR);
    let Some(Action::DragFloating { rect, .. }) = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(rect, Rect::new(260, 112, 200, 100));
    grab.placed(rect);
    grab.frame(MONITOR);
    let asked = grab.motion(at(420, 113), MONITOR);
    let Some(Action::DragFloating { rect, .. }) = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(rect.loc.x, 270);
}

#[test]
fn the_strip_scrolls_a_column_at_a_time_while_the_pointer_stays_at_the_side() {
    let mut grab = Grab::default();
    lifted(&mut grab);
    grab.frame(MONITOR);
    assert_eq!(grab.due(), None);
    grab.at_edge(true, T);
    assert_eq!(grab.due(), Some(T + SCROLL));
    assert!(!grab.wants_frame(), "a timer, not frames, waits for it");
    assert_eq!(grab.fire(T + SCROLL / 2), None);
    grab.at_edge(true, T + SCROLL / 2);
    let scrolled = Some(Action::ScrollCarried);
    assert_eq!(grab.fire(T + SCROLL), scrolled);
    assert_eq!(grab.due(), None, "not before its picture");
    grab.frame(MONITOR);
    assert_eq!(grab.fire(T + SCROLL * 3 / 2), None);
    assert_eq!(grab.fire(T + SCROLL * 2), scrolled);
    grab.at_edge(false, T + SCROLL * 2);
    grab.frame(MONITOR);
    assert_eq!(grab.due(), None);
}

#[test]
fn a_clients_border_takes_its_edges_and_the_release_stays_the_clients() {
    let mut grab = Grab::default();
    assert!(grab.take(LEFT, float(), Some(5), at(100, 100), MONITOR));
    assert_eq!(grab.cursor(), Some(21));
    assert!(grab.motion(at(80, 80), MONITOR).is_some());
    assert!(!grab.release(LEFT, T).0);
    assert_eq!(grab.window(), None);
}

#[test]
fn accepts_a_tiles_edge_with_a_neighbour_and_rejects_one_without() {
    let mut grab = Grab::default();
    assert!(!grab.take(LEFT, tile(0, 2), Some(1), at(100, 100), MONITOR));
    assert!(grab.take(LEFT, tile(0, 2), Some(2), at(100, 100), MONITOR));
    let asked = resized(grab.motion(at(150, 130), MONITOR));
    assert_eq!(asked, (None, Some((Vertical::Down, 330))));
}
