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
