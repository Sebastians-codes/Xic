use super::*;

#[test]
fn width_preset_cycles() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let seen: Vec<_> = (0..4)
        .map(|_| {
            desk.act(Action::CyclePresetWidth);
            desk.width(b)
        })
        .collect();
    assert_eq!(seen, [TWO_THIRDS, WHOLE, THIRD, HALF]);
}

#[test]
fn width_step_plus_minus() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::GrowWidth);
    assert_eq!(desk.width(b), 1529);
    desk.act(Action::ShrinkWidth);
    assert_eq!(desk.width(b), HALF);
    for _ in 0..20 {
        desk.act(Action::ShrinkWidth);
    }
    assert_eq!(desk.width(b), 251);
    for _ in 0..20 {
        desk.act(Action::GrowWidth);
    }
    assert_eq!(desk.width(b), WHOLE);
}

#[test]
fn width_set_by_user_marks_user() {
    for action in [
        Action::CyclePresetWidth,
        Action::GrowWidth,
        Action::ShrinkWidth,
    ] {
        let mut desk = Desk::new();
        let a = desk.open();
        desk.act(action.clone());
        let chosen = desk.width(a);
        let b = desk.open();
        desk.act(Action::CloseWindow(b));
        let column = &desk.layout.workspace(ws(1)).unwrap().columns()[0];
        assert!(matches!(column.width(), Width::User(_)), "{action:?}");
        assert_eq!(desk.width(a), chosen, "{action:?}");
    }
}

#[test]
fn gaps_respected() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.rect(a), Rect::new(4, BAR + 4, HALF, 1560));
    assert_eq!(desk.rect(b), Rect::new(1282, BAR + 4, HALF, 778));
    assert_eq!(desk.rect(c), Rect::new(1282, BAR + 786, HALF, 778));
    assert_eq!(desk.rect(c).bottom(), 1600 - 4);
    assert_eq!(desk.rect(c).right(), 2560 - 4);
}

#[test]
fn gaps_three_thirds_fit() {
    let mut desk = Desk::new();
    let windows: [WindowId; 3] = desk.open_n();
    for _ in 0..3 {
        // ½ → ⅔ → full → ⅓
        desk.act(Action::CyclePresetWidth);
    }
    for _ in 0..2 {
        desk.left();
        for _ in 0..3 {
            desk.act(Action::CyclePresetWidth);
        }
    }
    assert_eq!(desk.view(1), 0);
    assert_eq!(desk.rect(windows[0]).loc.x, 4);
    assert_eq!(desk.rect(windows[2]).right(), 2556);
}
