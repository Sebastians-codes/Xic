//! Minimizing: out of sight, and back where it was.

use super::*;

fn minimize(desk: &mut Desk, window: WindowId) {
    desk.act(Action::Minimize(window));
    assert!(desk.layout.placement(window).is_none());
}

fn columns(desk: &Desk) -> Vec<Vec<WindowId>> {
    let strip = desk.layout.workspace(desk.layout.current_workspace());
    let columns = strip.unwrap().columns().iter();
    columns.map(|c| c.windows().to_vec()).collect()
}

#[test]
fn a_tile_leaves_the_strip_and_comes_back_to_its_place_and_width() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.act(Action::Activate(b));
    desk.act(Action::CyclePresetWidth);
    let width = desk.width(b);
    let effects = desk.act(Action::Minimize(b)).to_vec();
    let told = Effect::Visibility {
        window: b,
        visible: false,
    };
    assert!(effects.contains(&told), "{effects:?}");
    assert_eq!(columns(&desk), [[a], [c]]);
    assert!(desk.focus().is_some_and(|w| w != b));
    let known: Vec<_> = desk.layout.minimized().collect();
    assert_eq!(known, [(b, desk.layout.current_workspace())]);
    desk.act(Action::Activate(b));
    assert_eq!(columns(&desk), [[a], [b], [c]]);
    assert_eq!((desk.focus(), desk.width(b)), (Some(b), width));
    assert_eq!(desk.layout.minimized().count(), 0);
}

#[test]
fn a_tile_of_a_stack_comes_back_into_it() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(columns(&desk), [[a, b]]);
    minimize(&mut desk, a);
    assert_eq!(columns(&desk), [[b]]);
    desk.act(Action::Activate(a));
    assert_eq!(columns(&desk), [[a, b]]);
}

#[test]
fn a_float_comes_back_as_it_lay_from_another_workspace_too() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    let rect = Rect::new(100, 200, 700, 500);
    desk.act(Action::PlaceFloating { window: b, rect });
    let lay = desk.layout.placement(b).unwrap();
    minimize(&mut desk, b);
    desk.go(2);
    desk.act(Action::Activate(b));
    assert_eq!(desk.layout.placement(b), Some(lay));
    assert_eq!(desk.focus(), Some(b));
    assert_eq!(desk.layout.current_workspace(), ws(1));
}

#[test]
fn one_pinned_to_full_width_or_the_only_one_comes_back_so() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::TogglePinFull);
    minimize(&mut desk, window);
    assert_eq!(desk.focus(), None);
    desk.act(Action::Activate(window));
    assert!(desk.layout.workspaces()[0].columns()[0].pinned());
}

#[test]
fn rejects_minimizing_a_fullscreen_window_and_what_is_out_of_sight() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::Minimize(window));
    assert!(desk.layout.placement(window).unwrap().fullscreen);
    desk.act(Action::ToggleFullscreen);
    desk.act(Action::SendToScratchpad);
    desk.act(Action::Minimize(window));
    assert_eq!(desk.layout.minimized().count(), 0);
    // It is the scratchpad's still, and Mod+S brings it.
    desk.act(Action::ToggleScratchpad);
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn one_that_closes_meanwhile_is_gone() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    minimize(&mut desk, b);
    desk.act(Action::CloseWindow(b));
    assert!(!desk.layout.contains(b));
    assert_eq!(
        (desk.layout.minimized().count(), desk.focus()),
        (0, Some(a))
    );
}

#[test]
fn its_seat_is_the_place_it_comes_back_to() {
    let mut desk = Desk::new();
    let [_, b, _] = desk.open_n();
    minimize(&mut desk, b);
    let seat = desk.layout.seats().find(|s| s.0 == b).unwrap().1;
    assert_eq!(seat.workspace, desk.layout.current_workspace());
    assert!(matches!(seat.stand, crate::Stand::Tiled { column: 1, .. }));
}
