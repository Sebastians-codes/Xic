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
