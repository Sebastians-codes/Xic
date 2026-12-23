//! Sizes given by dragging: a tile's column width and its row's height.

use super::*;

fn resize(
    desk: &mut Desk,
    window: WindowId,
    width: Option<(Horizontal, i32)>,
    height: Option<(Vertical, i32)>,
) {
    desk.act(Action::ResizeTiled {
        window,
        width,
        height,
    });
}

/// A window alone and a column of three right of it.
fn stack(desk: &mut Desk) -> [WindowId; 4] {
    let windows = desk.open_n();
    desk.left();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.right();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    let [a, b, c, d] = windows;
    assert_eq!(desk.strip(1), [vec![a], vec![b, c, d]]);
    windows
}

fn heights(desk: &Desk, windows: [WindowId; 3]) -> [i32; 3] {
    windows.map(|w| desk.rect(w).size.h)
}

#[test]
fn a_dragged_side_moves_and_the_other_stays() {
    for side in [Horizontal::Left, Horizontal::Right] {
        let mut desk = Desk::new();
        let [_, b, _, _] = desk.open_n();
        desk.left();
        desk.left();
        let before = desk.rect(b);
        let view = desk.view(1);
        resize(&mut desk, b, Some((side, before.size.w - 100)), None);
        let after = desk.rect(b);
        assert_eq!(after.size.w, before.size.w - 100, "{side:?}");
        match side {
            Horizontal::Left => assert_eq!(after.right(), before.right()),
            Horizontal::Right => assert_eq!((after.loc.x, desk.view(1)), (before.loc.x, view)),
        }
    }
}

#[test]
fn at_the_strips_end_the_other_side_moves_rather_than_leave_a_blank() {
    let mut desk = Desk::new();
    let [_, _, c] = desk.open_n();
    let before = desk.rect(c);
    resize(
        &mut desk,
        c,
        Some((Horizontal::Right, before.size.w - 100)),
        None,
    );
    let after = desk.rect(c);
    assert_eq!(
        (after.size.w, after.right()),
        (before.size.w - 100, before.right())
    );
}

#[test]
fn a_dragged_width_is_the_users_and_stops_at_the_screen() {
    let mut desk = Desk::new();
    let a = desk.open();
    resize(&mut desk, a, Some((Horizontal::Right, 100_000)), None);
    assert_eq!(desk.width(a), WHOLE);
    let column = &desk.layout.workspace(ws(1)).unwrap().columns()[0];
    assert!(matches!(column.width(), Width::User(_)));
}

#[test]
fn a_dragged_row_edge_takes_from_the_neighbour_there() {
    let mut desk = Desk::new();
    let [_, b, c, d] = stack(&mut desk);
    let [hb, hc, hd] = heights(&desk, [b, c, d]);
    resize(&mut desk, c, None, Some((Vertical::Down, hc + 100)));
    assert_eq!(heights(&desk, [b, c, d]), [hb, hc + 100, hd - 100]);
    resize(&mut desk, c, None, Some((Vertical::Up, hc)));
    assert_eq!(heights(&desk, [b, c, d]), [hb + 100, hc, hd - 100]);
    assert_eq!(desk.rect(d).bottom(), 1600 - 4);
}

#[test]
fn a_neighbour_keeps_a_least_height() {
    let mut desk = Desk::new();
    let [_, b, c, d] = stack(&mut desk);
    resize(&mut desk, b, None, Some((Vertical::Down, 100_000)));
    let [_, hc, hd] = heights(&desk, [b, c, d]);
    assert_eq!(hc, 40);
    assert!(hd > 40);
}

#[test]
fn a_new_row_takes_an_average_share() {
    let mut desk = Desk::new();
    let [a, b, c, d] = stack(&mut desk);
    resize(&mut desk, b, None, Some((Vertical::Down, 700)));
    desk.act(Action::FocusColumn(Horizontal::Left));
    desk.act(Action::ConsumeOrExpel(Horizontal::Right));
    assert_eq!(desk.strip(1), [vec![b, c, d, a]]);
    let total: i32 = [b, c, d, a].iter().map(|&w| desk.rect(w).size.h).sum();
    assert_eq!(total, 1600 - BAR - 5 * 4);
    assert!(desk.rect(a).size.h > 300, "{}", desk.rect(a).size.h);
}

#[test]
fn reset_gives_the_default_width_and_even_rows() {
    let mut desk = Desk::new();
    let [_, b, c, d] = stack(&mut desk);
    let before = heights(&desk, [b, c, d]);
    let width = desk.width(b);
    resize(
        &mut desk,
        b,
        Some((Horizontal::Right, 400)),
        Some((Vertical::Down, 700)),
    );
    desk.act(Action::ResetSize(b));
    assert_eq!(heights(&desk, [b, c, d]), before);
    assert_eq!(desk.width(b), width);
}

#[test]
fn a_resize_jumps_without_gliding() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act_moving(Action::ResizeTiled {
        window: b,
        width: Some((Horizontal::Left, 600)),
        height: None,
    });
    assert!(!desk.layout.animating(), "{}", desk.layout.dump());
}

/// A float of `size` at (100, 100).
fn float(desk: &mut Desk, size: (i32, i32)) -> WindowId {
    let window = desk.open();
    let rect = Rect::new(100, 100, size.0, size.1);
    desk.act(Action::PlaceFloating { window, rect });
    window
}

#[test]
fn a_float_keeps_the_side_across_from_the_one_dragged_also_at_its_limits() {
    let mut desk = Desk::new();
    let window = float(&mut desk, (600, 400));
    desk.act(Action::SetLimits {
        window,
        min: Size { w: 500, h: 300 },
        max: Size::default(),
    });
    desk.act(Action::SizeFloating {
        window,
        rect: Rect::new(600, 450, 100, 50),
        from: (Some(Horizontal::Left), Some(Vertical::Up)),
    });
    let rect = desk.rect(window);
    assert_eq!((rect.size.w, rect.size.h), (500, 300));
    assert_eq!((rect.right(), rect.bottom()), (700, 500));
}

#[test]
fn reset_gives_a_float_its_default_size_about_its_middle() {
    let mut desk = Desk::new();
    let window = float(&mut desk, (600, 400));
    desk.act(Action::ResetSize(window));
    let rect = desk.rect(window);
    assert_eq!(rect.size, Size { w: 1536, h: 1097 });
}

#[test]
fn a_float_pulled_from_the_top_left_keeps_the_far_corner_when_its_app_takes_less() {
    let mut desk = Desk::new();
    let window = float(&mut desk, (600, 400));
    desk.act(Action::SizeFloating {
        window,
        rect: Rect::new(150, 150, 550, 350),
        from: (Some(Horizontal::Left), Some(Vertical::Up)),
    });
    let size = Size { w: 540, h: 341 };
    desk.act(Action::ClientDrew { window, size });
    let rect = desk.rect(window);
    // It is still asked for the whole, and lies where the less of it ends.
    assert_eq!(rect, Rect::new(160, 159, 550, 350));
    let whole = Size { w: 550, h: 350 };
    desk.act(Action::ClientDrew {
        window,
        size: whole,
    });
    assert_eq!(desk.rect(window).loc, Point { x: 150, y: 150 });
}

#[test]
fn a_float_pulled_from_the_bottom_right_or_since_moved_stays_where_it_is() {
    let mut desk = Desk::new();
    let window = float(&mut desk, (600, 400));
    desk.act(Action::SizeFloating {
        window,
        rect: Rect::new(100, 100, 550, 350),
        from: (Some(Horizontal::Right), Some(Vertical::Down)),
    });
    let size = Size { w: 540, h: 341 };
    assert!(!desk.layout.drew_off(window, size));
    desk.act(Action::SizeFloating {
        window,
        rect: Rect::new(150, 150, 500, 300),
        from: (Some(Horizontal::Left), Some(Vertical::Up)),
    });
    let rect = Rect::new(300, 300, 500, 300);
    desk.act(Action::PlaceFloating { window, rect });
    assert!(!desk.layout.drew_off(window, size));
}
