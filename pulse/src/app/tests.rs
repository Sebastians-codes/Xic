//! The whole screen without a terminal: samples and keys in, rows of text out.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use qxtui::anim::Clock;
use qxtui::terminal::{MouseEvent, MouseKind};

use desk::accent::Accent;

use super::*;
use crate::body::{Pace, Traffic};
use crate::diagnosis::Kind;
use crate::game::{Frame as GameFrame, Game};
use crate::read::tests::Folder;
use crate::read::vitals::{Battery, Card, Charge, Doing, Flow, Vitals};
use crate::read::{Held, Memory, Proc, Ticks, Waits};
use crate::record::{Frame, Kept};

mod offers;
mod pages;
mod timeline;

/// When the desk was set up, by the clock on the wall.
const WALL: f64 = 100_000.0;

type Ended = Rc<RefCell<Vec<(Target, How)>>>;
type Errands = Rc<RefCell<Vec<Errand>>>;

struct Desk {
    ui: Ui<Pulse>,
    app: Pulse,
    ended: Ended,
    errands: Errands,
    second: u64,
    /// The games that are played, and since which one.
    plays: Vec<(&'static str, u64)>,
}

fn proc(pid: i32, name: &str, ticks: u64) -> Proc {
    let held = Held { ram: 200 << 20, swapped: 0 };
    let (name, mine) = (name.into(), name != "root's");
    Proc {
        pid,
        parent: 1,
        started: pid as u64 + 7,
        name,
        mine,
        ticks,
        held,
        threads: 1,
        ..Proc::default()
    }
}

const QUAKE: &str = "Quake II: a very long title for so small a window";

/// A game that shows a hundred frames a second, and after three seconds one 90 ms late.
fn game(name: &str, first: f64, now: f64) -> Game {
    let frame = |n: u32| {
        let late = if n < 300 { 0.0 } else { 0.09 };
        let wait = (n > 0).then_some(if n == 300 { 0.1 } else { 0.01 });
        let at = first + f64::from(n) * 0.01 + late;
        (at * 1e6, GameFrame { at, wait, drawn: 1 })
    };
    let frames = (0..).map(frame).take_while(|(_, frame)| frame.at <= now).collect();
    Game { name: name.into(), refresh: 165.0, frames }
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
        let errands = Errands::default();
        let to = errands.clone();
        let app = build(&mut ui, ender, Box::new(move |errand| to.borrow_mut().push(errand)));
        let mut desk = Self { ui, app, ended, errands, second: 0, plays: Vec::new() };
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
        let (at, wall, waits) = (Duration::from_secs(at), WALL + at as f64, Waits::default());
        let doing =
            Doing { busy: Some(37), heat: Some(46_000), power: Some(5_000), ..Doing::default() };
        let cards = [("AMD", None), ("NVIDIA", Some(doing))];
        let left = Some(Duration::from_secs(2 * 3600 + 5 * 60));
        let vitals = Vitals {
            network: Flow { into: at.as_secs() * 3_000_000, out: 0 },
            disk: Flow { into: 0, out: at.as_secs() * 50_000 },
            heat: Some(61_400),
            cards: cards.map(|(maker, doing)| Card { maker, doing }).to_vec(),
            battery: Some(Battery {
                full: 88,
                charge: Charge::Draining,
                left,
                power: Some(14_000),
            }),
        };
        let games = self.plays.iter().map(|(name, first)| game(name, WALL + *first as f64, wall));
        let games = games.collect();
        let sample =
            Sample { at, wall, all, threads: vec![all], memory, waits, vitals, games, procs };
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
            // as a terminal tells of it: the space bar is a key of its own
            let key = if ch == ' ' { KeyEvent::of(Key::Space) } else { KeyEvent::of_char(ch) };
            self.ui.dispatch_key(&mut self.app, &key);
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
        let past = h >= if w >= BESIDE { FOR_PAST } else { FOR_PAST_BELOW };
        assert_eq!(text.contains("all out"), past, "{w}x{h}:\n{text}");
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
    let head = |desk: &Desk| desk.ui.screen().row_text(before.y);
    assert!(head(&desk).contains("program"));
    desk.typed("/cal");
    assert_eq!(desk.rows(), ["calm +13"]);
    assert_eq!(desk.ui.rect(desk.app.parts.list), before, "nothing moves for it");
    let all = desk.app.body.loads.len();
    assert!(head(&desk).contains("/ cal") && head(&desk).contains(&format!("1 of {all}")));
    desk.key(Key::Escape);
    assert_eq!(desk.rows().len(), 3);
    assert!(head(&desk).contains("program"));
    // and so does what everybody else has for it
    let ctrl_f = KeyEvent { ctrl: true, ..KeyEvent::of_char('f') };
    desk.ui.dispatch_key(&mut desk.app, &ctrl_f);
    desk.typed("lou");
    desk.ui.dispatch_key(&mut desk.app, &ctrl_f);
    assert_eq!(desk.rows(), ["loud +52"]);
    assert!(head(&desk).contains("/ lou"), "{}", head(&desk));
    desk.key(Key::Escape);
    // the letters are commands again
    desk.typed("s");
    assert_ne!(desk.app.body.order(), Body::default().order());
}

#[test]
fn what_was_found_is_chosen_and_stays_until_all_is_wanted_again() {
    let mut desk = Desk::new(80, 24);
    desk.typed("/LOU");
    desk.key(Key::Enter);
    assert_eq!((desk.app.chosen.as_deref(), desk.rows().len()), (Some("loud"), 1));
    // now letters are commands, and what is looked for can be changed
    desk.typed("x");
    assert!(desk.text().contains("end it?"));
    desk.key(Key::Escape);
    desk.typed("/x");
    assert_eq!(desk.rows().len(), 0);
    assert!(desk.text().contains("No program is called that"), "{}", desk.text());
    desk.key(Key::Backspace);
    desk.key(Key::Down);
    assert_eq!(desk.rows(), ["loud +52"]);
    desk.key(Key::Escape);
    assert_eq!((desk.rows().len(), desk.app.chosen.as_deref()), (3, Some("loud")));
}

#[test]
fn each_beat_is_heard_once_while_the_field_moves() {
    let mut desk = Desk::new(118, 40);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let to = heard.clone();
    desk.app.listener = Box::new(move |beat| to.borrow_mut().push(*beat));
    (0..10).for_each(|_| desk.second());
    let heard = heard.borrow();
    // half of the one thread is in use, and that is 115 beats a minute
    assert!((18..=20).contains(&heard.len()), "{}", heard.len());
    assert!(heard.windows(2).all(|pair| pair[0].at < pair[1].at));
    assert_eq!(heard.last(), desk.app.heart.beats().last());
}

#[test]
fn a_program_that_is_pointed_at_is_named_once() {
    let mut desk = Desk::new(118, 40);
    desk.key(Key::Down);
    let field = desk.ui.rect(desk.app.parts.field);
    let row = desk.ui.screen().row_text(field.y + field.h - 2);
    let names: String = row.chars().take(field.w as usize).collect();
    assert_eq!(names.matches("loud").count(), 1, "{names}");
}

#[test]
fn nothing_ends_before_it_was_asked_and_then_exactly_what_was_chosen() {
    let mut desk = Desk::new(104, 40);
    desk.typed("x");
    assert!(!desk.text().contains("end it?"), "nothing is chosen");
    desk.key(Key::Escape);
    desk.key(Key::Escape);
    desk.key(Key::Down);
    desk.typed("x");
    assert!(desk.text().contains("end it?"), "{}", desk.text());
    assert!(desk.ended.borrow().is_empty());
    desk.key(Key::Escape);
    assert!(!desk.text().contains("end it?") && desk.ended.borrow().is_empty());
    desk.typed("x");
    desk.key(Key::Enter);
    assert_eq!(*desk.ended.borrow(), [((10, 17), How::Ask), ((11, 18), How::Ask)]);
    desk.key(Key::Enter);
    assert_eq!(desk.ended.borrow().len(), 2, "an answer is given once");
}

#[test]
fn what_belongs_to_the_system_is_not_even_asked_about() {
    let mut desk = Desk::new(104, 40);
    (0..3).for_each(|_| desk.key(Key::Down));
    assert_eq!(desk.app.chosen.as_deref(), Some("root's"));
    desk.typed("x");
    assert!(!desk.text().contains("end it?"), "{}", desk.text());
    assert!(desk.text().contains("it belongs to the system, not to you"), "{}", desk.text());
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
        let color = Color::rgb(r, g, b);
        let others = Some([color.mix(Color::rgb(0, 0, 200), 0.5); 2]);
        let accent = Accent { color, others, fade: Duration::from_millis(ms) };
        desk.app.update(&mut desk.ui, Msg::Desk(News::Accent(accent)));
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
    let pair = |desk: &Desk| desk::shade::of(desk.ui.theme()).1.unwrap()[0];
    let (way, there) = (pair(&desk), Color::rgb(0, 120, 100));
    assert!(way != there, "the two that go with it are on their way as well");
    (0..12).for_each(|_| desk.frame());
    assert_eq!((accent(&desk), pair(&desk)), (Color::rgb(0, 240, 0), there));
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
    let mut desk = Desk::new(104, 76);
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

/// Ten minutes before the desk was set up: `old` works and works, and for the last five of them
/// nobody recorded.
fn with_a_past(w: i32, h: i32) -> (Desk, Folder) {
    // tests run side by side, and each has a record of its own
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = Folder::new(&format!("past-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    for n in 0..60 {
        let kept = |name: &str, share: f32| Kept {
            name: name.into(),
            share,
            held: Held { ram: 300 << 20, swapped: 0 },
            count: 3,
            parts: vec![share],
            traffic: Some(Traffic { disk: None, links: Pace { into: 2e4, out: 0.0 } }),
        };
        let memory = Memory { total: 16 << 30, available: 4 << 30, ..Memory::default() };
        let (share, loads) = (0.6, vec![kept("old", 0.5), kept("calm", 0.1)]);
        let at = WALL - 600.0 + f64::from(n) * 5.0;
        let frame = Frame { at, share, threads: vec![0.6], memory, loads, ..Frame::default() };
        recorder.write(&frame).unwrap();
    }
    let desk = Desk::new(w, h);
    Reading::new(folder.0.clone(), desk.app.record.clone()).look(WALL, |_| {}).unwrap();
    (desk, folder)
}

#[test]
fn a_drag_in_the_graph_takes_the_whole_screen_back_and_escape_to_now() {
    let (mut desk, _folder) = with_a_past(160, 45);
    desk.ui.focus(desk.app.parts.list);
    let past = desk.ui.rect(desk.app.parts.past);
    // beside now, so that it goes on to end now
    (0..5).for_each(|_| desk.mouse(MouseKind::WheelDown, past.right() - 2, past.y + 4));
    (0..12).for_each(|_| desk.frame());
    let span = desk.ui.get(desk.app.parts.past).unwrap().span();
    assert!(!desk.app.away && (1500.0..1800.0).contains(&span), "{span}");
    let across = |minutes: i32| {
        let (left, right) = (past.x + 9, past.right() - 2);
        right - (f64::from((right - left) * minutes) * 60.0 / span) as i32
    };
    desk.mouse(MouseKind::Press, across(8), past.y + 4);
    let held = desk.app.time();
    assert!((held - (WALL + 8.0 - 480.0)).abs() < 40.0, "{held}");
    (0..5).for_each(|_| desk.second());
    assert_eq!(desk.app.time(), held, "it stays under the hand");
    let text = desk.text();
    for told in ["+65 old", "today", " min ", "75%"] {
        assert!(text.contains(told), "{told}:\n{text}");
    }
    assert!(!text.contains("loud"), "{text}");
    assert_eq!(desk.app.body.rate().round(), 128.0);

    desk.mouse(MouseKind::Motion, across(9), past.y + 4);
    assert!(desk.app.time() < held - 30.0);
    desk.mouse(MouseKind::Release, across(9), past.y + 4);
    let from = desk.app.time();
    (0..5).for_each(|_| desk.second());
    assert!((desk.app.time() - from - 5.0).abs() < 0.3, "then it goes on");
    // nothing of what is gone can be ended
    desk.key(Key::Down);
    desk.typed("x");
    assert!(desk.text().contains("this is the past") && !desk.text().contains("end it?"));

    desk.key(Key::Escape);
    assert_eq!(desk.rows(), ["loud +52", "calm +13", "root's ·"]);
    assert!(!desk.text().contains("today") && desk.app.then().is_none());
    assert_eq!(desk.app.body.signs.cpu.trend.len(), 17, "it had gone on all the time");
}

#[test]
fn the_keys_go_back_and_over_what_nobody_recorded() {
    let (mut desk, _folder) = with_a_past(80, 24);
    desk.typed(",");
    // the last there is lies before the time in which nobody recorded
    assert!((desk.app.time() - (WALL - 305.0)).abs() < 1.0, "{}", desk.app.time());
    assert!(desk.app.then().is_some() && desk.text().contains("old"), "{}", desk.text());
    let then = desk.app.time();
    desk.typed(",");
    assert!(desk.app.time() < then - 4.0);
    desk.key(Key::Escape);
    assert!(desk.app.then().is_none());

    let mut desk = Desk::new(80, 24);
    desk.typed(",");
    assert!(desk.app.then().is_none() && desk.text().contains("no past yet"), "{}", desk.text());
}

#[test]
fn the_wheel_looks_closer_at_the_place_under_the_pointer() {
    let (mut desk, _folder) = with_a_past(160, 45);
    let past = desk.ui.rect(desk.app.parts.past);
    let settle = |desk: &mut Desk| (0..12).for_each(|_| desk.frame());
    (0..5).for_each(|_| desk.mouse(MouseKind::WheelDown, past.right() - 2, past.y + 4));
    settle(&mut desk);
    // the time that is said of the place: the same before and after
    let (x, y) = (past.right() - 20, past.y + 4);
    let said = |desk: &mut Desk| {
        desk.mouse(MouseKind::Motion, x, y);
        let line = desk.ui.screen().row_text(past.y);
        let time = line.split_whitespace().find(|word| word.matches(':').count() == 2);
        let parts: Vec<i32> = time.expect(&line).split(':').map(|n| n.parse().unwrap()).collect();
        parts[0] * 3600 + parts[1] * 60 + parts[2]
    };
    let before = said(&mut desk);
    (0..4).for_each(|_| desk.mouse(MouseKind::WheelUp, x, y));
    settle(&mut desk);
    assert!(desk.app.away);
    assert!((said(&mut desk) - before).abs() <= 25, "{before} {}", said(&mut desk));
    desk.key(Key::Escape);
    assert!(!desk.app.away);
}

#[test]
fn what_is_wrong_is_said_above_the_field_and_leads_to_its_program() {
    let (mut desk, _folder) = with_a_past(104, 60);
    let grows = Finding { name: "calm".into(), kind: Kind::Grows(3 << 30, 240), with: None };
    desk.app.update(&mut desk.ui, Msg::Found(vec![grows]));
    desk.second();
    let field = desk.ui.rect(desk.app.parts.field);
    let line = desk.ui.screen().row_text(field.y + 1);
    assert!(line.contains("calm takes more and more memory  +3.0 GB in 4 h"), "{line}");
    for kind in [MouseKind::Motion, MouseKind::Press, MouseKind::Release] {
        desk.mouse(kind, field.x + 10, field.y + 1);
    }
    (0..5).for_each(|_| desk.frame());
    assert_eq!(desk.app.chosen.as_deref(), Some("calm"));
    // it is said of now, not of then
    desk.typed(",");
    assert!(desk.app.then().is_some() && !desk.text().contains("more and more"));
}

#[test]
fn a_game_has_a_band_of_its_own_as_long_as_it_is_played() {
    for (w, h) in [(104, 62), (210, 63), (80, 54)] {
        let mut desk = Desk::new(w, h);
        let before = desk.text();
        assert!(!before.contains("fps"), "{before}");
        desk.plays = vec![(QUAKE, desk.second)];
        (0..3).for_each(|_| desk.second());
        let text = desk.text();
        let told = ["fps", "even  ", "1% low 100", "120", "30", "Quake II: a"];
        assert!(told.iter().all(|told| text.contains(told)), "{w}x{h}:\n{text}");
        assert!(!text.contains("stutter"), "{text}");
        (0..3).for_each(|_| desk.second());
        let text = desk.text();
        assert!(text.contains("stutters  ") && text.contains("1% low 4"), "{w}x{h}:\n{text}");
        assert!(text.contains("a stutter of 100 ms"), "{w}x{h}:\n{text}");
        // it is out of sight: that stays for a while, and then the band goes
        desk.plays.clear();
        (0..3).for_each(|_| desk.second());
        let text = desk.text();
        assert!(text.contains("last seen 3 s ago"), "{w}x{h}:\n{text}");
        if w == 104 {
            (0..60).for_each(|_| desk.second());
            assert!(!desk.text().contains("fps") && desk.rows().len() == 3);
            assert_eq!(desk.ui.rect(desk.app.parts.play).h, 0);
        }
    }
}

#[test]
fn without_room_for_a_band_a_game_is_a_vital_sign() {
    let mut desk = Desk::new(118, 30);
    desk.plays = vec![(QUAKE, desk.second)];
    (0..3).for_each(|_| desk.second());
    let text = desk.text();
    let row = text.lines().find(|line| line.contains("game ")).unwrap_or_else(|| panic!("{text}"));
    assert!(row.contains("100 fps") && row.contains("even"), "{row}");
    assert!(!text.contains("1% low"), "{text}");
}

#[test]
fn each_game_has_its_own_band_as_far_as_there_is_room() {
    for (h, both) in [(62, true), (56, false)] {
        let mut desk = Desk::new(104, h);
        desk.plays = vec![("Quake", desk.second), ("Doom", desk.second + 2)];
        (0..5).for_each(|_| desk.second());
        let text = desk.text();
        let rows: Vec<&str> = text.lines().filter(|line| line.contains("1% low")).collect();
        assert!(rows[0].contains("Quake") && rows[0].contains("stutters"), "{text}");
        assert_eq!(rows.get(1).is_some_and(|row| row.contains("Doom")), both, "{text}");
        // the one that goes on is shown before the one that is out of sight
        desk.plays.remove(0);
        (0..2).for_each(|_| desk.second());
        let text = desk.text();
        let rows: Vec<&str> = text.lines().filter(|line| line.contains("1% low")).collect();
        assert_eq!(rows.len(), 1 + usize::from(both), "{text}");
        let doom = rows.iter().position(|row| row.contains("Doom"));
        assert_eq!(doom, Some(usize::from(both)), "{text}");
    }
}

#[test]
fn of_two_games_each_is_told_by_its_name() {
    let mut desk = Desk::new(80, 30);
    desk.plays = vec![("Cyberpunk 2077", desk.second), ("Hades II", desk.second)];
    (0..4).for_each(|_| desk.second());
    let text = desk.text();
    assert!(text.contains("Cyberpun…") && text.contains("Hades II"), "{text}");
    // the past has a line for each, and goes back to one
    let mut desk = Desk::new(104, 62);
    desk.plays = vec![("Cyberpunk 2077", desk.second), ("Hades II", desk.second)];
    (0..4).for_each(|_| desk.second());
    let past = desk.ui.rect(desk.app.parts.past);
    let starts = |desk: &Desk, name: &str| {
        let rows = past.y..past.bottom();
        rows.filter(|&y| desk.ui.screen().row_text(y).trim_start().starts_with(name)).count()
    };
    let told = ["resting", "Cyberpu…", "Hades II", "game"].map(|name| starts(&desk, name));
    assert_eq!(told, [1, 1, 1, 0], "{}", desk.text());
}
