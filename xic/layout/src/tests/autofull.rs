use super::*;

/// R from full: ⅓, ½, ⅔.
fn set_two_thirds(desk: &mut Desk) {
    for _ in 0..3 {
        desk.act(Action::CyclePresetWidth);
    }
}

#[test]
fn autofull_lone_window_is_full() {
    let mut desk = Desk::new();
    let window = desk.open();
    assert_eq!(desk.width(window), WHOLE);
}

#[test]
fn autofull_second_window_shrinks_in_same_step() {
    let mut desk = Desk::new();
    let a = desk.open();
    let b = desk.open();
    let sizes: Vec<_> = desk
        .effects
        .iter()
        .filter_map(|e| match e {
            Effect::Configure { window, size, .. } => Some((*window, size.w)),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [(a, HALF), (b, HALF)]);
    assert_eq!(desk.rect(a).loc.x, 4);
    assert_eq!(desk.rect(b).loc.x, desk.rect(a).right() + 4);
}

#[test]
fn autofull_no_view_jump() {
    let mut desk = Desk::new();
    let a = desk.open();
    let before = (desk.view(1), desk.rect(a).loc);
    desk.act_moving(Action::OpenWindow);
    assert!(!desk.layout.animating());
    assert_eq!((desk.view(1), desk.rect(a).loc), before);
}

#[test]
fn autofull_user_width_kept() {
    let mut desk = Desk::new();
    let a = desk.open();
    set_two_thirds(&mut desk);
    let b = desk.open();
    assert_eq!(desk.width(a), TWO_THIRDS);
    assert_eq!(desk.width(b), HALF);
}

#[test]
fn autofull_back_to_full_when_alone() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.width(a), WHOLE);
}

#[test]
fn autofull_user_width_not_grown_when_alone() {
    let mut desk = Desk::new();
    let a = desk.open();
    set_two_thirds(&mut desk);
    let b = desk.open();
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.width(a), TWO_THIRDS);
}

#[test]
fn autofull_per_workspace() {
    let mut desk = Desk::new();
    let three: [WindowId; 3] = desk.open_n();
    desk.go(2);
    let lone = desk.open();
    assert_eq!(desk.width(lone), WHOLE);
    assert!(three.iter().all(|&w| desk.width(w) == HALF));
}

#[test]
fn autofull_a_lone_stack_is_full() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!((desk.width(a), desk.width(b)), (WHOLE, WHOLE));
    let c = desk.open();
    assert_eq!([a, b, c].map(|w| desk.width(w)), [HALF; 3]);
    desk.act(Action::CloseWindow(c));
    assert_eq!(desk.width(a), WHOLE);
    // One the user gave a width keeps that.
    desk.act(Action::CyclePresetWidth);
    assert_eq!((desk.width(a), desk.width(b)), (THIRD, THIRD));
}

#[test]
fn autofull_floating_ignored() {
    let mut desk = Desk::new();
    let tiled = desk.open();
    desk.act(Action::OpenFloating {
        parent: None,
        size: Size { w: 400, h: 300 },
    });
    assert_eq!(desk.width(tiled), WHOLE);
}
