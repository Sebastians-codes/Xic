//! What is around a window's picture growing and shrinking.

use super::*;

fn told(effects: &[Effect], window: WindowId) -> Vec<Size> {
    let of = |e: &Effect| match *e {
        Effect::Configure {
            window: w, size, ..
        } if w == window => Some(size),
        _ => None,
    };
    effects.iter().filter_map(of).collect()
}

#[test]
fn a_tile_keeps_its_place_and_is_told_its_size_again() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let had = desk.layout.placement(b).unwrap();
    let effects = desk.act(Action::Reframe { window: b, by: 32 }).to_vec();
    assert_eq!(told(&effects, b), [had.rect.size]);
    assert_eq!(desk.layout.placement(b), Some(had));
}

#[test]
fn a_float_grows_by_it_with_its_limits_and_back() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::ToggleFloating);
    let size = Size { w: 400, h: 300 };
    desk.act(Action::SetLimits {
        window,
        min: size,
        max: size,
    });
    desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    let high = |desk: &Desk| desk.layout.placement(window).unwrap().rect.size.h;
    assert_eq!(high(&desk), 300);
    let effects = desk.act(Action::Reframe { window, by: 32 }).to_vec();
    assert_eq!(high(&desk), 332);
    assert_eq!(told(&effects, window), [], "its picture is what it was");
    // No drag makes it another size than its client takes.
    let rect = Rect::new(100, 100, 900, 900);
    desk.act(Action::SizeFloating {
        window,
        rect,
        from: (None, None),
    });
    assert_eq!(high(&desk), 332);
    desk.act(Action::Reframe { window, by: -32 });
    assert_eq!(high(&desk), 300);
}

#[test]
fn a_window_that_is_gone_is_none() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::CloseWindow(window));
    assert!(desk.act(Action::Reframe { window, by: 32 }).is_empty());
}

#[test]
fn a_window_pinned_or_filling_is_maximized_and_no_other() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::TogglePinFull);
    let maximized = |desk: &Desk| [a, b].map(|w| desk.layout.is_maximized(w));
    assert_eq!(maximized(&desk), [false, true]);
    desk.act(Action::TogglePinFull);
    desk.act(Action::ToggleFloating);
    assert_eq!(maximized(&desk), [false, false]);
    desk.act(Action::TogglePinFull);
    assert_eq!(maximized(&desk), [false, true]);
}
