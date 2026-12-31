//! The whole screen without a terminal: samples and keys in, rows of text out.

use std::cell::RefCell;
use std::rc::Rc;

use qxtui::anim::Clock;
use qxtui::terminal::{MouseEvent, MouseKind};

use super::*;
use crate::read::vitals::{Battery, Card, Charge, Doing, Flow, Vitals};
use crate::read::{Held, Memory, Proc, Ticks, Waits};

type Ended = Rc<RefCell<Vec<(Target, How)>>>;

struct Desk {
    ui: Ui<Pulse>,
    app: Pulse,
    ended: Ended,
    second: u64,
}

fn proc(pid: i32, name: &str, ticks: u64) -> Proc {
    let held = Held { ram: 200 << 20, swapped: 0 };
    let (name, mine) = (name.into(), name != "root's");
    Proc { pid, parent: 1, started: pid as u64 + 7, name, mine, ticks, held, threads: 1 }
}

impl Desk {
    fn new(w: i32, h: i32) -> Self {
        let mut ui = Ui::new(w, h);
        *ui.clock_mut() = Clock::Virtual(Duration::ZERO);
        let ended = Ended::default();
        let to = ended.clone();
        let ender: Ender = Box::new(move |target, how| {
            to.borrow_mut().push((target, how));
            Ok(())
        });
        let app = build(&mut ui, ender);
        let mut desk = Self { ui, app, ended, second: 0 };
        (0..8).for_each(|_| desk.second());
        desk
    }

    /// One more second, in which `loud` had 40 of 100 ticks, its two processes 30 and 10.
    fn second(&mut self) {
        self.second += 1;
        let at = self.second;
        let all = Ticks { busy: at * 50, total: at * 100 };
        let procs = vec![
            proc(10, "loud", at * 30),
            proc(11, "loud", at * 10),
            proc(12, "calm", at * 10),
            proc(13, "root's", 0),
        ];
        let gb = 1 << 30;
        let memory =
            Memory { total: 16 * gb, available: 12 * gb, free: 8 * gb, ..Memory::default() };
        let (at, waits) = (Duration::from_secs(at), Waits::default());
        let doing = Doing { busy: Some(37), heat: Some(46_000), held: None };
        let cards = [("AMD", None), ("NVIDIA", Some(doing))];
        let left = Some(Duration::from_secs(2 * 3600 + 5 * 60));
        let vitals = Vitals {
            network: Flow { into: at.as_secs() * 3_000_000, out: 0 },
            disk: Flow { into: 0, out: at.as_secs() * 50_000 },
            heat: Some(61_400),
            cards: cards.map(|(maker, doing)| Card { maker, doing }).to_vec(),
            battery: Some(Battery { full: 88, charge: Charge::Draining, left }),
        };
        let sample = Sample { at, all, threads: vec![all], memory, waits, vitals, procs };
        self.app.update(&mut self.ui, Msg::Look(Box::new(sample)));
        (0..10).for_each(|_| self.frame());
    }

    fn frame(&mut self) {
        self.ui.clock_mut().advance(Duration::from_millis(100));
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn key(&mut self, key: Key) {
        self.ui.dispatch_key(&mut self.app, &KeyEvent::of(key));
        (0..5).for_each(|_| self.frame());
    }

    fn typed(&mut self, text: &str) {
        for ch in text.chars() {
            self.ui.dispatch_key(&mut self.app, &KeyEvent::of_char(ch));
            self.frame();
        }
        (0..5).for_each(|_| self.frame());
    }

    fn text(&self) -> String {
        (0..self.ui.size().h).map(|y| self.ui.screen().row_text(y) + "\n").collect()
    }

    /// The rows of the list that begin with one of our programs, as `name beats`.
    fn rows(&self) -> Vec<String> {
        let list = self.ui.rect(self.app.parts.list);
        let row = |y: i32| -> String {
            self.ui.screen().row_text(y).chars().skip(list.x as usize).collect()
        };
        let words = |row: String| {
            let words: Vec<String> = row.split_whitespace().map(str::to_owned).collect();
            let name = words.iter().position(|w| ["loud", "calm", "root's"].contains(&&**w))?;
            let beats = words[name + 1..].iter().find(|w| w.starts_with('+') || *w == "·")?;
            Some(format!("{} {beats}", words[name]))
        };
        (list.y + 1..list.y + list.h).filter_map(|y| words(row(y))).collect()
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let (px, py, button, shift, ctrl, alt) = (-1, -1, 0, false, false, false);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }
}

#[test]
fn every_size_shows_what_it_has_room_for() {
    for (w, h) in [(1, 1), (20, 5), (60, 16), (80, 24), (104, 62), (118, 30), (210, 63)] {
        let desk = Desk::new(w, h);
        let text = desk.text();
        if w >= 80 {
            assert!(text.contains("50 at rest") && text.contains("+52 loud"), "{w}x{h}:\n{text}");
            assert_eq!(desk.rows(), ["loud +52", "calm +13", "root's ·"], "{w}x{h}:\n{text}");
        }
        // a small window has no field, and only a wide one the past
        let field = desk.ui.rect(desk.app.parts.field);
        assert_eq!(field.h > 0 && field.w > 0, h >= FOR_FIELD || w >= BESIDE, "{w}x{h}");
        assert_eq!(text.contains("all out"), w >= BESIDE && h >= FOR_PAST, "{w}x{h}:\n{text}");
    }
}

#[test]
fn a_program_opens_into_its_processes() {
    let mut desk = Desk::new(80, 24);
    assert!(!desk.text().contains(" 11 "));
    desk.key(Key::Down);
    assert_eq!(desk.app.chosen.as_deref(), Some("loud"));
    desk.key(Key::Enter);
    let text = desk.text();
    assert!(text.contains("10") && text.contains("+39") && text.contains("+13"), "{text}");
    desk.key(Key::Enter);
    assert_eq!(desk.rows().len(), 3);
}

#[test]
fn finding_leaves_only_what_was_asked_for_and_escape_brings_all_back() {
    let mut desk = Desk::new(80, 24);
    let before = desk.ui.rect(desk.app.parts.list);
    desk.typed("/cal");
    assert_eq!(desk.rows(), ["calm +13"]);
    assert!(desk.text().contains("cal") && desk.ui.rect(desk.app.parts.list).y > before.y);
    desk.key(Key::Escape);
    assert_eq!(desk.rows().len(), 3);
    assert_eq!(desk.ui.rect(desk.app.parts.list), before, "the line to type in is gone");
    // the letters are commands again
    desk.typed("s");
    assert_ne!(desk.app.body.order(), Body::default().order());
}

#[test]
fn nothing_ends_before_it_was_asked_and_then_exactly_what_was_chosen() {
    let mut desk = Desk::new(104, 40);
    desk.typed("x");
    assert!(!desk.text().contains("End it"), "nothing is chosen");
    desk.key(Key::Down);
    desk.typed("x");
    assert!(desk.text().contains("End loud?"), "{}", desk.text());
    assert!(desk.ended.borrow().is_empty());
    desk.key(Key::Escape);
    assert!(!desk.text().contains("End loud?") && desk.ended.borrow().is_empty());
    desk.typed("x");
    desk.key(Key::Enter);
    assert_eq!(*desk.ended.borrow(), [((10, 17), How::Ask), ((11, 18), How::Ask)]);
}

#[test]
fn what_belongs_to_the_system_is_not_even_asked_about() {
    let mut desk = Desk::new(104, 40);
    (0..3).for_each(|_| desk.key(Key::Down));
    assert_eq!(desk.app.chosen.as_deref(), Some("root's"));
    desk.typed("x");
    assert!(!desk.text().contains("End root's?"), "{}", desk.text());
    assert!(desk.ended.borrow().is_empty());
}

#[test]
fn a_hill_on_the_field_leads_to_its_program() {
    let mut desk = Desk::new(104, 60);
    let field = desk.ui.rect(desk.app.parts.field);
    // the loudest came first: it has the middle
    let (x, y) = (field.x + field.w / 2, field.y + field.h - 4);
    desk.mouse(MouseKind::Motion, x, y);
    desk.mouse(MouseKind::Press, x, y);
    desk.mouse(MouseKind::Release, x, y);
    (0..5).for_each(|_| desk.frame());
    assert_eq!(desk.app.chosen.as_deref(), Some("loud"));
}

#[test]
fn the_accent_glides_from_what_is_seen_to_whatever_it_is_handed() {
    let mut desk = Desk::new(104, 40);
    let accent = |desk: &Desk| desk.ui.theme().accent;
    let hand = |desk: &mut Desk, [r, g, b]: [u8; 3], ms| {
        let accent = Accent { color: Color::rgb(r, g, b), fade: Duration::from_millis(ms) };
        desk.app.update(&mut desk.ui, Msg::Accent(accent));
    };
    hand(&mut desk, [0, 0, 0], 0);
    assert_eq!(accent(&desk), Color::rgb(0, 0, 0), "the first is there at once");

    hand(&mut desk, [240, 0, 0], 1000);
    let reds: Vec<u8> = (0..5)
        .map(|_| {
            desk.frame();
            accent(&desk).r()
        })
        .collect();
    assert!(reds.windows(2).all(|pair| pair[0] < pair[1]) && reds[4] < 200, "{reds:?}");
    // another one on the way: no jump, and the first is forgotten
    hand(&mut desk, [0, 240, 0], 1000);
    let before = accent(&desk).r();
    desk.frame();
    assert!(before.abs_diff(accent(&desk).r()) < 20, "{before} {:?}", accent(&desk));
    (0..12).for_each(|_| desk.frame());
    assert_eq!(accent(&desk), Color::rgb(0, 240, 0));
}

#[test]
fn the_other_vital_signs_stand_beside_the_heart() {
    for (w, h) in [(80, 40), (150, 45)] {
        let text = Desk::new(w, h).text();
        let row = |name: &str| {
            let row = text.lines().find_map(|line| Some(line.split_once(name)?.1));
            let row = row.unwrap_or_else(|| panic!("no {name} at {w}x{h}:\n{text}"));
            row.split_whitespace().filter(|word| word.is_ascii() || word.contains('°'))
        };
        let values = |name: &str| row(name).collect::<Vec<_>>().join(" ");
        assert_eq!(values("processor"), "50% 61°");
        assert_eq!(values("memory "), "25% 4.0 GB");
        assert_eq!(values("network"), "2.9 MB/s 0");
        assert_eq!(values("disk"), "r 0 w 49 KB/s");
        assert_eq!(values("AMD"), "asleep");
        assert_eq!(values("NVIDIA"), "37% 46°");
        assert_eq!(values("battery"), "88% 2:05 h left");
    }
}

#[test]
fn the_field_tells_what_a_program_did_and_when() {
    let mut desk = Desk::new(104, 60);
    (0..14).for_each(|_| desk.second());
    let field = desk.ui.rect(desk.app.parts.field);
    let text = desk.text();
    assert!(text.contains(" 5 s") && !text.contains(" ago"), "{text}");
    // straight back from the middle: the same program, longer ago
    let mut back = |rows: i32| {
        desk.mouse(MouseKind::Motion, field.x + field.w / 2, field.y + field.h - rows);
        let text = desk.text();
        let told = text.lines().find(|line| line.contains(" ago")).map(str::to_owned);
        told.map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let at = words.iter().position(|word| *word == "loud").expect(&line);
            assert_eq!(words[at + 1], "+52", "{line}");
            words[at + 2].parse::<u32>().unwrap()
        })
    };
    assert_eq!(back(2), None, "at the front it is now");
    let (near, far) = (back(8).unwrap(), back(14).unwrap());
    assert!(near >= 1 && far > near, "{near} {far}");
}

#[test]
fn the_past_says_in_one_line_what_it_was_like() {
    let mut desk = Desk::new(160, 45);
    let past = desk.ui.rect(desk.app.parts.past);
    for x in [past.x + 30, past.right() - 3] {
        desk.mouse(MouseKind::Motion, x, past.y + 4);
        let line = desk.ui.screen().row_text(past.y);
        let line: String = line.chars().skip(past.x as usize).collect();
        assert!(
            line.contains("115 working   +52 loud   +13 calm") && line.contains(" ago"),
            "{line}"
        );
        assert!(line.trim_end().chars().count() as i32 <= past.w, "{line}");
    }
}

#[test]
fn the_chosen_row_has_one_ground_all_along() {
    let mut desk = Desk::new(104, 40);
    desk.key(Key::Down);
    let list = desk.ui.rect(desk.app.parts.list);
    let ground = |y: i32| {
        let row: Vec<_> =
            (list.x..list.right()).map(|x| desk.ui.screen().get(x, y).unwrap().bg).collect();
        assert!(row.iter().all(|bg| *bg == row[0]), "{row:?}");
        row[0]
    };
    assert_ne!(ground(list.y + 1), ground(list.y + 2));
}
