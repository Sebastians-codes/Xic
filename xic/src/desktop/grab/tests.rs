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
        Part::Tile(side, edge) => (side, edge),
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
fn the_left_button_moves_a_float_one_to_one_and_leaves_a_tile() {
    let mut grab = Grab::default();
    assert_eq!(grab.press(LEFT, tile(0, 1), at(200, 200), MONITOR, T), None);
    assert!(!grab.pressed(LEFT), "nothing is held");
    let float = float();
    grab.press(LEFT, float, at(200, 200), MONITOR, T);
    assert_eq!(grab.cursor(), Some(17));
    assert_eq!(grab.motion(at(203, 198), MONITOR), None);
    let moved = grab.motion(at(250, 190), MONITOR);
    let rect = Rect::new(150, 90, 400, 300);
    let window = float.window;
    assert_eq!(moved, Some(Action::PlaceFloating { window, rect }));
    assert_eq!(grab.release(RIGHT, T), (false, None), "another button");
    assert_eq!(grab.release(LEFT, T), (true, None));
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
