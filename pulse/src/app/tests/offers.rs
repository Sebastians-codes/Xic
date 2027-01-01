//! What can be done with a program, where one looks.

use super::*;

/// The row on the screen that has these words, and the column they begin at.
fn place(desk: &Desk, words: &str) -> (i32, i32) {
    below(desk, 0, words)
}

/// A row of the list, whose names are on the field as well.
fn listed(desk: &Desk, name: &str) -> (i32, i32) {
    below(desk, desk.ui.rect(desk.app.parts.list).y, name)
}

fn below(desk: &Desk, y: i32, words: &str) -> (i32, i32) {
    let found = (y..desk.ui.size().h).find_map(|y| {
        let row = desk.ui.screen().row_text(y);
        let at = row.find(words)?;
        Some((row[..at].chars().count() as i32, y))
    });
    found.unwrap_or_else(|| panic!("no {words}:\n{}", desk.text()))
}

fn press(desk: &mut Desk, button: i32, at: (i32, i32)) {
    tap(desk, button, at);
    (0..6).for_each(|_| desk.frame());
}

fn tap(desk: &mut Desk, button: i32, (x, y): (i32, i32)) {
    for kind in [MouseKind::Motion, MouseKind::Press, MouseKind::Release] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        desk.ui.dispatch_mouse(&mut desk.app, &event);
    }
}

#[test]
fn what_can_be_done_unfolds_below_the_program_and_moves_nothing_else() {
    let mut desk = Desk::new(104, 60);
    desk.key(Key::Down);
    let (list, rows) = (desk.ui.rect(desk.app.parts.list), desk.rows());
    desk.key(Key::Space);
    let (_, loud) = listed(&desk, "loud ×2");
    assert_eq!(place(&desk, "show window   pause   hold back   end it   about it").1, loud + 1);
    assert_eq!(listed(&desk, "calm").1, loud + 2, "the next one makes way");
    assert_eq!((desk.ui.rect(desk.app.parts.list), desk.rows()), (list, rows));
    desk.key(Key::Space);
    assert!(!desk.text().contains("hold back"), "{}", desk.text());

    // it hangs below the one that is chosen
    desk.key(Key::Space);
    desk.key(Key::Down);
    assert!(desk.app.chosen.as_deref() == Some("calm") && !desk.text().contains("hold back"));
}

#[test]
fn the_right_button_shows_it_where_the_pointer_is() {
    let mut desk = Desk::new(104, 60);
    let calm = listed(&desk, "calm");
    press(&mut desk, 2, calm);
    assert_eq!(desk.app.chosen.as_deref(), Some("calm"));
    let end = place(&desk, "end it");
    assert_eq!(end.1, calm.1 + 1);
    press(&mut desk, 0, end);
    assert_eq!(place(&desk, "yes, end it").1, calm.1 + 1, "asked in the same place");
    assert!(desk.ended.borrow().is_empty());

    let force = place(&desk, "force it");
    press(&mut desk, 0, force);
    press(&mut desk, 0, force);
    assert_eq!(*desk.ended.borrow(), [((12, 19), How::Force)], "an answer is given once");
    assert_eq!(place(&desk, "calm was ended").1, calm.1 + 1, "{}", desk.text());
    (0..50).for_each(|_| desk.frame());
    assert!(!desk.text().contains("was ended"));
}

#[test]
fn while_something_is_asked_no_other_key_does_anything() {
    let mut desk = Desk::new(104, 60);
    desk.key(Key::Down);
    desk.typed("x");
    desk.typed("g/tpq ");
    assert!(desk.text().contains("end it?"), "{}", desk.text());
    assert!(desk.app.pages.shown().is_none() && !desk.app.typing && desk.app.entry.is_none());
    assert!(desk.ended.borrow().is_empty());
    desk.typed("y");
    assert_eq!(*desk.ended.borrow(), [((10, 17), How::Ask), ((11, 18), How::Ask)]);

    // but a letter that is none of what can be done is for all the rest
    desk.key(Key::Space);
    desk.typed("t");
    assert!(desk.app.entry.is_some() && !desk.text().contains("hold back"));
}

#[test]
fn keys_that_come_at_once_are_for_the_program_that_was_chosen_by_them() {
    let mut desk = Desk::new(104, 60);
    for key in [KeyEvent::of(Key::Down), KeyEvent::of(Key::Down), KeyEvent::of_char('x')] {
        desk.ui.dispatch_key(&mut desk.app, &key);
    }
    desk.ui.dispatch_key(&mut desk.app, &KeyEvent::of_char('y'));
    assert_eq!(*desk.ended.borrow(), [((12, 19), How::Ask)], "calm, and not loud");
}

#[test]
fn on_its_page_it_stands_below_the_name() {
    let mut desk = Desk::new(110, 64);
    desk.key(Key::Down);
    desk.typed("i");
    (0..6).for_each(|_| desk.frame());
    let page = desk.ui.rect(desk.app.parts.page);
    let hold = place(&desk, "hold back");
    assert!((page.y..page.y + page.h).contains(&hold.1), "{hold:?} in {page:?}");
    press(&mut desk, 0, hold);
    let half = place(&desk, "half a thread");
    assert_eq!(half.1, hold.1);
    press(&mut desk, 0, half);
    let held = desk.errands.borrow();
    assert!(held.iter().any(|errand| matches!(errand, Errand::Hold { limit: Some(50), .. })));
}

#[test]
fn all_the_keys_have_a_page() {
    for (w, h) in [(110, 64), (80, 24), (160, 50)] {
        let mut desk = Desk::new(w, h);
        if h > 30 {
            let hint = place(&desk, "? keys");
            press(&mut desk, 0, hint);
        } else {
            desk.typed("?");
        }
        (0..6).for_each(|_| desk.frame());
        let text = desk.text();
        assert!(text.contains("What the keys do") && text.contains("a program"), "{text}");
        assert!(text.contains("right click") && text.contains("quit"), "{text}");
        desk.key(Key::Escape);
        assert!(!desk.text().contains("What the keys do"));
    }
}

#[test]
fn keys_that_come_at_once_do_what_they_do_one_by_one() {
    for keys in ["ix", "xy", " l", "i l"] {
        let mut desk = Desk::new(110, 64);
        for key in [Key::Down, Key::Down] {
            desk.ui.dispatch_key(&mut desk.app, &KeyEvent::of(key));
        }
        for ch in keys.chars() {
            let key = if ch == ' ' { KeyEvent::of(Key::Space) } else { KeyEvent::of_char(ch) };
            desk.ui.dispatch_key(&mut desk.app, &key);
        }
        (0..8).for_each(|_| desk.frame());
        assert_eq!(desk.app.chosen.as_deref(), Some("calm"), "{keys}");
        let told = match keys {
            "xy" => "calm was asked to end",
            "ix" => "end it?",
            _ => "it may have",
        };
        assert!(desk.text().contains(told), "{keys}: {}", desk.text());
    }
}

/// The middle of the hill a program has on the field, and a place some lines back on it.
fn hill(desk: &Desk, name: &str) -> (i32, i32) {
    let field = desk.ui.rect(desk.app.parts.field);
    // the names stand along the front, and what is said of them further up
    let (x, y) = below(desk, field.y + field.h - 2, name);
    assert!(y < field.y + field.h, "{name} is named on the field:\n{}", desk.text());
    (x + name.len() as i32 / 2, y - 4)
}

#[test]
fn on_the_field_it_stands_beside_the_hill() {
    let mut desk = Desk::new(104, 60);
    (0..40).for_each(|_| desk.second());
    let field = desk.ui.rect(desk.app.parts.field);
    let on_field = |at: (i32, i32)| (field.y..field.y + field.h).contains(&at.1);
    let loud = hill(&desk, "loud");
    press(&mut desk, 2, loud);
    assert_eq!(desk.app.chosen.as_deref(), Some("loud"));
    let hold = place(&desk, "hold back");
    assert!(on_field(hold), "{hold:?} in {field:?}:\n{}", desk.text());
    press(&mut desk, 0, hold);
    let asked = place(&desk, "half a thread");
    assert!(on_field(asked), "asked in the same place:\n{}", desk.text());

    // elsewhere it is put away, and nothing is done
    press(&mut desk, 0, (field.x + 1, field.y + 2));
    assert!(!desk.text().contains("half a thread"), "{}", desk.text());
    assert!(!desk.errands.borrow().iter().any(|errand| matches!(errand, Errand::Hold { .. })));
}

#[test]
fn a_double_click_on_a_hill_opens_its_page() {
    let mut desk = Desk::new(104, 60);
    (0..40).for_each(|_| desk.second());
    let loud = hill(&desk, "loud");
    press(&mut desk, 0, loud);
    assert!(desk.app.chosen.as_deref() == Some("loud") && desk.app.pages.wanted().is_none());
    tap(&mut desk, 0, loud);
    assert!(desk.app.pages.wanted().is_none(), "two clicks far apart are two clicks");
    desk.frame();
    tap(&mut desk, 0, loud);
    assert_eq!(desk.app.pages.wanted(), Some(crate::app::page::Kind::About));
}
