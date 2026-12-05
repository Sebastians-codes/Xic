//! Windows sliding to new places, and workspaces sliding past on a switch:
//! where they are drawn while the layout already has them at rest.

use super::*;

const FRAME: Duration = Duration::from_millis(6);

fn animated() -> Desk {
    Desk::with(Config {
        animate_windows: true,
        ..config(5)
    })
}

fn drawn(desk: &Desk, window: WindowId) -> Rect {
    desk.layout.drawn(window).expect("drawn")
}

/// The x where a window is drawn on every frame until it rests.
fn slide(desk: &mut Desk, window: WindowId) -> Vec<i32> {
    let mut xs = vec![drawn(desk, window).loc.x];
    for _ in 0..200 {
        if !desk.layout.animating() {
            return xs;
        }
        desk.tick(FRAME);
        xs.push(drawn(desk, window).loc.x);
    }
    panic!("still moving after 200 frames: {xs:?}");
}

#[test]
fn motion_a_moved_column_slides_from_where_it_was() {
    let mut desk = animated();
    let [a, b] = desk.open_n();
    let (from_a, from_b) = (desk.rect(a).loc.x, desk.rect(b).loc.x);
    desk.act_moving(Action::MoveColumn {
        to: Horizontal::Left,
        cross: false,
    });
    assert_eq!(drawn(&desk, b).loc.x, from_b, "drawn where it was");
    assert_eq!(drawn(&desk, a).loc.x, from_a);
    assert!(desk.layout.animating());
    let xs = slide(&mut desk, b);
    assert!(xs.windows(2).all(|w| w[0] >= w[1]), "{xs:?}");
    assert_eq!(xs.last(), Some(&desk.rect(b).loc.x));
    assert_eq!(drawn(&desk, a), desk.rect(a));
}

#[test]
fn motion_closing_a_window_moves_no_other_at_once() {
    let mut desk = Desk::with(Config {
        animate_windows: true,
        default_width: 1.0 / 3.0,
        ..config(5)
    });
    let [a, b, c, d] = desk.open_n();
    desk.left();
    let before = [a, c, d].map(|w| drawn(&desk, w));
    desk.act_moving(Action::CloseWindow(b));
    assert_eq!([a, c, d].map(|w| drawn(&desk, w)), before, "no jump");
    let xs = slide(&mut desk, a);
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "{xs:?}");
    assert_ne!(drawn(&desk, a), before[0], "came into view");
    assert_eq!(
        [a, c, d].map(|w| drawn(&desk, w)),
        [a, c, d].map(|w| desk.rect(w))
    );
}

#[test]
fn motion_a_new_change_takes_over_from_where_it_is() {
    let mut desk = animated();
    let [_, b] = desk.open_n();
    let left = Action::MoveColumn {
        to: Horizontal::Left,
        cross: false,
    };
    let right = Action::MoveColumn {
        to: Horizontal::Right,
        cross: false,
    };
    let home = desk.rect(b).loc.x;
    desk.act_moving(left);
    desk.tick(FRAME * 5);
    let mid = drawn(&desk, b).loc.x;
    assert!(mid < home && mid > 4, "{mid}");
    desk.act_moving(right);
    assert_eq!(drawn(&desk, b).loc.x, mid, "no jump");
    let xs = slide(&mut desk, b);
    assert_eq!(xs.last(), Some(&home));
}

#[test]
fn motion_scrolling_alone_slides_no_window() {
    let mut desk = animated();
    let windows: [WindowId; 4] = desk.open_n();
    for _ in 0..3 {
        desk.left();
    }
    desk.right();
    desk.act_moving(Action::FocusColumn(Horizontal::Right));
    for _ in 0..100 {
        for &w in &windows {
            assert_eq!(drawn(&desk, w), desk.rect(w), "only the view moves");
        }
        desk.tick(FRAME);
    }
}

#[test]
fn motion_the_focused_window_stays_still_when_a_column_left_of_it_goes() {
    let mut desk = animated();
    let [a, b, c, d] = desk.open_n();
    desk.left();
    assert_eq!(desk.focus(), Some(c));
    let (at_c, at_b) = (drawn(&desk, c), drawn(&desk, b));
    desk.act_moving(Action::CloseWindow(a));
    assert_eq!(drawn(&desk, c), at_c);
    assert_eq!(drawn(&desk, b), at_b, "drawn where it was, then slides");
    desk.tick(Duration::from_secs(5));
    assert_eq!(drawn(&desk, d), desk.rect(d));
    assert_eq!(drawn(&desk, b), desk.rect(b));
}

#[test]
fn motion_off_everything_jumps() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act_moving(Action::MoveColumn {
        to: Horizontal::Left,
        cross: false,
    });
    for _ in 0..100 {
        assert_eq!(drawn(&desk, a), desk.rect(a));
        assert_eq!(drawn(&desk, b), desk.rect(b));
        desk.tick(FRAME);
    }
    desk.act_moving(Action::FocusWorkspace(ws(2)));
    assert_eq!(desk.layout.leaving(&name_a()), None);
}

#[test]
fn motion_turning_it_off_stops_what_moves() {
    let mut desk = animated();
    let [_, b] = desk.open_n();
    desk.act_moving(Action::MoveColumn {
        to: Horizontal::Left,
        cross: false,
    });
    desk.act_moving(Action::Tune(Tune::AnimateWindows(false)));
    assert_eq!(drawn(&desk, b), desk.rect(b));
}

#[test]
fn motion_settled_asks_for_no_frames() {
    let mut desk = animated();
    desk.open_n::<2>();
    let a = desk.layout.monitor_key(&id_a()).unwrap();
    let moving = desk.act_moving(Action::MoveColumn {
        to: Horizontal::Left,
        cross: false,
    });
    assert!(moving.contains(&Effect::Animate(a)));
    assert!(desk.tick(FRAME).contains(&Effect::Redraw(a)));
    desk.tick(Duration::from_secs(5));
    assert!(!desk.effects.contains(&Effect::Animate(a)));
    assert_eq!(desk.tick(FRAME), []);
}

#[test]
fn motion_a_switch_slides_the_workspaces_past() {
    let mut desk = animated();
    let one = desk.open();
    desk.go(2);
    let two = desk.open();
    desk.go(1);
    let rest = desk.rect(one);
    desk.act_moving(Action::FocusWorkspace(ws(2)));
    assert_eq!(desk.layout.leaving(&name_a()), Some(ws(1)));
    // Down the list: the new one comes up from below, the old one goes up.
    assert_eq!(drawn(&desk, one), rest, "starts where it was");
    assert_eq!(drawn(&desk, two).loc.y, desk.rect(two).loc.y + 1600);
    desk.tick(FRAME * 5);
    let (y1, y2) = (drawn(&desk, one).loc.y, drawn(&desk, two).loc.y);
    assert!(y1 < rest.loc.y && y2 > desk.rect(two).loc.y, "{y1} {y2}");
    assert_eq!(y2 - y1, 1600, "they move together");
    desk.tick(Duration::from_secs(5));
    assert_eq!(desk.layout.leaving(&name_a()), None);
    assert_eq!(drawn(&desk, two), desk.rect(two));
    assert!(!desk.layout.animating());
}

#[test]
fn motion_a_switch_up_comes_from_above() {
    let mut desk = animated();
    let one = desk.open();
    desk.go(2);
    desk.open();
    desk.act_moving(Action::FocusWorkspace(ws(1)));
    assert_eq!(drawn(&desk, one).loc.y, desk.rect(one).loc.y - 1600);
}

#[test]
fn motion_a_new_window_does_not_slide() {
    let mut desk = animated();
    desk.open();
    let opened = desk
        .act_moving(Action::OpenWindow)
        .iter()
        .find_map(|e| match e {
            Effect::Opened(w) => Some(*w),
            _ => None,
        });
    let new = opened.unwrap();
    assert_eq!(drawn(&desk, new), desk.rect(new));
}
