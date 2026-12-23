//! The strip and the workspaces held by fingers: following them, the rubber
//! band at the ends, and where they settle when let go.

use super::*;

/// The view that shows the third of four half columns at the right edge.
const ONE_ON: i32 = 1278;
const HEIGHT: i32 = 1600;
const THROW: Duration = Duration::from_millis(300);

/// Four half columns, the first focused, the view at the start.
fn four() -> (Desk, [WindowId; 4]) {
    let mut desk = Desk::new();
    let windows = desk.open_n();
    (0..3).for_each(|_| desk.left());
    (desk, windows)
}

fn drag(desk: &mut Desk, what: Swipe, by: f64) {
    desk.act_moving(Action::Grab(what));
    desk.act_moving(Action::Drag(by));
}

fn let_go(desk: &mut Desk, velocity: f64) {
    desk.act_moving(Action::LetGo {
        velocity,
        throw: THROW,
    });
}

fn settle(desk: &mut Desk) {
    desk.tick(Duration::from_secs(5));
    assert!(!desk.layout.animating(), "{}", desk.layout.dump());
}

#[test]
fn a_held_strip_follows_the_fingers_and_stays_where_they_rest() {
    let (mut desk, [a, ..]) = four();
    let x = desk.rect(a).loc.x;
    drag(&mut desk, Swipe::Strip, -300.0);
    assert_eq!((desk.offset(1), desk.rect(a).loc.x), (300, x - 300));
    assert!(!desk.layout.animating(), "held still, nothing moves");
    desk.act_moving(Action::Drag(100.0));
    assert_eq!(desk.offset(1), 200);
}

#[test]
fn a_strip_pulled_past_its_end_gives_less_and_springs_back() {
    let (mut desk, _) = four();
    drag(&mut desk, Swipe::Strip, 500.0);
    let past = desk.offset(1);
    assert!(past < 0 && past > -500, "{past}");
    let_go(&mut desk, 0.0);
    assert!(desk.layout.animating());
    settle(&mut desk);
    assert_eq!(desk.offset(1), 0);
}

#[test]
fn a_slow_release_settles_on_the_nearest_column() {
    let (mut desk, [a, ..]) = four();
    drag(&mut desk, Swipe::Strip, -200.0);
    let_go(&mut desk, 0.0);
    settle(&mut desk);
    assert_eq!((desk.offset(1), desk.focus()), (0, Some(a)));
}

#[test]
fn a_flick_carries_on_and_takes_the_focus_along() {
    let (mut desk, [_, _, c, _]) = four();
    drag(&mut desk, Swipe::Strip, -100.0);
    // 100 px there, 4000 px/s: 0.3 s further is beyond the third column.
    let_go(&mut desk, -4000.0);
    assert!(desk.layout.animating());
    assert_eq!(desk.offset(1), 100, "from where it was");
    settle(&mut desk);
    assert_eq!((desk.view(1), desk.offset(1)), (ONE_ON, ONE_ON));
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn a_focused_column_still_in_sight_keeps_the_focus() {
    let (mut desk, [_, b, ..]) = four();
    desk.right();
    drag(&mut desk, Swipe::Strip, -100.0);
    let_go(&mut desk, 0.0);
    settle(&mut desk);
    assert_eq!((desk.offset(1), desk.focus()), (0, Some(b)));
}

#[test]
fn another_action_lets_go_of_the_strip() {
    let (mut desk, [_, b, ..]) = four();
    drag(&mut desk, Swipe::Strip, -900.0);
    // The keys take the strip from where the fingers left it.
    desk.act(Action::FocusColumn(Horizontal::Right));
    assert_eq!((desk.focus(), desk.offset(1)), (Some(b), 900));
    desk.act(Action::Drag(-300.0));
    assert_eq!(desk.offset(1), 900, "no longer held");
}

/// Workspace 1 and 2, a window each, showing the first.
fn two_workspaces() -> (Desk, [WindowId; 2]) {
    let mut desk = Desk::with(Config {
        animate_windows: true,
        ..config(5)
    });
    let a = desk.open();
    desk.go(2);
    let b = desk.open();
    desk.go(1);
    (desk, [a, b])
}

fn y(desk: &Desk, window: WindowId) -> i32 {
    desk.layout.drawn(window).expect("drawn").loc.y
}

#[test]
fn held_workspaces_show_the_next_one_coming_and_wake_it() {
    let (mut desk, [a, b]) = two_workspaces();
    let rest = y(&desk, a);
    desk.act_moving(Action::Grab(Swipe::Workspaces));
    let effects = desk.act_moving(Action::Drag(-400.0));
    let woken = Effect::Visibility {
        window: b,
        visible: true,
    };
    assert!(effects.contains(&woken), "{effects:?}");
    assert_eq!(
        (y(&desk, a), y(&desk, b)),
        (rest - 400, rest - 400 + HEIGHT)
    );
    assert_eq!(desk.layout.leaving(&name_a()), Some(ws(2)));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert!(!desk.layout.animating());
}

#[test]
fn past_half_way_the_workspace_changes_and_before_it_springs_back() {
    for (travel, velocity, ends_on) in [(-900.0, 0.0, 2), (-700.0, 0.0, 1), (-100.0, -4000.0, 2)] {
        let (mut desk, [a, b]) = two_workspaces();
        let rest = y(&desk, a);
        drag(&mut desk, Swipe::Workspaces, travel);
        let_go(&mut desk, velocity);
        let shown = if ends_on == 2 { b } else { a };
        let from = if ends_on == 2 {
            rest + travel as i32 + HEIGHT
        } else {
            rest + travel as i32
        };
        assert_eq!(y(&desk, shown), from, "no jump at the release");
        settle(&mut desk);
        assert_eq!(
            desk.active(&id_a()),
            Some(ws(ends_on)),
            "{travel} {velocity}"
        );
        assert_eq!(y(&desk, shown), rest);
        assert_eq!(desk.layout.leaving(&name_a()), None);
    }
}

#[test]
fn the_first_workspace_has_nothing_above() {
    let (mut desk, [a, _]) = two_workspaces();
    let rest = y(&desk, a);
    drag(&mut desk, Swipe::Workspaces, 1000.0);
    let past = y(&desk, a) - rest;
    assert!(past > 0 && past < 400, "{past}");
    assert_eq!(desk.layout.leaving(&name_a()), None);
    let_go(&mut desk, 9000.0);
    settle(&mut desk);
    assert_eq!((desk.active(&id_a()), y(&desk, a)), (Some(ws(1)), rest));
}

#[test]
fn a_client_sizing_its_window_takes_nothing_from_the_fingers() {
    let (mut desk, [a, ..]) = four();
    drag(&mut desk, Swipe::Strip, -300.0);
    let size = Size { w: 400, h: 300 };
    desk.act_moving(Action::ClientResized {
        window: a,
        size,
        answer: false,
    });
    let (min, max) = (size, size);
    desk.act_moving(Action::SetLimits {
        window: a,
        min,
        max,
    });
    desk.act_moving(Action::Drag(100.0));
    assert_eq!(desk.offset(1), 200);
}
