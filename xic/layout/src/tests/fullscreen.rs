use super::*;

#[test]
fn fullscreen_covers_monitor() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.rect(b), monitor_a().rect);
    assert!(desk.effects.contains(&Effect::Configure {
        window: b,
        size: monitor_a().rect.size,
        fullscreen: true,
        floating: false,
    }));
}

#[test]
fn fullscreen_covers_monitor_beside_others() {
    let mut desk = Desk::new();
    desk.go(6);
    desk.open_n::<3>();
    desk.left();
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.rect(desk.focus().unwrap()), monitor_b().rect);
    desk.left();
    desk.right();
    assert_eq!(desk.rect(desk.focus().unwrap()), monitor_b().rect);
}

#[test]
fn fullscreen_restores_width() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::CyclePresetWidth);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.width(b), TWO_THIRDS);
    desk.act(Action::TogglePinFull);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.width(b), WHOLE);
    assert!(desk.layout.workspace(ws(1)).unwrap().columns()[1].pinned());
}

#[test]
fn fullscreen_in_stack_takes_own_column() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::ToggleFullscreen);
    assert_eq!(desk.strip(1), [[a], [b]]);
    assert_eq!(desk.rect(b), monitor_a().rect);
}

#[test]
fn fullscreen_ends_when_consumed() {
    let mut desk = Desk::new();
    desk.open_n::<2>();
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    let columns = desk.layout.workspace(ws(1)).unwrap().columns();
    assert!(columns.iter().all(|c| !c.fullscreen()));
}

#[test]
fn fullscreen_ends_on_resize() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::CyclePresetWidth);
    assert_eq!(desk.width(b), TWO_THIRDS);
}

#[test]
fn fullscreen_asked_by_a_window_keeps_focus_where_it_is() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.right();
    desk.act(Action::SetFullscreen {
        window: b,
        on: true,
    });
    assert_eq!(desk.focus(), Some(c));
    assert_eq!(desk.strip(1), [[a], [b], [c]]);
    assert_eq!(desk.rect(b).size, monitor_a().rect.size);
    desk.act(Action::SetFullscreen {
        window: b,
        on: false,
    });
    assert_eq!(desk.width(b), HALF);
}

#[test]
fn fullscreen_asked_twice_or_of_a_gone_window_changes_nothing() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::SetFullscreen {
        window: b,
        on: false,
    });
    assert!(desk.effects.is_empty());
    desk.act(Action::CloseWindow(a));
    desk.act(Action::SetFullscreen {
        window: a,
        on: true,
    });
    assert!(desk.effects.is_empty());
}

#[test]
fn new_window_size_is_what_the_next_window_gets() {
    let mut desk = Desk::new();
    for _ in 0..2 {
        let promised = desk.layout.new_window_size().unwrap();
        let window = desk.open();
        assert_eq!(desk.rect(window).size, promised);
    }
    assert_eq!(Desk::unplugged(config(5)).layout.new_window_size(), None);
}

/// A half column beside a fullscreen one, the half one focused: the
/// fullscreen one shows only in part.
fn fullscreen_partly_in_view() -> (Desk, [WindowId; 2]) {
    let mut desk = Desk::new();
    let windows = desk.open_n();
    desk.act(Action::ToggleFullscreen);
    desk.left();
    let sticks_out = desk.rect(windows[1]);
    assert!(sticks_out.loc.x > 0 && sticks_out.loc.x < monitor_a().rect.right());
    (desk, windows)
}

#[test]
fn pointing_at_a_fullscreen_window_partly_in_view_scrolls_all_of_it_in() {
    let (mut desk, [_, full]) = fullscreen_partly_in_view();
    let before = desk.offset(1);
    desk.act_moving(Action::PointerFocus(full));
    assert_eq!(desk.focus(), Some(full));
    assert_eq!(desk.offset(1), before, "it glides there, no jump");
    assert!(desk.layout.animating());
    desk.tick(Duration::from_secs(1));
    assert_eq!(desk.rect(full), monitor_a().rect);
}

/// Centred, so that a half column sticks out on the left and the fullscreen
/// one on the right.
#[test]
fn pointing_at_another_window_partly_in_view_beside_a_fullscreen_one_scrolls_nothing() {
    let mut desk = Desk::with(Config {
        view_mode: ViewMode::Center,
        ..config(5)
    });
    let [half, _, full] = desk.open_n();
    desk.act(Action::ToggleFullscreen);
    desk.left();
    let view = desk.view(1);
    assert!(desk.rect(half).loc.x < 0 && desk.rect(half).right() > 0);
    assert!(desk.rect(full).loc.x < monitor_a().rect.right());
    desk.act_moving(Action::PointerFocus(half));
    assert_eq!(desk.focus(), Some(half));
    assert!(!desk.layout.animating());
    assert_eq!((desk.view(1), desk.offset(1)), (view, view));
}

/// A half column beside one pinned to full width, the half one focused: the
/// pinned one shows only in part.
fn pinned_partly_in_view(config: Config) -> (Desk, [WindowId; 2]) {
    let mut desk = Desk::with(config);
    let windows = desk.open_n();
    desk.act(Action::TogglePinFull);
    desk.left();
    let sticks_out = desk.rect(windows[1]);
    assert!(sticks_out.loc.x > 0 && sticks_out.loc.x < monitor_a().rect.right());
    assert!(sticks_out.right() > monitor_a().rect.right());
    (desk, windows)
}

#[test]
fn pointing_at_a_pinned_window_partly_in_view_scrolls_all_of_it_in() {
    for view_mode in [ViewMode::SnapToEdge, ViewMode::Center] {
        let (mut desk, [_, full]) = pinned_partly_in_view(Config {
            view_mode,
            ..config(5)
        });
        let before = desk.offset(1);
        desk.act_moving(Action::PointerFocus(full));
        assert_eq!(desk.focus(), Some(full));
        assert_eq!(desk.offset(1), before, "it glides there, no jump");
        assert!(desk.layout.animating());
        desk.tick(Duration::from_secs(1));
        let (rect, work) = (desk.rect(full), monitor_a().work);
        assert!(rect.loc.x >= work.loc.x && rect.right() <= work.right());
    }
}

/// Sized by the pointer, the column is pinned no more, and the strip stays
/// put however wide it has become.
#[test]
fn pointing_at_a_window_of_full_width_that_is_not_pinned_scrolls_nothing() {
    let (mut desk, [half, wide]) = pinned_partly_in_view(config(5));
    desk.right();
    desk.act(Action::ResizeTiled {
        window: wide,
        width: Some((Horizontal::Right, 1 << 14)),
        height: None,
    });
    desk.act(Action::Activate(half));
    let view = desk.view(1);
    assert!(desk.rect(wide).right() > monitor_a().rect.right());
    desk.act_moving(Action::PointerFocus(wide));
    assert_eq!(desk.focus(), Some(wide));
    assert!(!desk.layout.animating());
    assert_eq!((desk.view(1), desk.offset(1)), (view, view));
}
