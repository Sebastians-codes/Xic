//! The whole window without a terminal: a hand and keys in, marks and rows of text out. Places are in
//! cells of the room the picture has.

mod any;
mod bends;
mod files;
mod groups;
mod layers;
mod waves;
mod wheels;

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use qxtui::anim::Clock;
use qxtui::terminal::{MouseEvent, MouseKind};

use super::lay::{Laid, Thing};
use super::signs::Draws;
use super::*;
use crate::pixels::{Pixels, word};
use crate::stand::GROUNDS;
use crate::tune::Knob;
use crate::view::sides;

struct Rig {
    ui: Ui<Shots>,
    app: Shots,
    /// What was put on the clipboard.
    copied: Receiver<Pixels>,
}

const GREY: u32 = 0xff5a_5a5a;
const GREEN: u32 = 0xff00_c040;
/// What is on the left half of [`Rig::halves`].
const SAND: u32 = 0xffd8_b080;

/// What is held with the mouse.
const FREE: [bool; 2] = [false; 2];
const SHIFT: [bool; 2] = [true, false];
const CTRL: [bool; 2] = [false, true];

impl Rig {
    /// On a picture of 800 by 400, which is shown as it is.
    fn new() -> Self {
        Self::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] })))
    }

    /// On one that has another colour on its left half.
    fn halves() -> Self {
        let of = (0..800 * 400).map(|at| if at % 800 < 400 { SAND } else { GREY }).collect();
        Self::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of })))
    }

    fn of(w: i32, h: i32, base: Result<Base, String>) -> Self {
        Self::with(w, h, "/nowhere/xic-1.png".into(), base.map(Work::from))
    }

    fn with(w: i32, h: i32, path: PathBuf, work: Result<Work, String>) -> Self {
        let mut ui = Ui::new(w, h);
        *ui.clock_mut() = Clock::Virtual(Duration::ZERO);
        ui.hold_jobs();
        let (to, copied) = channel();
        let deliver = move |png| {
            to.send(Pixels::of_png(png).unwrap()).map_err(|_| "nobody has it".to_owned())
        };
        let source = Source::File(path);
        // what was copied elsewhere: all of it in one colour
        let fetch = || Ok(Arc::new(Base::new(Pixels { w: 200, h: 100, of: vec![GREEN; 20_000] })));
        let ways: (deliver::Way, deliver::From) = (Arc::new(deliver), Arc::new(fetch));
        let app = build(&mut ui, (source, work), ways);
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
        let Point { x: left, y: top } = self.app.stage;
        self.mouse_at(kind, (x + left, y + top), button, held);
    }

    /// The same anywhere in the window.
    fn mouse_at(&mut self, kind: MouseKind, (x, y): (i32, i32), button: i32, held: [bool; 2]) {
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

    /// Clicks on the first text of the window that says so.
    fn click_on(&mut self, of: &str) {
        let text = self.text();
        let found = text.lines().zip(0..).find_map(|(row, y)| {
            let at = row.find(of)?;
            Some((row[..at].chars().count() as i32, y))
        });
        let at = found.unwrap_or_else(|| panic!("{of} is not in\n{text}"));
        self.mouse_at(MouseKind::Press, at, 0, FREE);
        self.mouse_at(MouseKind::Release, at, 0, FREE);
    }

    /// Where something beside the picture is in the window.
    fn on_board(&self, of: Thing) -> (i32, i32) {
        let Parts { top, tools, above, beside, .. } = self.app.parts;
        let all =
            [(Side::Top, top), (Side::Tools, tools), (Side::Panel, above), (Side::Panel, beside)];
        all.into_iter()
            .find_map(|(side, id)| {
                let rect = self.ui.rect(id);
                let size = [rect.w, rect.h];
                if size.contains(&0) {
                    return None;
                }
                let laid = Laid::of(side, self.app.plan, size, &self.app.shows());
                let area = laid.place(of)?;
                Some((area.x + rect.x, area.y + rect.y))
            })
            .unwrap_or_else(|| panic!("{of:?} is not there"))
    }

    fn press_on(&mut self, of: Thing) {
        let at = self.on_board(of);
        self.mouse_at(MouseKind::Motion, at, 0, FREE);
        self.mouse_at(MouseKind::Press, at, 0, FREE);
        self.mouse_at(MouseKind::Release, at, 0, FREE);
    }

    fn layers(&self) -> &[Layer] {
        &self.app.history.now.layers
    }

    fn names(&self) -> Vec<String> {
        self.layers().iter().map(Layer::name).collect()
    }

    fn marks(&self) -> Vec<Mark> {
        self.app.history.now.marks().cloned().collect()
    }

    /// The cell in which a place of the picture is seen.
    fn cell(&self, at: At) -> (i32, i32) {
        let [x, y] = self.app.view.shown(at);
        ((x / 10.0).floor() as i32, (y / 20.0).floor() as i32)
    }

    fn act(&mut self, act: Act) {
        self.ui.sender().post(Msg::Act(act));
        self.settle();
    }

    /// Where a cell is in the picture.
    fn place(&self, (x, y): (i32, i32)) -> At {
        self.app.view.place([x as f32 * 10.0 + 5.0, y as f32 * 20.0 + 10.0])
    }
}

#[test]
fn any_window_shows_what_it_can() {
    for (w, h) in [(1, 1), (20, 4), (60, 16), (80, 24), (94, 34), (130, 30), (200, 60)] {
        let base = Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] });
        let mut rig = Rig::of(w, h, Ok(base));
        rig.drag((w / 3, h / 2), (w / 2, h / 2 + 1));
        for (tool, _, key) in Tool::ALL {
            rig.press(KeyEvent::of_char(key));
            assert!(rig.app.tool == tool);
            rig.jobs();
            rig.key(Key::Tab);
            rig.jobs();
            rig.key(Key::Tab);
        }
        rig.key(Key::Escape);
        if w >= 60 {
            assert!(rig.has("copy and close"), "{w}x{h}\n{}", rig.text());
        }
    }
    let rig = Rig::new();
    assert!(rig.has("800 × 400   100 %") && rig.has("xic-1.png"), "{}", rig.text());
    let rig = Rig::of(90, 24, Err("That file is no picture".into()));
    assert!(rig.has("That file is no picture") && !rig.has("copy and close"));
}

#[test]
fn each_tool_draws_its_own_and_undo_takes_it_back() {
    let mut rig = Rig::new();
    let keys = "albopmtnusz";
    for (nth, letter) in keys.chars().enumerate() {
        rig.press(KeyEvent::of_char(letter));
        let y = 5 + nth as i32;
        rig.drag_with((20 + nth as i32 * 3, y), (40 + nth as i32 * 3, y + 7), 0, CTRL);
        if letter == 't' {
            rig.typed("hi f2");
            rig.key(Key::Enter);
        }
        assert_eq!(rig.marks().len(), nth + 1, "{letter}");
        assert_eq!(Tool::of(&rig.marks()[nth]), rig.app.tool);
    }
    let marks = rig.marks();
    assert_eq!(marks[0].what, What::Arrow([rig.place((20, 5)), rig.place((40, 12))]));
    assert!(matches!(&marks[4].what, What::Pen { way, is_marker: false } if way.len() == 3));
    assert!(matches!(&marks[6].what, What::Text { says, .. } if says == "hi f2"));
    assert_eq!(marks[7].what, What::Number(rig.place((61, 19)), 1));
    let zoom = What::Zoom { from: rig.place((50, 15)), to: rig.place((70, 22)) };
    assert_eq!(marks[10].what, zoom);
    for left in (0..keys.len()).rev() {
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
    assert_eq!(rig.app.chosen, Some(1));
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
fn a_text_is_pulled_larger_by_a_corner_in_one_step() {
    let mut rig = Rig::new();
    if rig.app.fonts.is_none() {
        return;
    }
    rig.typed("t");
    rig.click((20, 8));
    rig.typed("look here");
    rig.key(Key::Enter);
    let was = rig.marks()[0].clone();
    // the cell a place of the picture is shown in
    let cell = |rig: &Rig, at: At| {
        let [x, y] = rig.app.view.shown(at);
        ((x / 10.0) as i32, (y / 20.0) as i32)
    };
    let [first, _, last, _] = was.places()[..] else { panic!() };
    let (x, y) = cell(&rig, last);
    rig.drag((x, y), (x + 20, y + 4));
    let now = rig.marks()[0].clone();
    assert!(now.wide > was.wide * 1.5, "{} {}", was.wide, now.wide);
    assert!((now.places()[0][0] - first[0]).abs() < 0.01, "it goes on from where it began");
    let What::Text { says, room, .. } = &now.what else { panic!() };
    let face = rig.app.fonts.as_ref().unwrap().face(&Script::default());
    let real = face.room(says, crate::marks::letters(now.wide));
    let off = [0, 1].map(|side| (real[side] - room[side]).abs());
    assert!(off[0] < 0.5 && off[1] < 0.5, "{real:?} {room:?}");
    assert!(rig.app.typing.is_none());
    rig.ctrl('z');
    assert_eq!(rig.marks()[0], was);
}

#[test]
fn a_text_has_the_font_and_the_way_that_is_chosen() {
    let sand = Pixels { w: 800, h: 400, of: vec![word([240, 220, 160], 255); 800 * 400] };
    let mut rig = Rig::of(150, 46, Ok(Base::new(sand)));
    if rig.app.fonts.is_none() {
        return;
    }
    let text = |rig: &Rig| match &rig.marks()[0].what {
        What::Text { at, room, script, .. } => (*at, *room, script.clone()),
        _ => panic!(),
    };
    rig.typed("t");
    let at = rig.cell([300.0, 200.0]);
    rig.click(at);
    rig.typed("wide");
    let (at, room, _) = text(&rig);
    // it is still written while that is chosen
    rig.click_on("bold");
    rig.click_on("middle");
    rig.typed("!!");
    let (now, grown, script) = text(&rig);
    assert!(!script.is_bold && script.stands == STANDS[1].0 && rig.app.typing.is_some());
    assert!(grown[0] > room[0]);
    let [was, is] = [at[0] + room[0] / 2.0, now[0] + grown[0] / 2.0];
    assert!((was - is).abs() < 6.0, "its middle stays: {was} {is}");
    rig.key(Key::Enter);
    rig.ctrl('z');
    assert!(rig.marks().is_empty(), "all of that is one step");
    rig.ctrl('y');

    // a font is looked for by parts of its name
    rig.app.chosen = Some(1);
    rig.app.families = ["One Serif", "Two Sans Mono"].map(String::from).into();
    rig.click_on("The usual one");
    assert!(rig.has("Two Sans Mono") && rig.has("One Serif"), "{}", rig.text());
    rig.typed("mono two");
    assert!(!rig.has("One Serif"));
    rig.key(Key::Enter);
    assert_eq!(text(&rig).2.font.as_deref(), Some("Two Sans Mono"));
    assert!(rig.has("Two Sans Mono"), "{}", rig.text());
    rig.ctrl('z');
    assert_eq!(text(&rig).2.font, None);
    // and what is written next is written so too
    let at = rig.cell([300.0, 300.0]);
    rig.click(at);
    rig.typed("x");
    rig.key(Key::Enter);
    let What::Text { script, .. } = &rig.marks()[1].what else { panic!() };
    assert!(script.font.is_some() && !script.is_bold);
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
    assert!(rig.marks()[0].is_other);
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
fn what_is_on_the_board_can_be_clicked() {
    let mut rig = Rig::new();
    rig.press_on(Thing::Tool(Tool::Oval));
    assert!(rig.app.tool == Tool::Oval);
    rig.press_on(Thing::Wide(2));
    rig.press_on(Thing::Color(3));
    rig.click_on("filled");
    rig.drag((20, 5), (40, 9));
    let of = |rig: &Rig| {
        let mark = &rig.marks()[0];
        (mark.color, mark.wide, mark.is_other)
    };
    assert_eq!(of(&rig), (COLORS[3], WIDES[2], true));
    // and it is changed after
    rig.press_on(Thing::Wide(0));
    rig.click_on("outline");
    assert_eq!(of(&rig), (COLORS[3], WIDES[0], false));
    for _ in 0..3 {
        rig.click_on("undo");
    }
    assert!(rig.marks().is_empty());
}

#[test]
fn what_there_is_to_set_is_that_of_the_chosen_mark() {
    let mut rig = Rig::new();
    rig.typed("l4");
    rig.drag((20, 5), (40, 5));
    rig.typed("b1");
    rig.drag((20, 10), (40, 12));
    assert_eq!(rig.app.set(), (Some(0), Some(1), false));
    rig.click((30, 5));
    assert!(rig.app.tool == Tool::Box && rig.app.subject() == Tool::Line);
    assert!(rig.app.set().0 == Some(3) && rig.has("dashed"), "{}", rig.text());
    rig.typed("f");
    assert!(rig.marks()[0].is_other && !rig.marks()[1].is_other);
    // doubled, it is the one that is chosen, and can go below the others
    rig.ctrl('d');
    assert_eq!((rig.marks().len(), rig.app.chosen), (3, Some(2)));
    rig.typed("[[[");
    assert_eq!(rig.app.chosen, Some(0));
    rig.key(Key::Delete);
    assert_eq!(rig.marks().len(), 2);
}

#[test]
fn numbers_go_on_from_the_last() {
    let mut rig = Rig::new();
    rig.typed("n");
    for x in [20, 30, 40] {
        rig.click((x, 8));
    }
    let of = |rig: &Rig| -> Vec<u32> {
        let number = |mark: &Mark| if let What::Number(_, n) = mark.what { n } else { 0 };
        rig.marks().iter().map(number).collect()
    };
    assert_eq!(of(&rig), [1, 2, 3]);
    rig.click((20, 8));
    rig.key(Key::Delete);
    rig.click((50, 8));
    assert_eq!(of(&rig), [2, 3, 4]);
}

#[test]
fn a_colour_is_taken_from_the_picture() {
    let mut rig = Rig::new();
    rig.press_on(Thing::Color(OWN));
    assert!(rig.app.picks);
    rig.mouse(MouseKind::Motion, (30, 9), 0, FREE);
    assert!(rig.has("#5a5a5a"), "{}", rig.text());
    rig.click((30, 9));
    assert!(!rig.app.picks && rig.marks().is_empty());
    rig.drag((20, 5), (40, 9));
    assert_eq!((rig.marks()[0].color, rig.app.set().0), ([0x5a; 3], Some(OWN)));
    rig.typed("i");
    rig.key(Key::Escape);
    assert!(!rig.app.picks && !rig.app.is_closed);
}

#[test]
fn a_piece_is_cut_in_a_shape() {
    let mut rig = Rig::new();
    rig.typed("c2");
    assert_eq!(rig.app.kept(), [[200.0, 0.0], [600.0, 400.0]]);
    rig.click_on("16:9");
    let [w, h] = sides(rig.app.kept());
    assert!((w / h - 16.0 / 9.0).abs() < 0.02 && w > 500.0, "{w} {h}");
    rig.click_on("16:9");
    let [w, h] = sides(rig.app.kept());
    assert!((h / w - 16.0 / 9.0).abs() < 0.02 && rig.has("9:16"), "{w} {h}");
    rig.key(Key::Delete);
    assert_eq!(rig.app.kept(), rig.app.all());
    // as it is drawn
    rig.typed("2");
    rig.key(Key::Delete);
    rig.drag((30, 7), (40, 20));
    assert_eq!(sides(rig.app.kept()), [260.0, 260.0]);
    rig.click_on("free");
    rig.drag((30, 7), (35, 7));
    assert_eq!(sides(rig.app.kept()), [210.0, 260.0]);
}

#[test]
fn a_turned_picture_has_its_marks_where_they_were() {
    let mut rig = Rig::new();
    rig.typed("b");
    rig.drag((20, 7), (30, 10));
    let before = rig.marks()[0].area();
    rig.typed("c");
    rig.press_on(Thing::Sign(Act::Turn(Turn::Right), Draws::Right));
    assert_eq!(rig.app.all()[1], [400.0, 800.0]);
    let after = rig.marks()[0].area();
    assert_eq!((after[0][1], after[1][0]), (before[0][0], 400.0 - before[0][1]));
    rig.press_on(Thing::Sign(Act::Turn(Turn::Left), Draws::Left));
    assert_eq!(rig.marks()[0].area(), before);
    // it leans by its dial, and each of its marks with it
    for _ in 0..3 {
        rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Right) });
    }
    assert!(rig.app.history.now.shape.lean == 30 && rig.has("+3.0°"), "{}", rig.text());
    assert!(rig.app.all()[1][0] < 800.0);
    rig.ctrl('z');
    assert_eq!((rig.app.history.now.shape.lean, rig.marks()[0].area()), (0, before));
}

#[test]
fn light_is_slid_with_the_mouse_and_with_keys() {
    let mut rig = Rig::new();
    rig.typed("g");
    let warmth = Dial::Tune(Knob::Warmth);
    let (x, y) = rig.on_board(Thing::Dial(warmth));
    let of = |rig: &Rig, knob| rig.app.history.now.tune.of(knob);
    rig.mouse_at(MouseKind::Press, (x + 12, y), 0, FREE);
    assert!(of(&rig, Knob::Warmth) < 0 && rig.app.holds == Some(warmth));
    rig.mouse_at(MouseKind::Motion, (x + 27, y + 4), 0, FREE);
    assert_eq!(of(&rig, Knob::Warmth), 100);
    rig.mouse_at(MouseKind::Release, (x + 27, y + 4), 0, FREE);
    assert!(rig.app.holds.is_none());
    // the keys go on with that one, and then with the next
    rig.key(Key::Left);
    rig.key(Key::Left);
    rig.key(Key::Down);
    rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Right) });
    assert_eq!((of(&rig, Knob::Warmth), of(&rig, Knob::Tint)), (98, 10));
    rig.ctrl('z');
    assert_eq!((of(&rig, Knob::Warmth), of(&rig, Knob::Tint)), (98, 0));
    rig.ctrl('z');
    assert_eq!(of(&rig, Knob::Warmth), 100, "what was slid by keys is one step");
    rig.ctrl('z');
    assert!(!rig.app.history.can_go_back());
    rig.ctrl('y');
    rig.mouse_at(MouseKind::Press, (x, y), 2, FREE);
    assert_eq!(of(&rig, Knob::Warmth), 0);
}

#[test]
fn looks_and_grounds_are_chosen_from_small_pictures() {
    let mut rig = Rig::new();
    rig.typed("k");
    rig.jobs();
    assert!(rig.has("mono") && rig.app.small.get(Dial::Look, 6).is_some(), "{}", rig.text());
    rig.click_on("mono");
    assert_eq!(rig.app.history.now.tune, tune::LOOKS[6].1);
    // held, the picture is as it was
    rig.mouse(MouseKind::Press, (30, 9), 0, FREE);
    assert!(rig.app.looks_back);
    rig.mouse(MouseKind::Release, (30, 9), 0, FREE);
    assert!(!rig.app.looks_back && rig.marks().is_empty());
    rig.key(Key::Left);
    assert_eq!(rig.app.history.now.tune, tune::LOOKS[5].1);

    rig.typed("r3");
    rig.jobs();
    let stand = rig.app.history.now.stand.unwrap();
    assert_eq!(Some(stand.ground), GROUNDS[2].1);
    let [w, _] = scene::result(rig.app.size(), &rig.app.history.now);
    assert!(w > 800 && rig.app.small.get(Dial::Ground, 7).is_some());
    rig.key(Key::Down);
    rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Right) });
    assert_eq!(rig.app.history.now.stand.unwrap().margin, stand.margin + 10);
    rig.typed("1");
    assert!(rig.app.history.now.stand.is_none());
}

#[test]
fn what_is_asked_for_while_it_is_busy_comes_after() {
    let mut rig = Rig::new();
    rig.drag((20, 5), (40, 9));
    rig.ctrl('c');
    rig.typed("b");
    rig.drag((20, 12), (40, 16));
    rig.key(Key::Enter);
    rig.jobs();
    rig.jobs();
    assert!(rig.app.is_closed && rig.copied.try_iter().count() == 2);
    assert!(!rig.app.has_changes(), "the second has all that was drawn");
}
