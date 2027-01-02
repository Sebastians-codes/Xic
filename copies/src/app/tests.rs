//! The whole window without a terminal: what the keeper says and keys in, rows of text out.

use std::sync::mpsc::{Receiver, channel};

use qxtui::anim::Clock;
use qxtui::terminal::{MouseEvent, MouseKind};

use super::*;
use crate::item::tests::copy;

/// When somebody looks, by the clock on the wall.
const NOW: u64 = 10_000;

/// One clear pixel.
const DOT: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
\0\0\0\rIDATx\x9cc\xf8\xff\xff?\x03\0\x08\xfc\x02\xfe\xa7\x9a\xa0\xa0\0\0\0\0IEND\xaeB`\x82";

struct Rig {
    ui: Ui<Copies>,
    app: Copies,
    asked: Receiver<Ask>,
}

impl Rig {
    /// A window that has just been opened.
    fn new(w: i32, h: i32) -> Self {
        let mut ui = Ui::new(w, h);
        *ui.clock_mut() = Clock::Virtual(Duration::ZERO);
        ui.hold_jobs();
        let app = build(&mut ui, || NOW);
        let mut rig = Self { ui, app, asked: channel().1 };
        rig.meet();
        rig
    }

    /// The keeper is there, or another one is.
    fn meet(&mut self) {
        let (to, asked) = channel();
        self.asked = asked;
        let gone = |_| io::ErrorKind::BrokenPipe.into();
        self.say(Msg::Met(Box::new(move |what| to.send(what).map_err(gone))));
        assert_eq!(self.asks(), [Ask::Follow]);
    }

    /// With these copies, the last one the newest.
    fn with(w: i32, h: i32, texts: &[&str]) -> Self {
        let mut rig = Self::new(w, h);
        for (id, text) in (1..).zip(texts) {
            rig.hear(Told::Copy(copy(id, Kind::Text, text)));
        }
        rig.hear(Told::All);
        rig
    }

    fn say(&mut self, msg: Msg) {
        self.app.update(&mut self.ui, msg);
        self.settle();
    }

    fn hear(&mut self, told: Told) {
        self.say(Msg::Told(told));
    }

    fn frame(&mut self, seconds: f64) {
        self.ui.clock_mut().advance(Duration::from_secs_f64(seconds));
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    /// Until nothing moves, which has to be soon.
    fn settle(&mut self) {
        self.frame(0.01);
        for _ in 0..400 {
            if !self.ui.animating() {
                return;
            }
            self.frame(0.01);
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

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let (px, py, button, shift, ctrl, alt) = (-1, -1, 0, false, false, false);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.settle();
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, x, y);
        self.mouse(MouseKind::Release, x, y);
    }

    fn asks(&self) -> Vec<Ask> {
        self.asked.try_iter().collect()
    }

    fn text(&self) -> String {
        (0..self.ui.size().h).map(|y| self.ui.screen().row_text(y) + "\n").collect()
    }

    /// Where a text stands.
    fn place(&self, of: &str) -> (i32, i32) {
        let text = self.text();
        let found = text.lines().zip(0..).find_map(|(row, y)| {
            let at = row.find(of)?;
            Some((row[..at].chars().count() as i32, y))
        });
        found.unwrap_or_else(|| panic!("{of} is not in\n{text}"))
    }

    fn has(&self, of: &str) -> bool {
        self.text().contains(of)
    }
}

#[test]
fn the_newest_is_chosen_and_shown_whole() {
    for (w, h) in [(1, 1), (20, 5), (60, 12), (60, 24), (90, 24), (200, 60)] {
        let rig = Rig::with(w, h, &["older", "the newest\nwith a second line"]);
        assert_eq!(rig.app.chosen, Some(2), "{w}x{h}");
        if w >= 60 {
            assert!(rig.has("older") && rig.has("2 copies"), "{w}x{h}:\n{}", rig.text());
            let whole = h >= BELOW || w >= BESIDE;
            assert!(rig.has("2 lines"), "{w}x{h}:\n{}", rig.text());
            assert_eq!(rig.has("letters, 2 lines"), whole, "{w}x{h}:\n{}", rig.text());
        }
    }
    let rig = Rig::with(90, 24, &["older", "newest"]);
    assert!(rig.place("newest").1 < rig.place("older").1);
    assert!(rig.has("2 h"), "{}", rig.text());
}

#[test]
fn enter_copies_it_again_and_closes_once_it_is_there() {
    let mut rig = Rig::with(90, 24, &["one", "two", "three"]);
    rig.key(Key::Down);
    rig.key(Key::Enter);
    assert_eq!(rig.asks(), [Ask::Take(2)]);
    assert!(!rig.app.is_closed, "it may not be there yet");
    rig.hear(Told::Taken(2));
    assert!(rig.app.is_closed);

    let mut rig = Rig::with(90, 24, &["one"]);
    rig.key(Key::Enter);
    rig.hear(Told::Lost(1));
    rig.hear(Told::Taken(9));
    assert!(!rig.app.is_closed, "that was another's");
}

#[test]
fn what_is_typed_finds_and_escape_first_shows_all_again() {
    let mut rig = Rig::with(90, 24, &["Let it snow", "rain", "snow and rain"]);
    rig.typed("snow");
    assert!(rig.has("2 of 3") && rig.app.chosen == Some(3), "{}", rig.text());
    rig.typed(" let");
    assert!(rig.has("1 of 3") && rig.app.chosen == Some(1), "{}", rig.text());
    rig.typed("x");
    assert!(rig.has("Nothing you copied has that in it") && rig.app.chosen.is_none());
    rig.key(Key::Enter);
    assert_eq!(rig.asks(), [], "there is nothing to copy");
    rig.key(Key::Escape);
    assert!(rig.has("3 copies") && rig.app.chosen == Some(3), "{}", rig.text());
    rig.key(Key::Escape);
    assert!(rig.app.is_closed);
}

#[test]
fn a_long_text_is_found_by_what_is_not_told_at_once() {
    let mut rig = Rig::with(90, 24, &["short"]);
    let long = "the beginning".to_owned() + &"\nmore".repeat(40) + "\nthe needle";
    let told = copy(2, Kind::Text, "the beginning");
    rig.hear(Told::Copy(copies::Copy { bytes: long.len(), ..told.clone() }));
    assert_eq!(rig.asks(), [Ask::Whole(2)], "the chosen one is shown whole");
    rig.hear(Told::Copy(copies::Copy { id: 3, bytes: long.len(), ..told.clone() }));
    rig.hear(Told::Copy(copies::Copy { id: 4, bytes: SEARCHED + 1, ..told }));
    assert_eq!(rig.asks(), [Ask::Whole(3), Ask::Whole(4)]);
    rig.hear(Told::Whole(3, long.into_bytes()));
    rig.typed("needle");
    assert_eq!(rig.app.chosen, Some(3));
    assert!(rig.has("the needle") && !rig.has("the beginning\nmore"), "{}", rig.text());
    assert_eq!(rig.asks(), [], "what is on its way is not asked for again");
}

#[test]
fn a_copy_made_meanwhile_comes_to_the_top() {
    let mut rig = Rig::with(90, 24, &["one", "two"]);
    rig.hear(Told::Copy(copy(3, Kind::Text, "three")));
    assert_eq!(rig.app.chosen, Some(3), "whoever is at the top wants the newest");
    rig.key(Key::Down);
    rig.hear(Told::Copy(copy(4, Kind::Text, "four")));
    assert_eq!(rig.app.chosen, Some(2), "whoever chose one keeps it");
    rig.hear(Told::Now(Some(2)));
    assert!(rig.has("on the clipboard") && !rig.has("copied 2"), "{}", rig.text());
    rig.ui.resize(120, 24);
    rig.settle();
    assert!(rig.has("on the clipboard, copied 2 hours ago"), "{}", rig.text());
}

#[test]
fn one_is_forgotten_at_once_and_all_only_when_asked() {
    let mut rig = Rig::with(100, 24, &["one", "two", "three"]);
    rig.key(Key::Down);
    rig.key(Key::Delete);
    assert_eq!(rig.asks(), [Ask::Forget(2)]);
    rig.hear(Told::Gone(2));
    assert_eq!(rig.app.chosen, Some(1), "the one in its place");
    rig.key(Key::Delete);
    rig.hear(Told::Gone(1));
    assert_eq!((rig.app.chosen, rig.asks()), (Some(3), vec![Ask::Forget(1)]));

    let all = KeyEvent { shift: true, ..KeyEvent::of(Key::Delete) };
    rig.press(all);
    assert!(rig.has("Forget all 1 copy?") && rig.asks().is_empty(), "{}", rig.text());
    rig.key(Key::Escape);
    assert!(!rig.has("Forget all") && rig.asks().is_empty() && !rig.app.is_closed);
    rig.press(all);
    rig.key(Key::Enter);
    assert_eq!(rig.asks(), [Ask::Clear]);
    rig.hear(Told::Gone(3));
    assert!(rig.has("You have not copied anything yet"), "{}", rig.text());
}

#[test]
fn delete_in_what_is_typed_is_for_that() {
    let mut rig = Rig::with(90, 24, &["abc"]);
    rig.typed("ab");
    rig.key(Key::Left);
    rig.key(Key::Delete);
    assert!(rig.app.shelf.words() == ["a"] && rig.asks().is_empty());
    rig.key(Key::Delete);
    assert_eq!(rig.asks(), [Ask::Forget(1)]);
}

#[test]
fn a_click_chooses_and_a_second_copies() {
    let mut rig = Rig::with(100, 24, &["one", "two", "three"]);
    let (x, y) = rig.place("one");
    rig.click(x, y);
    assert_eq!((rig.app.chosen, rig.asks()), (Some(1), vec![]));
    rig.click(x, y);
    assert_eq!(rig.asks(), [Ask::Take(1)]);
    let (x, y) = rig.place("forget");
    rig.click(x, y);
    assert_eq!(rig.asks(), [Ask::Forget(1)]);
}

#[test]
fn a_picture_is_shown_once_it_was_made_small() {
    let mut rig = Rig::with(100, 30, &["text"]);
    let picture = copies::Copy { size: [1, 1], bytes: DOT.len(), ..copy(2, Kind::Picture, "") };
    rig.hear(Told::Copy(picture.clone()));
    assert_eq!(rig.asks(), [Ask::Whole(2)], "once, for the list and for what is beside it");
    let (_, y) = rig.place("≡ text");
    assert_eq!(y, 2 + PICTURE.h, "it has its room from the start");
    rig.hear(Told::Whole(2, DOT.to_vec()));
    rig.ui.run_held_jobs();
    rig.frame(0.01);
    // no terminal says that it has one: then it is taken to have it
    rig.frame(6.0);
    rig.settle();
    assert!(matches!(rig.app.small.get(&2), Some(Some(_))));
    assert!(rig.app.large.as_ref().is_some_and(|large| large.id == 2));
    assert_eq!(rig.asks(), []);

    // one that is none is a line like any other, and can still be copied
    rig.hear(Told::Copy(copies::Copy { id: 3, ..picture }));
    rig.hear(Told::Whole(3, b"GIF89a".to_vec()));
    rig.ui.run_held_jobs();
    rig.settle();
    assert!(rig.has("It can't be shown here"), "{}", rig.text());
    assert!(rig.asks().len() == 1 && rig.place("≡ text").1 == 2 + 2 + PICTURE.h);
    rig.key(Key::Enter);
    assert_eq!(rig.asks(), [Ask::Take(3)]);
}

#[test]
fn a_long_list_follows_the_chosen_one() {
    let texts: Vec<String> = (1..=100).map(|nth| format!("number {nth}")).collect();
    let mut rig = Rig::with(90, 20, &texts.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(rig.has("number 100") && !rig.has("number 50 "));
    rig.key(Key::End);
    assert!(rig.app.chosen == Some(1) && rig.has("number 1 "), "{}", rig.text());
    rig.key(Key::PageUp);
    assert!(rig.app.chosen == Some(18), "{:?}", rig.app.chosen);
    let (x, y) = (10, 8);
    rig.mouse(MouseKind::WheelUp, x, y);
    assert!(rig.app.chosen == Some(18), "the wheel only looks");
    rig.key(Key::Home);
    assert!(rig.app.chosen == Some(100) && rig.place("number 100").1 == 2);
}

#[test]
fn where_nobody_keeps_them_it_says_so_and_goes_on_when_somebody_does() {
    let mut rig = Rig::new(90, 24);
    assert!(!rig.has("You have not copied"), "it is not known yet");
    rig.say(Msg::Alone(Alone::NoKeeper));
    assert!(rig.has("from when you log in the next time"), "{}", rig.text());
    rig.meet();
    rig.hear(Told::Copy(copy(1, Kind::Text, "one")));
    rig.hear(Told::All);
    assert!(rig.has("one") && !rig.has("log in"), "{}", rig.text());
    // one that is gone took its copies with it
    rig.say(Msg::Alone(Alone::NoKeeper));
    rig.meet();
    rig.hear(Told::All);
    assert!(rig.has("You have not copied anything yet"), "{}", rig.text());
    rig.say(Msg::Alone(Alone::NoDesktop));
    assert!(rig.has("There is no xic here"), "{}", rig.text());
}

#[test]
fn files_links_and_colours_are_shown_as_what_they_are() {
    let mut rig = Rig::with(100, 30, &["https://xic.example/a", "#ffaa00"]);
    assert!(rig.has("rgb(255, 170, 0)") && rig.has("hsl(40, 100%, 50%)"), "{}", rig.text());
    rig.key(Key::Down);
    assert!(rig.has("Link"), "{}", rig.text());
    let list = "file:///home/me/A%20day.png\r\nfile:///srv/b\r\n";
    rig.hear(Told::Copy(copy(3, Kind::Files, list)));
    rig.key(Key::Home);
    assert!(rig.has("A day.png, b") && rig.has("2 files"), "{}", rig.text());
    let [folder, name] = ["/home/me  ", "▨ A day.png"].map(|text| rig.place(text));
    assert_eq!((name.0 - folder.0, name.1 - folder.1), (1, 1), "{}", rig.text());
}

#[test]
fn one_kind_can_be_shown_alone() {
    let texts = ["one", "https://xic.example/a", "two", "#ffaa00"];
    let mut rig = Rig::with(120, 24, &texts);
    assert!(rig.has("4 copies") && rig.has("2 texts") && rig.has("1 colour"), "{}", rig.text());
    rig.key(Key::Tab);
    assert_eq!((rig.app.only, rig.app.chosen), (Some(Family::Text), Some(3)));
    assert!(rig.has("≡ one") && !rig.has("xic.example"), "{}", rig.text());
    rig.key(Key::BackTab);
    rig.key(Key::BackTab);
    assert_eq!(rig.app.only, Some(Family::Color), "before the first are all, and then the last");

    // one that is clicked again lets the others come back
    let (x, y) = rig.place("1 link");
    rig.click(x, y);
    assert_eq!((rig.app.only, rig.app.chosen), (Some(Family::Link), Some(2)));
    rig.click(x, y);
    assert_eq!((rig.app.only, rig.app.chosen), (None, Some(4)));

    // those of which none is found are passed over
    rig.typed("o");
    assert!(rig.has("2 of 4") && rig.has("0 colours"), "{}", rig.text());
    rig.key(Key::Tab);
    rig.key(Key::Tab);
    assert_eq!(rig.app.only, None);
    rig.key(Key::Tab);
    for (only, is_closed) in [(Some(Family::Text), false), (None, false), (None, true)] {
        rig.key(Key::Escape);
        assert_eq!((rig.app.only, rig.app.is_closed), (only, is_closed));
    }

    // the last of its kind takes that with it
    let mut rig = Rig::with(120, 24, &["one", "https://xic.example/a"]);
    rig.app.only = Some(Family::Link);
    rig.hear(Told::Gone(2));
    assert!(rig.app.only.is_none() && rig.app.chosen == Some(1) && !rig.has("1 text"));
}

#[test]
fn what_is_older_stands_below_a_line_that_says_so() {
    let mut rig = Rig::with(90, 24, &["old", "older"]);
    assert!(!rig.has("over an hour ago"), "there is none that is newer");
    rig.hear(Told::Copy(copies::Copy { when: NOW - 60, ..copy(3, Kind::Text, "new") }));
    let [new, line, old] = ["≡ new", "over an hour ago", "≡ older"].map(|text| rig.place(text).1);
    assert_eq!([new, line, old], [2, 4, 5], "{}", rig.text());
    rig.key(Key::Down);
    assert_eq!(rig.app.chosen, Some(2), "nobody can choose it");
    rig.click(6, line);
    assert_eq!(rig.app.chosen, Some(2));
    rig.typed("old");
    assert!(!rig.has("over an hour ago") && rig.place("≡ old").1 == 2, "{}", rig.text());
}

#[test]
fn a_picture_can_be_drawn_on() {
    let mut rig = Rig::with(90, 24, &["text"]);
    rig.hear(Told::Copy(copy(7, Kind::Picture, "")));
    rig.key(Key::Up);
    assert_eq!(rig.app.chosen, Some(7));
    rig.press(KeyEvent { ctrl: true, ..KeyEvent::of_char('e') });
    assert!(!rig.app.is_closed && !rig.has("Ctrl E"), "there is nothing to do it with");
    rig.app.editor = Some("/nowhere/shots".into());
    rig.key(Key::Down);
    rig.press(KeyEvent { ctrl: true, ..KeyEvent::of_char('e') });
    assert!(!rig.app.is_closed && !rig.has("Ctrl E"), "a text is no picture");
    rig.key(Key::Up);
    assert!(rig.has("Ctrl E edit"), "{}", rig.text());
    rig.press(KeyEvent { ctrl: true, ..KeyEvent::of_char('e') });
    assert!(rig.app.is_closed && rig.app.edits == Some(7));
}

#[test]
fn what_is_kept_is_as_the_settings_have_it() {
    let mut rig = Rig::with(90, 20, &[]);
    assert!(rig.has("until you log out"), "{}", rig.text());
    rig.hear(Told::Rules(copies::Rules { most: 50, lasts: 3600 }));
    assert!(rig.has("kept in memory for an hour"), "{}", rig.text());
    rig.hear(Told::Rules(copies::Rules { most: 0, lasts: 3600 }));
    assert!(rig.has("Your copies are not kept") && rig.has("Clipboard"), "{}", rig.text());
}
