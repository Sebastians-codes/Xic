use layout::{Config, Effect, Layout};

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

fn tile(row: usize, rows: usize) -> Tile {
    Tile {
        window: window(),
        rect: Rect::new(100, 100, 400, 300),
        row,
        rows,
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
    let edges_of = |row, rows, p| edges(&tile(row, rows), p);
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
    grab.press(tile(1, 2), at(110, 110), MONITOR, T);
    let asked = resized(grab.motion(at(90, 150)));
    assert_eq!(asked.0, Some((Horizontal::Left, 420)));
    assert_eq!(asked.1, Some((Vertical::Up, 260)));
}

#[test]
fn accepts_motion_past_the_threshold_and_rejects_less() {
    let mut grab = Grab::default();
    grab.press(tile(0, 2), at(490, 110), MONITOR, T);
    assert_eq!(grab.motion(at(493, 113)), None);
    assert!(!grab.wants_frame());
    let asked = resized(grab.motion(at(494, 113)));
    assert_eq!(asked, (Some((Horizontal::Right, 404)), None));
}

#[test]
fn one_change_per_picture_however_many_motions() {
    let mut grab = Grab::default();
    grab.press(tile(0, 1), at(490, 110), MONITOR, T);
    assert!(grab.motion(at(500, 110)).is_some());
    for x in 501..600 {
        assert_eq!(grab.motion(at(x, 110)), None);
    }
    assert!(grab.wants_frame());
    assert_eq!(grab.frame(1), None, "another monitor's");
    let asked = resized(grab.frame(MONITOR));
    assert_eq!(asked.0, Some((Horizontal::Right, 509)));
    // Nothing new: the next motion goes at once.
    assert_eq!(grab.frame(MONITOR), None);
    assert!(!grab.wants_frame());
    assert!(grab.motion(at(610, 110)).is_some());
}

#[test]
fn release_applies_what_was_held_back_and_ends_the_drag() {
    let mut grab = Grab::default();
    grab.press(tile(0, 1), at(490, 110), MONITOR, T);
    grab.motion(at(500, 110));
    grab.motion(at(520, 110));
    let (kept, last) = grab.release(RIGHT, T);
    assert!(kept);
    assert_eq!(resized(last).0, Some((Horizontal::Right, 430)));
    assert_eq!(grab.window(), None);
    assert_eq!(grab.motion(at(600, 110)), None);
}

#[test]
fn a_cancelled_drag_still_keeps_the_release() {
    let mut grab = Grab::default();
    grab.press(tile(0, 1), at(490, 110), MONITOR, T);
    grab.cancel();
    assert_eq!(grab.motion(at(600, 110)), None);
    assert_eq!(grab.release(RIGHT, T), (true, None));
    assert_eq!(grab.release(RIGHT, T), (false, None));
}

#[test]
fn accepts_two_clicks_as_a_reset_and_rejects_slow_or_dragged_ones() {
    let tile = tile(0, 1);
    let click = |grab: &mut Grab, now| {
        let press = grab.press(tile, at(490, 110), MONITOR, now);
        grab.release(RIGHT, now);
        press
    };
    let mut grab = Grab::default();
    assert_eq!(click(&mut grab, T), Press::Grabbed);
    let second = click(&mut grab, T + DOUBLE);
    assert_eq!(second, Press::Reset(Action::ResetSize(tile.window)));
    // A third is a first again.
    assert_eq!(click(&mut grab, T + DOUBLE), Press::Grabbed);
    let late = T + DOUBLE * 2 + Duration::from_millis(1);
    assert_eq!(click(&mut grab, late), Press::Grabbed);
    grab.press(tile, at(490, 110), MONITOR, late);
    grab.motion(at(600, 110));
    grab.release(RIGHT, late);
    assert_eq!(click(&mut grab, late), Press::Grabbed);
}

#[test]
fn other_buttons_are_kept_only_during_a_drag() {
    let mut grab = Grab::default();
    assert!(!grab.pressed(LEFT));
    grab.press(tile(0, 1), at(490, 110), MONITOR, T);
    assert!(grab.pressed(LEFT));
    assert_eq!(grab.release(LEFT, T), (true, None));
    assert!(grab.window().is_some());
}
