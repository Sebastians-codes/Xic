//! Dialogs keeping to the middle of their app until they are moved:
//! LAYOUT-TESTS.md, floating.

use super::*;

/// A's work area.
const WORK: Rect = Rect::new(0, BAR, 2560, 1568);

fn size(w: i32, h: i32) -> Size {
    Size { w, h }
}

fn dialog(desk: &mut Desk, parent: Option<WindowId>, size: Size) -> WindowId {
    let effects = desk.act(Action::OpenFloating { parent, size });
    let opened = effects.iter().find_map(|e| match e {
        Effect::Opened(w) => Some(*w),
        _ => None,
    });
    opened.expect("OpenFloating reports the new window")
}

/// The client makes itself `size`: what it is told of that.
fn grow(desk: &mut Desk, window: WindowId, size: Size) -> Vec<Size> {
    let effects = desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    let told = effects.iter().filter_map(|e| match e {
        Effect::Configure {
            window: w, size, ..
        } if *w == window => Some(*size),
        _ => None,
    });
    told.collect()
}

fn middle(rect: Rect) -> (i32, i32) {
    let (x, y) = (rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
    (x, y)
}

#[test]
fn centred_dialog_that_grows_stays_over_its_parent() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let window = dialog(&mut desk, Some(b), size(400, 326));
    for wanted in [size(400, 560), size(1000, 800), size(300, 200)] {
        assert!(grow(&mut desk, window, wanted).is_empty());
        assert_eq!(desk.rect(window).size, wanted);
        assert_eq!(middle(desk.rect(window)), middle(desk.rect(b)));
    }
}

#[test]
fn centred_dialog_larger_than_the_screen_is_told_what_fits() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let window = dialog(&mut desk, Some(b), size(628, 784));
    let told = grow(&mut desk, window, size(1500, 2000));
    assert_eq!(told, [size(1500, 1568)]);
    let rect = desk.rect(window);
    assert_eq!((rect.loc.y, rect.right()), (BAR, 2560));
    // One that can't be that small shows its top left.
    let (min, max) = (size(3000, 1800), size(0, 0));
    desk.act(Action::SetLimits { window, min, max });
    assert_eq!(desk.rect(window), Rect::new(0, BAR, 3000, 1800));
}

#[test]
fn centred_dialog_goes_along_when_its_parent_changes_size() {
    let mut desk = Desk::new();
    let a = desk.open();
    let window = dialog(&mut desk, Some(a), size(400, 300));
    assert_eq!(middle(desk.rect(window)), middle(WORK));
    // Another window takes half the screen from the parent.
    desk.open();
    assert_eq!(desk.width(a), HALF);
    assert_eq!(middle(desk.rect(window)), middle(desk.rect(a)));
}

#[test]
fn centred_float_without_a_parent_keeps_to_the_middle_of_its_screen() {
    let mut desk = Desk::new();
    let window = dialog(&mut desk, None, size(400, 300));
    grow(&mut desk, window, size(900, 700));
    assert_eq!(middle(desk.rect(window)), middle(WORK));
    let mut smaller = monitor_a();
    smaller.work.size = size(1600, 868);
    desk.act(Action::ConnectMonitor(smaller));
    assert_eq!(desk.rect(window), Rect::new(350, BAR + 84, 900, 700));
}

#[test]
fn centred_dialog_stays_where_the_user_puts_it() {
    type Put = fn(&mut Desk, WindowId);
    let puts: [Put; 4] = [
        |desk, window| {
            let rect = Rect::new(100, 200, 400, 300);
            desk.act(Action::PlaceFloating { window, rect });
        },
        |desk, window| {
            desk.act(Action::SizeFloating {
                window,
                rect: Rect::new(100, 200, 500, 300),
                from: (Some(Horizontal::Right), None),
            });
        },
        |desk, _| {
            desk.act(Action::MoveWindow(Vertical::Up));
        },
        |desk, _| {
            desk.act(Action::GrowWidth);
        },
    ];
    for put in puts {
        let mut desk = Desk::new();
        let [_, b] = desk.open_n();
        let window = dialog(&mut desk, Some(b), size(400, 300));
        put(&mut desk, window);
        let at = desk.rect(window).loc;
        grow(&mut desk, window, size(420, 640));
        desk.act(Action::CloseWindow(b));
        assert_eq!(desk.rect(window), Rect::new(at.x, at.y, 420, 640));
    }
}

#[test]
fn centred_dialog_stays_put_when_its_parent_is_gone_or_elsewhere() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let window = dialog(&mut desk, Some(b), size(400, 300));
    let at = desk.rect(window);
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.rect(window), at);
    grow(&mut desk, window, size(400, 500));
    assert_eq!(middle(desk.rect(window)), middle(at));
}
