//! The whole window without a terminal: a hand and keys in, marks and rows of text out.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use qxtui::anim::Clock;
use qxtui::terminal::{MouseEvent, MouseKind};

use super::*;
use crate::pixels::{Pixels, word};

struct Rig {
    ui: Ui<Shots>,
    app: Shots,
    /// What was put on the clipboard.
    copied: Receiver<Pixels>,
}

const GREY: u32 = 0xff5a_5a5a;

/// What is held with the mouse.
const FREE: [bool; 2] = [false; 2];
const SHIFT: [bool; 2] = [true, false];
const CTRL: [bool; 2] = [false, true];

impl Rig {
    /// On a picture of 800 by 400, which 100 cells by 30 of 10 by 20 pixels show as it is.
    fn new() -> Self {
        Self::of(100, 30, Ok(Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] })))
    }

    fn of(w: i32, h: i32, base: Result<Base, String>) -> Self {
        let mut ui = Ui::new(w, h);
        *ui.clock_mut() = Clock::Virtual(Duration::ZERO);
        ui.hold_jobs();
        let (to, copied) = channel();
        let deliver = move |png| {
            to.send(Pixels::of_png(png).unwrap()).map_err(|_| "nobody has it".to_owned())
        };
        let source = Source::File("/nowhere/xic-1.png".into());
        let app = build(&mut ui, (source, base), Arc::new(deliver));
        let mut rig = Self { ui, app, copied };
        rig.settle();
        rig
    }

    fn frame(&mut self) {
        self.ui.clock_mut().advance(Duration::from_millis(10));
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    /// Until nothing moves, which has to be soon.
    fn settle(&mut self) {
        for _ in 0..400 {
            self.frame();
            if !self.ui.animating() {
                return;
            }
        }
        panic!("something moves for ever");
    }

    fn press(&mut self, key: KeyEvent) {
        self.ui.dispatch_key(&mut self.app, &key);
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.press(KeyEvent::of(key));
    }

    fn typed(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(if ch == ' ' { KeyEvent::of(Key::Space) } else { KeyEvent::of_char(ch) });
        }
    }

    fn ctrl(&mut self, letter: char) {
        self.press(KeyEvent { ctrl: true, ..KeyEvent::of_char(letter) });
    }

    fn mouse(&mut self, kind: MouseKind, (x, y): (i32, i32), button: i32, held: [bool; 2]) {
        let [shift, ctrl] = held;
        let event = MouseEvent { x, y, button, kind, px: -1, py: -1, shift, ctrl, alt: false };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.settle();
    }

    fn drag_with(&mut self, from: (i32, i32), to: (i32, i32), button: i32, held: [bool; 2]) {
        self.mouse(MouseKind::Press, from, button, held);
        let middle = ((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        self.mouse(MouseKind::Motion, middle, button, held);
        self.mouse(MouseKind::Motion, to, button, held);
        self.mouse(MouseKind::Release, to, button, held);
    }

    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.drag_with(from, to, 0, FREE);
    }

    fn click(&mut self, at: (i32, i32)) {
        self.mouse(MouseKind::Press, at, 0, FREE);
        self.mouse(MouseKind::Release, at, 0, FREE);
    }

    fn jobs(&mut self) {
        self.ui.run_held_jobs();
        self.settle();
    }

    fn text(&self) -> String {
        (0..self.ui.size().h).map(|y| self.ui.screen().row_text(y) + "\n").collect()
    }

    fn has(&self, of: &str) -> bool {
        self.text().contains(of)
    }

    /// Clicks on a text of the first row or the last.
    fn click_on(&mut self, of: &str) {
        let text = self.text();
        let found = text.lines().zip(0..).find_map(|(row, y)| {
            let at = row.find(of)?;
            Some((row[..at].chars().count() as i32, y))
        });
        self.click(found.unwrap_or_else(|| panic!("{of} is not in\n{text}")));
    }

    fn marks(&self) -> &[crate::marks::Mark] {
        &self.app.history.now.marks
    }

    /// Where a cell is in the picture.
    fn place(&self, (x, y): (i32, i32)) -> At {
        // the tools have the first two rows
        self.app.view.place([x as f32 * 10.0 + 5.0, (y - 2) as f32 * 20.0 + 10.0])
    }
}

#[test]
fn any_window_shows_what_it_can() {
    for (w, h) in [(1, 1), (20, 4), (60, 16), (80, 24), (200, 60)] {
        let base = Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] });
        let mut rig = Rig::of(w, h, Ok(base));
        rig.drag((w / 3, h / 2), (w / 2, h / 2 + 1));
        if w >= 60 {
            assert!(rig.has("marker") && rig.has("copy and close"), "{w}x{h}\n{}", rig.text());
        }
    }
    let rig = Rig::new();
    assert!(rig.has("800 × 400   100 %"), "{}", rig.text());
    let rig = Rig::of(90, 24, Err("That file is no picture".into()));
    assert!(rig.has("That file is no picture") && !rig.has("copy and close"));
}

#[test]
fn each_tool_draws_its_own_and_undo_takes_it_back() {
    let mut rig = Rig::new();
    for (nth, letter) in "abpmlt".chars().enumerate() {
        rig.press(KeyEvent::of_char(letter));
        let y = 5 + nth as i32 * 3;
        rig.drag((20, y), (40, y + 2));
        if letter == 't' {
            rig.typed("hi f2");
            rig.key(Key::Enter);
        }
        assert_eq!(rig.marks().len(), nth + 1, "{letter}");
    }
    let marks = rig.marks();
    assert_eq!(marks[0].what, What::Arrow([rig.place((20, 5)), rig.place((40, 7))]));
    assert!(matches!(marks[1].what, What::Box { is_full: false, .. }));
    assert!(matches!(&marks[2].what, What::Pen { way, is_marker: false } if way.len() == 3));
    assert!(matches!(marks[3].what, What::Pen { is_marker: true, .. }));
    assert!(matches!(marks[4].what, What::Blur(_)));
    assert!(matches!(&marks[5].what, What::Text { says, .. } if says == "hi f2"));
    for left in (0..6).rev() {
        rig.ctrl('z');
        assert_eq!(rig.marks().len(), left);
    }
    rig.ctrl('y');
    assert_eq!(rig.marks().len(), 1);
}

#[test]
fn a_mark_is_moved_pulled_and_coloured_after_it_was_drawn() {
    let mut rig = Rig::new();
    rig.drag((20, 5), (40, 5));
    assert_eq!(rig.app.chosen, Some(0));
    rig.press(KeyEvent::of_char('3'));
    assert_eq!(rig.marks()[0].color, COLORS[2]);
    rig.press(KeyEvent::of_char('+'));
    assert_eq!((rig.marks()[0].wide, rig.app.wide), (WIDES[2], 2));
    // by its tip
    rig.drag((40, 5), (40, 9));
    assert_eq!(rig.marks()[0].what, What::Arrow([rig.place((20, 5)), rig.place((40, 9))]));
    // and all of it, by its middle
    rig.drag((30, 7), (35, 7));
    assert_eq!(rig.marks()[0].what, What::Arrow([rig.place((25, 5)), rig.place((45, 9))]));
    rig.key(Key::Right);
    let [tail, _] = rig.marks()[0].area();
    assert_eq!(tail[0], rig.place((25, 5))[0] + 1.0);
    // a step each
    for _ in 0..5 {
        rig.ctrl('z');
    }
    assert_eq!(rig.marks()[0].color, COLORS[0]);
    rig.ctrl('y');
    // one can draw over it where that is meant
    rig.drag_with((30, 5), (35, 12), 0, CTRL);
    assert_eq!(rig.marks().len(), 2);
    rig.key(Key::Delete);
    assert_eq!(rig.marks().len(), 1);
}

#[test]
fn what_slips_is_no_mark_and_escape_lets_go() {
    let mut rig = Rig::new();
    rig.click((20, 5));
    assert!(rig.marks().is_empty() && !rig.app.history.can_go_back());
    rig.mouse(MouseKind::Press, (20, 5), 0, FREE);
    rig.mouse(MouseKind::Motion, (40, 9), 0, FREE);
    rig.key(Key::Escape);
    rig.mouse(MouseKind::Release, (40, 9), 0, FREE);
    assert!(rig.marks().is_empty() && !rig.app.is_closed);
}

#[test]
fn shift_keeps_lines_straight_and_boxes_square() {
    let mut rig = Rig::new();
    rig.drag_with((20, 5), (40, 6), 0, SHIFT);
    let What::Arrow([tail, tip]) = rig.marks()[0].what else { panic!() };
    assert!((tail[1] - tip[1]).abs() < 0.01 && tip[0] > tail[0] + 190.0);
    rig.press(KeyEvent::of_char('b'));
    rig.drag_with((20, 10), (30, 11), 0, SHIFT);
    let [a, b] = rig.marks()[1].area();
    assert_eq!(b[0] - a[0], b[1] - a[1]);
}

#[test]
fn a_piece_is_cut_out_and_gone_on_with() {
    let mut rig = Rig::new();
    rig.typed("bc");
    rig.drag((30, 7), (60, 17));
    let area = rig.app.history.now.cut.unwrap();
    assert_eq!(area, [rig.place((30, 7)), rig.place((60, 17))]);
    assert!(rig.has("300 × 200") && rig.has("keep this piece"), "{}", rig.text());
    // by a corner, by a side, and as it is
    rig.drag((60, 17), (70, 17));
    assert_eq!(sides(rig.app.kept()), [400.0, 200.0]);
    rig.drag((30, 12), (40, 12));
    assert_eq!(sides(rig.app.kept()), [300.0, 200.0]);
    let before = rig.app.kept();
    rig.drag((55, 12), (54, 12));
    assert_eq!(rig.app.kept(), before.map(|at| [at[0] - 10.0, at[1]]));
    // no further than there is a picture
    rig.drag((55, 12), (5, 12));
    assert_eq!((rig.app.kept()[0][0], sides(rig.app.kept())), (0.0, [300.0, 200.0]));
    rig.key(Key::Enter);
    assert!(rig.app.tool == Tool::Box && !rig.app.is_closed, "the same tool as before");
    rig.key(Key::Enter);
    rig.jobs();
    let done = rig.copied.try_recv().unwrap();
    assert_eq!((done.w, done.h), (300, 200));
    assert!(rig.app.is_closed);
}

#[test]
fn a_text_is_written_changed_and_gone_if_nothing_is_in_it() {
    let mut rig = Rig::new();
    if rig.app.fonts.is_none() {
        return;
    }
    rig.typed("t");
    rig.click((20, 8));
    rig.typed("cut a");
    rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Enter) });
    rig.typed("b!");
    rig.key(Key::Backspace);
    rig.key(Key::Up);
    rig.key(Key::Home);
    rig.typed(">");
    rig.key(Key::Down);
    rig.key(Key::End);
    rig.typed("c");
    let says = |rig: &Rig| match &rig.marks()[0].what {
        What::Text { says, .. } => says.clone(),
        _ => panic!(),
    };
    assert_eq!(says(&rig), ">cut a\nbc");
    assert!(rig.app.tool == Tool::Text, "letters are no tools while one writes");
    rig.ui.dispatch_paste(&mut rig.app, "d\r\ne");
    assert_eq!(says(&rig), ">cut a\nbcd\ne");
    for _ in 0..3 {
        rig.key(Key::Backspace);
    }
    rig.key(Key::Enter);
    assert!(rig.app.typing.is_none() && !rig.app.is_closed);
    assert!(!rig.ui.dispatch_paste(&mut rig.app, "b") && says(&rig) == ">cut a\nbc");
    // a click on it goes on with it
    rig.click((21, 8));
    assert!(rig.app.typing.is_some());
    rig.ctrl('a');
    rig.typed("?");
    rig.key(Key::Escape);
    assert_eq!(says(&rig), ">cut a\nbc?");
    rig.ctrl('z');
    assert_eq!(says(&rig), ">cut a\nbc", "what was written at once is one step");
    rig.key(Key::Escape);
    rig.click((60, 20));
    rig.key(Key::Enter);
    assert_eq!(rig.marks().len(), 1);
    rig.typed("c");
    assert!(rig.app.tool == Tool::Cut);
}

#[test]
fn what_was_drawn_is_on_the_clipboard() {
    let mut rig = Rig::new();
    rig.typed("bf");
    rig.drag((30, 7), (60, 17));
    rig.ctrl('c');
    assert!(!rig.app.is_closed);
    rig.jobs();
    let done = rig.copied.try_recv().unwrap();
    let [r, g, b] = COLORS[0];
    let middle = rig.place((45, 12)).map(|v| v as usize);
    assert_eq!(done.of[middle[1] * 800 + middle[0]], word([r, g, b], 255));
    assert_eq!(done.of[0], GREY);
    assert!(rig.has("Copied") && !rig.app.is_closed);
    // nothing is lost now
    rig.key(Key::Escape);
    rig.key(Key::Escape);
    assert!(rig.app.is_closed);
}

#[test]
fn what_would_be_lost_is_asked_about() {
    let mut rig = Rig::new();
    rig.drag((20, 5), (40, 9));
    rig.key(Key::Escape);
    rig.key(Key::Escape);
    assert!(rig.has("Close without keeping it?") && !rig.app.is_closed, "{}", rig.text());
    rig.key(Key::Escape);
    assert!(!rig.app.is_closed && rig.has("copy and close"));
    rig.key(Key::Escape);
    rig.click_on("yes");
    assert!(rig.app.is_closed);

    // what could not be copied is still to be kept
    let mut rig = Rig::new();
    rig.copied = channel().1;
    rig.drag((20, 5), (40, 9));
    rig.key(Key::Enter);
    rig.jobs();
    assert!(!rig.app.is_closed && rig.has("Not copied: nobody has it"), "{}", rig.text());
    rig.ctrl('q');
    assert!(rig.app.asks);
}

#[test]
fn the_wheel_looks_closer_and_its_button_moves_the_picture() {
    let mut rig = Rig::new();
    let under = rig.place((30, 9));
    for _ in 0..6 {
        rig.mouse(MouseKind::WheelUp, (30, 9), 0, FREE);
    }
    assert!(rig.app.view.scale > 2.0);
    let now = rig.place((30, 9));
    assert!((now[0] - under[0]).abs() < 0.1 && (now[1] - under[1]).abs() < 0.1);
    rig.drag_with((30, 9), (40, 9), 1, FREE);
    assert!((rig.place((40, 9))[0] - under[0]).abs() < 0.1 && rig.marks().is_empty());
    rig.press(KeyEvent::of_char('0'));
    assert_eq!(rig.app.view.scale, 1.0);
}

#[test]
fn what_is_in_the_bar_can_be_clicked() {
    let mut rig = Rig::new();
    rig.click_on("blur");
    assert!(rig.app.tool == Tool::Blur);
    rig.click_on("•");
    assert_eq!(rig.app.wide, 1);
    rig.drag((20, 5), (40, 9));
    rig.click_on("undo");
    assert!(rig.marks().is_empty());
}
