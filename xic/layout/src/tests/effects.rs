use super::*;
use crate::rng::Rng;

fn redraws(desk: &Desk) -> Vec<MonitorKey> {
    let keys = desk.effects.iter().filter_map(|e| match e {
        Effect::Redraw(key) => Some(*key),
        _ => None,
    });
    keys.collect()
}

#[test]
fn effects_none_when_nothing_changes() {
    let mut desk = Desk::new();
    desk.open();
    desk.go(1);
    assert!(desk.effects.is_empty(), "{:?}", desk.effects);
}

#[test]
fn effects_close_request_keeps_the_window() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::CloseFocused);
    assert_eq!(desk.effects, [Effect::RequestClose(window)]);
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn effects_redraw_only_the_changed_monitor() {
    let mut desk = Desk::new();
    let a = desk.layout.monitor_key(&id_a()).unwrap();
    desk.open();
    assert_eq!(redraws(&desk), [a]);
    desk.act(Action::MoveColumnToWorkspace(ws(2)));
    assert_eq!(redraws(&desk), [a]);
}

#[test]
fn effects_hidden_workspace_needs_no_redraw() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.go(2);
    desk.act(Action::CloseWindow(window));
    assert!(desk.effects.is_empty(), "{:?}", desk.effects);
}

#[test]
fn effects_switching_workspace_redraws_and_refocuses() {
    let mut desk = Desk::new();
    desk.open();
    let a = desk.layout.monitor_key(&id_a()).unwrap();
    desk.go(2);
    assert!(desk.effects.contains(&Effect::Redraw(a)));
    assert!(desk.effects.contains(&Effect::Focus(None)));
}

#[test]
fn handle_reused_slot_is_a_new_handle() {
    let mut slots = Slots::default();
    let first = slots.insert('a');
    assert_eq!(slots.remove(first), Some('a'));
    let second = slots.insert('b');
    assert_eq!(slots.get(second), Some(&'b'));
    assert_eq!(slots.get(first), None);
    assert_eq!(slots.remove(first), None);
    assert_eq!(slots.len(), 1);
}

#[test]
fn rng_repeats_for_a_seed() {
    let draw = |seed| {
        let mut rng = Rng::new(seed);
        std::array::from_fn::<_, 4, _>(|_| rng.below(1000))
    };
    assert_eq!(draw(7), draw(7));
    assert_ne!(draw(7), draw(8));
    assert_eq!(Rng::new(1).below(0), 0);
    // The published first output of splitmix64 from state 0.
    assert_eq!(Rng::new(0).next_u64(), 0xE220_A839_7B1D_CDAF);
}
