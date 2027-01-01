//! The pages: what opens and shuts them, what they ask for and what they say.

use super::*;
use crate::about::About;
use crate::app::errand::Want;
use crate::app::vivid::Who;
use crate::away::{Event, What};
use crate::body::{LOOK, Pace, TREND};
use crate::day::Day;
use crate::drain::Spent;
use crate::live::{File, Live, Talk, Thread};
use crate::read::vitals::Cell;
use crate::session::Session;

/// What was asked to be shown last.
fn shown(desk: &Desk) -> Option<Want> {
    let errands = desk.errands.borrow();
    let shown = errands.iter().rev().find_map(|errand| match errand {
        Errand::Show(want) => Some(want.clone()),
        _ => None,
    });
    shown.flatten()
}

fn told(desk: &mut Desk, told: Told) {
    desk.app.update(&mut desk.ui, Msg::Told(told));
    (0..10).for_each(|_| desk.frame());
}

/// Has the page of a program hear all there is to hear.
fn tell_all(desk: &mut Desk, who: &Who) {
    let about = About {
        name: who.0.clone(),
        line: "/usr/bin/loud --at-night".to_owned(),
        kinds: vec![(10, String::new()), (11, "renderer".to_owned())],
        folder: "~/noise".to_owned(),
        began: WALL - 7200.0,
        parents: vec!["zsh".to_owned()],
        files: 12,
        links: 1,
        ..About::default()
    };
    told(desk, Told::About(who.clone(), Some(Box::new(about))));
    let mut day = Day::of(who.0.clone());
    for n in 0..240 {
        let held = Held { ram: 300 << 20, swapped: 0 };
        let share = 0.1;
        let kept =
            Kept { name: who.0.clone(), share, held, count: 2, parts: vec![share], traffic: None };
        let at = WALL - 1200.0 + f64::from(n) * 5.0;
        day.take(&Frame { at, loads: vec![kept], ..Frame::default() });
    }
    told(desk, Told::Day(day));
    for at in 0..3 {
        let live = Live {
            threads: vec![Thread { name: "horn".into(), count: 3, share: 0.42 }],
            wakes: 120.0,
            disk: Some(Pace { into: 0.0, out: 3e6 }),
            connections: 1,
            talks: vec![Talk {
                peer: [10, 0, 0, 7].into(),
                count: 1,
                pace: Pace { into: 4e4, out: 10.0 },
            }],
            files: vec![File { path: "/home/song.flac".to_owned(), at: 30, long: 100 }],
            ..Live::default()
        };
        desk.second();
        let at = desk.app.seen() + f64::from(at) * 0.01;
        told(desk, Told::Live(who.clone(), at, Box::new(live)));
    }
}

#[test]
fn a_page_about_the_chosen_program_opens_tells_all_and_shuts() {
    let mut desk = Desk::new(110, 64);
    desk.key(Key::Down);
    desk.typed("i");
    let Some(Want::About(question)) = shown(&desk) else { panic!("{:?}", shown(&desk)) };
    assert_eq!((&*question.name, question.only), ("loud", None));
    assert_eq!(question.targets, [(10, 17), (11, 18)]);
    tell_all(&mut desk, &("loud".into(), None));
    let text = desk.text();
    for told in [
        "2 processes, 2 threads",
        "runs for 2 h",
        "horn ×3",
        "42%",
        "song.flac, 30% through",
        "10.0.0.7",
        "--at-night",
        "by zsh",
        "the day",
        "processor",
        "woken 120 times",
    ] {
        assert!(text.contains(told), "{told}:\n{text}");
    }
    assert_eq!(desk.ui.rect(desk.app.parts.field).h, 0, "it stands where the field was");

    desk.key(Key::Escape);
    assert!(shown(&desk).is_none() && !desk.text().contains("--at-night"), "{}", desk.text());
    assert!(desk.ui.rect(desk.app.parts.field).h > 0);
}

#[test]
fn two_clicks_open_the_page_and_one_does_not() {
    let mut desk = Desk::new(110, 64);
    let list = desk.ui.rect(desk.app.parts.list);
    let click = |desk: &mut Desk, y: i32| {
        desk.mouse(MouseKind::Press, list.x + 8, list.y + y);
        desk.mouse(MouseKind::Release, list.x + 8, list.y + y);
    };
    click(&mut desk, 1);
    (0..10).for_each(|_| desk.frame());
    click(&mut desk, 2);
    assert!(shown(&desk).is_none(), "each was of another program");
    click(&mut desk, 2);
    assert!(matches!(shown(&desk), Some(Want::About(about)) if &*about.name == "calm"));
}

#[test]
fn one_process_has_a_page_of_its_own() {
    let mut desk = Desk::new(110, 64);
    desk.key(Key::Down);
    desk.key(Key::Right);
    desk.key(Key::Down);
    desk.key(Key::Down);
    desk.typed("i");
    let Some(Want::About(question)) = shown(&desk) else { panic!("{:?}", shown(&desk)) };
    assert_eq!((question.only, &question.targets[..]), (Some(11), &[(11, 18)][..]));
    tell_all(&mut desk, &("loud".into(), Some(11)));
    let text = desk.text();
    assert!(text.contains("process 11") && text.contains("one thread"), "{text}");
    // and the page goes along with what is chosen
    desk.key(Key::Up);
    assert!(matches!(shown(&desk), Some(Want::About(about)) if about.only == Some(10)));
}

#[test]
fn every_page_fits_every_size() {
    for (w, h) in [(1, 1), (20, 5), (60, 16), (80, 24), (104, 62), (118, 30), (210, 63)] {
        for (key, title) in
            [("i", "loud"), ("a", "While you were away"), ("b", "Battery"), ("g", "Overwatch")]
        {
            let mut desk = Desk::new(w, h);
            desk.key(Key::Down);
            desk.typed(key);
            tell_all(&mut desk, &("loud".into(), None));
            let (from, to) = (WALL - 3600.0, WALL - 1800.0);
            let games = ["Overwatch", "Quake"].map(|name| Session {
                name: name.into(),
                from,
                to,
                played: 1800.0,
                rate: 120.0,
                low: 80.0,
                stutters: 3,
                heat: Some(70.0),
                card: Some(0.8),
                warmth: Some(65.0),
            });
            told(&mut desk, Told::Games(games.to_vec()));
            told(&mut desk, Told::Battery(None, None));
            let hot =
                Event { from, to, peak: to, what: What::Hot(91.0), name: Some("loud".into()) };
            told(&mut desk, Told::Away(vec![hot]));
            let text = desk.text();
            if w >= 80 {
                assert!(text.contains(title), "{key} at {w}x{h}:\n{text}");
            }
        }
    }
}

#[test]
fn what_happened_meanwhile_is_said_to_who_comes_back_and_leads_there() {
    let (mut desk, _folder) = with_a_past(110, 64);
    let (from, to) = (WALL - 560.0, WALL - 500.0);
    let hot = Event { from, to, peak: to, what: What::Hot(91.0), name: Some("old".into()) };
    told(&mut desk, Told::Missed(WALL - 3600.0, vec![hot.clone()]));
    let text = desk.text();
    assert!(text.contains("you were away") && text.contains("91°"), "{text}");
    desk.typed("a");
    told(&mut desk, Told::Away(vec![hot]));
    assert!(desk.text().contains("one thing happened"), "{}", desk.text());
    desk.key(Key::Down);
    desk.key(Key::Enter);
    (0..5).for_each(|_| desk.frame());
    assert!((desk.app.time() - to).abs() < 3.0, "{}", desk.app.time());
    assert_eq!(desk.app.chosen.as_deref(), Some("old"));
    assert!(desk.text().contains("the processor ran hot, 91°"), "{}", desk.text());
}

#[test]
fn a_program_is_paused_held_back_and_gone_to_but_not_what_keeps_the_screen() {
    let mut desk = Desk::new(110, 64);
    desk.key(Key::Down);
    desk.typed("p");
    assert_eq!(*desk.ended.borrow(), [((10, 17), How::Pause), ((11, 18), How::Pause)]);

    desk.typed("l");
    assert!(desk.text().contains("it may have   two threads   one thread"), "{}", desk.text());
    desk.key(Key::Right);
    desk.key(Key::Enter);
    let held = |desk: &Desk| {
        let errands = desk.errands.borrow();
        errands.iter().rev().find_map(|errand| match errand {
            Errand::Hold { name, targets, limit } => Some((name.clone(), targets.len(), *limit)),
            _ => None,
        })
    };
    assert_eq!(held(&desk), Some(("loud".into(), 2, Some(100))));

    desk.typed("w");
    let goes = |errand: &Errand| matches!(errand, Errand::Window(of) if &*of.name == "loud");
    assert!(desk.errands.borrow().iter().any(goes));

    // the terminal it runs in
    desk.app.line = vec![12];
    desk.ended.borrow_mut().clear();
    desk.key(Key::Down);
    desk.typed("p");
    assert!(desk.ended.borrow().is_empty());
    assert!(desk.text().contains("it keeps this screen going"), "{}", desk.text());
}

#[test]
fn a_page_has_the_last_minute_at_once_also_when_it_is_opened_again() {
    let mut desk = Desk::new(160, 64);
    (0..40).for_each(|_| desk.second());
    desk.key(Key::Down);
    let known = |desk: &Desk| {
        let vivid = &desk.app.pages.vivid;
        [&vivid.beats, &vivid.held, &vivid.disk[1], &vivid.links[0]].map(|trail| {
            let points = trail.points(|value| value);
            (points.len(), points.windows(2).all(|pair| pair[1].0 - pair[0].0 <= LOOK + 0.01))
        })
    };
    desk.typed("i");
    assert!(known(&desk).iter().all(|(points, even)| *points >= 40 && *even), "{:?}", known(&desk));
    desk.typed("i");
    (0..20).for_each(|_| desk.second());
    desk.typed("i");
    assert!(known(&desk).iter().all(|(points, even)| *points >= 60 && *even), "{:?}", known(&desk));

    // and so has one of its processes
    desk.app.update(&mut desk.ui, Msg::Page(crate::app::page::Act::Process("loud".into(), 11)));
    assert!(desk.app.pages.vivid.held.points(|held| held).len() >= 60);
}

#[test]
fn the_battery_says_what_each_part_takes_and_how_worn_it_is() {
    for (w, h) in [(205, 63), (110, 90)] {
        let mut desk = Desk::new(w, h);
        desk.typed("b");
        let spent = Spent {
            from: WALL - 600.0,
            to: WALL,
            now: true,
            full: [90, 88],
            watts: 50.0,
            calm: 30.0,
            all: 8.0,
            rest: 5.0,
            loads: vec![("loud".into(), 2.5), ("calm".into(), 0.5)],
            trail: (0..10).map(|n| (WALL - 600.0 + f64::from(n) * 60.0, [50.0, 89.0])).collect(),
        };
        let cell = Cell { whole: 76.0, new: Some(80.0), cycles: Some(68) };
        told(&mut desk, Told::Battery(Some(spent), Some(cell)));
        let text = desk.text();
        for words in [
            "right now",
            "of 14.0 W",
            "the screen and the rest",
            "at its calmest",
            "95% of when it was new",
            "68 times so far",
            "takes",
            "88%",
            "loud",
        ] {
            assert!(text.contains(words), "no {words} at {w}x{h}:\n{text}");
        }
    }
}

#[test]
fn a_page_shows_the_minute_before_the_moment_one_goes_to_and_slides_there() {
    let (mut desk, _folder) = with_a_past(205, 63);
    desk.app.update(&mut desk.ui, Msg::Page(Act::Choose("old".into())));
    desk.typed("i");
    tell_all(&mut desk, &("old".into(), None));
    // the day on the page is gone along as the strip is
    let page = desk.ui.rect(desk.app.parts.page);
    let row = (page.y..page.bottom()).find(|y| desk.ui.screen().row_text(*y).contains("usually"));
    let (y, x) = (row.unwrap() + 3, |part: f32| page.x + (page.w as f32 * part) as i32);
    desk.mouse(MouseKind::Press, x(0.7), y);
    let first = desk.app.time();
    assert!(desk.app.then().is_some_and(|then| then.held));
    let behind = desk.app.pages.until.seen() - first;
    assert!((5.0..80.0).contains(&behind), "it is on its way: {behind}");
    (0..20).for_each(|_| desk.frame());
    assert!((desk.app.pages.until.seen() - first).abs() < 0.01);
    desk.mouse(MouseKind::Motion, x(0.6), y);
    assert!(desk.app.time() < first && desk.app.pages.until.is_moving());
    desk.mouse(MouseKind::Release, x(0.6), y);
    assert!(!desk.app.then().unwrap().held);

    desk.app.go_to(WALL - 400.0, Rather::Nearest);
    (0..30).for_each(|_| desk.frame());
    assert_eq!(desk.app.pages.shown(), Some(crate::app::page::Kind::About), "the page stays");
    let text = desk.text();
    for words in
        ["as it was today at", "+65", "50.0% of it all", "300 MB", "only the system may know"]
    {
        assert!(text.contains(words), "no {words}:\n{text}");
    }
    assert!(text.contains("↓ 20 KB/s") && text.contains("not recorded"), "{text}");
    for words in ["woken", "horn", "files open"] {
        assert!(!text.contains(words), "{words} is of now:\n{text}");
    }
    let vivid = &desk.app.pages.vivid;
    let points = vivid.beats.points(|beats| beats);
    assert!((13..=18).contains(&points.len()) && vivid.beats.at(WALL - 410.0).is_some());

    // and now is there at once
    assert!(desk.app.to_now());
    (0..20).for_each(|_| desk.frame());
    let vivid = &desk.app.pages.vivid;
    let until = desk.app.seen() - LOOK;
    assert!((desk.app.pages.until.seen() - until).abs() < 0.01);
    assert!(vivid.beats.at(WALL - 410.0).is_none());
}

#[test]
fn what_is_pointed_at_in_one_curve_is_marked_in_all_of_the_same_minute() {
    let mut desk = Desk::new(205, 63);
    (0..40).for_each(|_| desk.second());
    desk.key(Key::Down);
    desk.typed("i");
    tell_all(&mut desk, &("loud".into(), None));
    let page = desk.ui.rect(desk.app.parts.page);
    let row = |desk: &Desk| {
        let rows = (page.y..page.bottom()).map(|y| desk.ui.screen().row_text(y));
        rows.filter(|row| row.contains("processor ") || row.contains("network "))
            .collect::<String>()
    };
    let y = (page.y..page.bottom())
        .find(|y| desk.ui.screen().row_text(*y).contains("disk  r"))
        .unwrap();
    for part in [0.2, 0.5, 0.9] {
        let x = page.x + (page.w as f32 * part) as i32;
        desk.mouse(MouseKind::Motion, x, y + 4);
        (0..3).for_each(|_| desk.frame());
        let told = row(&desk);
        assert!(told.matches(" s ago").count() >= 3, "{part}: {told}");
    }
}

#[test]
fn the_last_minute_is_whole_as_soon_as_the_record_is_read() {
    let mut desk = Desk::new(160, 64);
    desk.key(Key::Down);
    let long = |desk: &Desk| {
        let load = desk.app.body.loads.iter().find(|load| &*load.name == "loud").unwrap();
        (load.trend.len(), desk.app.body.past("loud", None).unwrap().len())
    };
    let before = long(&desk);
    let folder = Folder::new("remembers");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    let held = Held { ram: 300 << 20, swapped: 0 };
    let loud =
        || Kept { name: "loud".into(), share: 0.1, held, count: 2, parts: vec![], traffic: None };
    let reading = |desk: &Desk| Reading::new(folder.0.clone(), desk.app.record.clone());
    let mut write = |from: i32, to: i32| {
        for n in from..to {
            let at = WALL - 120.0 + f64::from(n) * 5.0;
            recorder.write(&Frame { at, loads: vec![loud()], ..Frame::default() }).unwrap();
        }
    };
    // the older part of it says nothing of the last minute
    write(0, 10);
    reading(&desk).look(WALL, |_| {}).unwrap();
    desk.second();
    assert_eq!(long(&desk), (before.0 + 1, before.1 + 1));
    write(10, 25);
    reading(&desk).look(WALL, |_| {}).unwrap();
    desk.second();
    assert_eq!(long(&desk), (TREND, TREND));
    desk.typed("i");
    let beats = desk.app.pages.vivid.beats.at(WALL - 20.0);
    assert!(beats.is_some_and(|beats| (beats - 13.0).abs() < 0.1), "{beats:?}");
}
