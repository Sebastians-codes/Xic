//! Windows opened where they were before: what a layout says of its windows,
//! and the same given back in whatever order the windows come.

use super::*;
use crate::rng::Rng;

fn tile(column: usize, row: usize) -> Seat {
    Seat {
        workspace: ws(1),
        stand: Stand::Tiled {
            column,
            row,
            width: Width::Auto,
            pinned: false,
            share: None,
        },
        fullscreen: false,
        focused: false,
    }
}

fn float(rank: usize, lying: Lying) -> Seat {
    let stand = Stand::Floating {
        rank,
        lying,
        fill: None,
        scratched: false,
    };
    Seat {
        stand,
        ..tile(0, 0)
    }
}

fn lying(x: i32, y: i32, w: i32, h: i32) -> Lying {
    Lying {
        at: Point { x, y },
        size: Size { w, h },
        area: monitor_a().work.size,
    }
}

fn reopen(desk: &mut Desk, seat: Seat) -> WindowId {
    let opened = desk
        .act(Action::Reopen(seat))
        .iter()
        .find_map(|e| match *e {
            Effect::Opened(window) => Some(window),
            _ => None,
        });
    opened.unwrap()
}

fn seats(desk: &Desk) -> Vec<Seat> {
    desk.layout.seats().map(|(_, seat)| seat).collect()
}

/// The seats given back in an order of `rng`'s, in a layout of its own.
fn given_back(seats: &[Seat], rng: &mut Rng) -> Desk {
    let mut desk = Desk::new();
    let mut left = seats.to_vec();
    while !left.is_empty() {
        let seat = left.swap_remove(rng.below(left.len()));
        reopen(&mut desk, seat);
    }
    desk
}

#[test]
fn reopening_keeps_the_order_whichever_window_comes_first() {
    let mut desk = Desk::new();
    let [c, a, b] = [2, 0, 1].map(|column| reopen(&mut desk, tile(column, 0)));
    assert_eq!(desk.strip(1), [vec![a], vec![b], vec![c]]);
    assert_eq!(
        desk.focus(),
        Some(c),
        "the first of an empty strip keeps it"
    );
}

#[test]
fn reopening_stacks_the_rows_of_one_column() {
    let mut desk = Desk::new();
    let [c, a, other, b] =
        [(1, 2), (1, 0), (0, 0), (1, 1)].map(|(column, row)| reopen(&mut desk, tile(column, row)));
    assert_eq!(desk.strip(1), [vec![other], vec![a, b, c]]);
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn reopening_beside_the_users_own_windows_leaves_the_focus() {
    let mut desk = Desk::new();
    let [own] = desk.open_n();
    let b = reopen(&mut desk, tile(1, 0));
    let a = reopen(&mut desk, tile(0, 0));
    assert_eq!(desk.strip(1), [vec![own], vec![a], vec![b]]);
    assert_eq!(desk.focus(), Some(own));
    let mut seat = tile(2, 0);
    seat.focused = true;
    let c = reopen(&mut desk, seat);
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn reopening_does_not_join_a_column_made_fullscreen() {
    let mut desk = Desk::new();
    let a = reopen(&mut desk, tile(0, 0));
    desk.act(Action::SetFullscreen {
        window: a,
        on: true,
    });
    let b = reopen(&mut desk, tile(0, 1));
    assert_eq!(desk.strip(1), [vec![a], vec![b]]);
}

#[test]
fn reopening_a_fullscreen_float_lets_it_float_again() {
    let mut desk = Desk::new();
    let mut seat = float(0, lying(50, 60, 700, 500));
    seat.fullscreen = true;
    let window = reopen(&mut desk, seat);
    assert!(desk.layout.placement(window).unwrap().fullscreen);
    assert_eq!(seats(&desk)[0].stand, seat.stand);
    desk.act(Action::SetFullscreen { window, on: false });
    let work = monitor_a().work;
    let rect = Rect::new(work.loc.x + 50, work.loc.y + 60, 700, 500);
    assert_eq!(desk.rect(window), rect);
}

#[test]
fn reopening_hides_what_the_scratchpad_had() {
    let mut desk = Desk::new();
    let hidden = |rank| Seat {
        stand: Stand::Scratchpad {
            rank,
            lying: lying(0, 0, 400, 300),
        },
        ..tile(0, 0)
    };
    let [second, first] = [1, 0].map(|rank| reopen(&mut desk, hidden(rank)));
    assert_eq!(desk.focus(), None);
    desk.act(Action::ToggleScratchpad);
    assert_eq!(desk.focus(), Some(first));
    desk.act(Action::ToggleScratchpad);
    desk.act(Action::ToggleScratchpad);
    assert_eq!(desk.focus(), Some(second));
}

#[test]
fn accepts_a_seat_on_a_screen_of_another_size() {
    let mut desk = Desk::new();
    let mut seat = float(0, lying(2000, 1200, 500, 300));
    seat.workspace = ws(6);
    let window = reopen(&mut desk, seat);
    let (work, rect) = (monitor_b().work, desk.rect(window));
    assert_eq!((rect.size.w, rect.size.h), (500, 300));
    assert_eq!((rect.right(), rect.bottom()), (work.right(), work.bottom()));
}

#[test]
fn rejects_the_nonsense_of_a_damaged_seat() {
    let mut desk = Desk::new();
    let ends = [i32::MIN, -1, 0, i32::MAX];
    for (at, size) in ends.iter().flat_map(|&a| ends.map(|b| (a, b))) {
        let area = Size { w: size, h: at };
        let lying = Lying {
            area,
            ..lying(at, at, size, size)
        };
        reopen(&mut desk, float(usize::MAX, lying));
    }
    for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300] {
        let mut seat = tile(usize::MAX, usize::MAX);
        seat.workspace = WorkspaceId(usize::MAX);
        seat.stand = Stand::Tiled {
            column: usize::MAX,
            row: usize::MAX,
            width: Width::User(bad),
            pinned: false,
            share: Some(bad),
        };
        reopen(&mut desk, seat);
    }
    assert!(seats(&desk).iter().all(|s| s.workspace == ws(1)));
}

/// Something a user does that changes where windows are.
fn step(rng: &mut Rng) -> Action {
    let way = [Horizontal::Left, Horizontal::Right][rng.below(2)];
    let to = [Vertical::Up, Vertical::Down][rng.below(2)];
    match rng.below(14) {
        0..=2 => Action::OpenWindow,
        3 => Action::ConsumeOrExpel(way),
        4 => Action::MoveColumn {
            to: way,
            cross: true,
        },
        5 => Action::MoveWindow(to),
        6 => Action::GrowWidth,
        7 => Action::CyclePresetWidth,
        8 => Action::TogglePinFull,
        9 => Action::ToggleFloating,
        10 => Action::SendToScratchpad,
        11 => Action::ToggleScratchpad,
        12 => Action::FocusWorkspace(ws(1 + rng.below(10))),
        _ => Action::FocusColumn(way),
    }
}

#[test]
fn reopening_in_any_order_gives_every_place_back() {
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut desk = Desk::new();
        for _ in 0..60 {
            desk.act(step(&mut rng));
        }
        let before = seats(&desk);
        assert!(!before.is_empty());
        let after = seats(&given_back(&before, &mut rng));
        assert_eq!(after, before, "seed {seed}\n{}", desk.layout.dump());
    }
}
