use std::time::Duration;

use super::*;
use crate::flows::Moved;
use crate::read::vitals::{self, Vitals};
use crate::read::{Ticks, Waits};
use crate::record::{Frame, Kept, Tape};

fn proc(pid: i32, name: &str, ticks: u64, ram: u64) -> Proc {
    let (name, held) = (name.into(), Held { ram, swapped: 0 });
    Proc {
        pid,
        parent: 1,
        started: 1,
        name,
        mine: true,
        ticks,
        held,
        threads: 1,
        ..Proc::default()
    }
}

/// Second `second` of a machine of 100 ticks a second, `busy` of them in use so far.
fn sample(second: u64, busy: u64, procs: Vec<Proc>) -> Sample {
    let all = Ticks { busy, total: second * 100 };
    let memory = Memory { total: 1000, available: 400, free: 100, ..Memory::default() };
    let (at, wall) = (Duration::from_secs(second), second as f64);
    let vitals = Vitals::default();
    let (waits, games) = (Waits::default(), Vec::new());
    Sample { at, wall, all, threads: vec![all], memory, waits, vitals, games, procs }
}

fn names(body: &Body) -> Vec<&str> {
    body.loads.iter().map(|load| &*load.name).collect()
}

#[test]
fn the_beats_of_the_programs_sum_up_to_the_rate() {
    let mut body = Body::default();
    // busy goes up and down, and 5 ticks a second are nobody's
    let (mut busy, mut one, mut two) = (0, 0, 0);
    for second in 1..40 {
        one += second * 7 % 40;
        two += second * 3 % 30;
        busy += second * 7 % 40 + second * 3 % 30 + 5;
        let procs = vec![proc(10, "one", one, 5), proc(11, "two", two, 5), proc(12, "idle", 0, 1)];
        body.take(sample(second, busy, procs));
        let sum: f32 = body.loads.iter().map(Load::beats).sum();
        assert!((REST + sum - body.rate()).abs() < 0.51, "{sum} of {}", body.rate());
    }
    assert!(names(&body).contains(&UNKNOWN));
}

#[test]
fn nothing_to_do_is_rest_and_every_thread_busy_is_the_most() {
    let mut body = Body::default();
    body.take(sample(1, 0, Vec::new()));
    body.take(sample(2, 0, Vec::new()));
    assert_eq!((body.rate(), body.zone()), (REST, Zone::Resting));
    (3..30).for_each(|second| body.take(sample(second, (second - 2) * 100, Vec::new())));
    assert!((body.rate() - MOST).abs() < 0.1);
    assert_eq!(body.zone(), Zone::AllOut);
}

#[test]
fn the_first_figures_are_there_at_once_and_a_new_process_counts_from_its_start() {
    let mut body = Body::default();
    body.take(sample(1, 5000, vec![proc(10, "old", 5000, 5)]));
    assert_eq!(body.rate(), REST, "time from before we looked is not now");
    body.take(sample(2, 5050, vec![proc(10, "old", 5000, 5), proc(11, "new", 50, 5)]));
    assert_eq!(body.rate(), rate(0.5));
    assert_eq!(names(&body), ["new", "old"]);
    assert_eq!(body.causes(3, 1.0), [Cause { name: "new".into(), beats: 65.0 }]);
}

#[test]
fn processes_of_a_name_are_one_program_and_the_kernels_threads_too() {
    let mut body = Body::default();
    let kernel = |pid| Proc { parent: 2, ..proc(pid, &format!("kworker/{pid}"), 0, 0) };
    let procs = vec![proc(10, "web", 0, 5), proc(11, "web", 0, 7), kernel(20), kernel(21)];
    body.take(sample(1, 0, procs));
    assert_eq!(names(&body), ["web", KERNEL]);
    assert_eq!((body.loads[0].held.ram, body.loads[0].parts.len()), (12, 2));
    assert!(body.loads[0].is_program() && !body.loads[1].is_program());
}

#[test]
fn a_row_moves_only_when_it_clearly_passes_another() {
    let mut body = Body::default();
    let at = |second, a, b| sample(second, a + b, vec![proc(1, "a", a, 5), proc(3, "b", b, 5)]);
    body.take(at(1, 0, 0));
    body.take(at(2, 20, 10));
    assert_eq!(names(&body), ["a", "b"]);
    let (mut a, mut b) = (20, 10);
    for second in 3..20 {
        (a, b) = (a + 20, b + 21);
        body.take(at(second, a, b));
    }
    assert_eq!(names(&body), ["a", "b"], "21 to 20 is a draw");
    for second in 20..40 {
        (a, b) = (a + 20, b + 30);
        body.take(at(second, a, b));
    }
    assert_eq!(names(&body), ["b", "a"]);
    body.set_order(Order::Name);
    assert_eq!(names(&body), ["a", "b"]);
}

#[test]
fn a_jump_is_told_once() {
    let mut body = Body::default();
    let at = |second, ticks| sample(second, ticks, vec![proc(1, "a", ticks, 5)]);
    body.take(at(1, 0));
    body.take(at(2, 1));
    assert!(!body.loads[0].jumped);
    body.take(at(3, 60));
    assert!(body.loads[0].jumped);
    (4..12).for_each(|second| body.take(at(second, 60 + (second - 3) * 59)));
    assert!(!body.loads[0].jumped);
}

#[test]
fn waiting_makes_the_beat_uneven_and_says_what_for() {
    let mut body = Body::default();
    let waits = |disk| Waits { cpu: 0, memory: 0, disk };
    body.take(Sample { waits: waits(0), ..sample(1, 0, Vec::new()) });
    body.take(Sample { waits: waits(250_000), ..sample(2, 0, Vec::new()) });
    assert_eq!(body.waiting.worst(), (0.25, "the disk"));
    assert_eq!(body.drive().uneven, 0.5);
}

#[test]
fn history_is_kept_for_ten_minutes_and_a_clock_that_stands_still_is_no_moment() {
    let mut body = Body::default();
    (1..=700).for_each(|second| body.take(sample(second, second * 10, Vec::new())));
    assert_eq!(body.history.len(), HISTORY);
    let last = body.history.back().cloned();
    body.take(sample(700, 7000, Vec::new()));
    assert_eq!(body.history.back().cloned(), last);
}

#[test]
fn flows_are_told_a_second_and_come_to_rest() {
    let mut body = Body::default();
    let mut take = |second: u64, kib: u64| {
        let network = Flow { into: kib << 10, out: 7 };
        let vitals = Vitals { network, disk: network, ..Vitals::default() };
        body.take(Sample { vitals, ..sample(second, 0, Vec::new()) });
        body.signs.network.now
    };
    take(1, 5000);
    assert_eq!(take(2, 6000), Pace { into: 1_024_000.0, out: 0.0 }, "not what was before us");
    // two seconds went by, at the same pace
    assert_eq!(take(4, 8000), Pace { into: 1_024_000.0, out: 0.0 });
    let slower = take(5, 8000).into;
    assert!(slower > 0.0 && slower < 1_024_000.0, "{slower}");
    // the card is gone, and what it had counted with it
    assert!(take(6, 0).into < slower);
    (7..30).for_each(|second| _ = take(second, 0));
    assert_eq!(body.signs.network.now, Pace::default());
    assert_eq!(
        (body.signs.network.trend.len(), body.signs.disk.trend.len()),
        (27, 27),
        "the first look has nothing to follow from"
    );
}

#[test]
fn a_card_keeps_its_past_while_it_sleeps() {
    let mut body = Body::default();
    let awake = |busy| Some(Doing { busy: Some(busy), ..Doing::default() });
    let mut take = |second: u64, all: &[(&'static str, Option<Doing>)]| {
        let cards = all.iter().map(|&(maker, doing)| vitals::Card { maker, doing }).collect();
        let vitals = Vitals { cards, heat: Some(52_500), ..Vitals::default() };
        body.take(Sample { vitals, ..sample(second, 0, Vec::new()) });
    };
    take(1, &[]);
    take(2, &[("AMD", awake(10)), ("NVIDIA", awake(50))]);
    take(3, &[("AMD", awake(20)), ("NVIDIA", None)]);
    take(4, &[("NVIDIA", awake(30))]);
    let [card] = &body.signs.cards[..] else { panic!("{:?}", body.signs.cards) };
    assert_eq!((card.maker, card.sign.now), ("NVIDIA", awake(30)));
    assert_eq!(card.sign.trend, [0.5, 0.0, 0.3]);
    assert_eq!(body.signs.heat, Some(52.5));
}

#[test]
fn a_stutter_is_noted_where_it_was_and_only_once() {
    use crate::game::{Frame, Game};
    let mut body = Body::default();
    let waits = (1..900).map(|n| if n == 450 { 0.1 } else { 0.01 });
    let mut at = 0.0;
    let frames: Vec<(f64, Frame)> = waits
        .map(|wait| {
            at += f64::from(wait);
            (at * 1e6, Frame { at, wait: Some(wait), drawn: 1 })
        })
        .collect();
    for second in 1..8 {
        let frames = frames.iter().copied().filter(|(_, f)| f.at <= second as f64).collect();
        let games = vec![Game { name: "Quake".into(), refresh: 60.0, frames }];
        body.take(Sample { games, ..sample(second, second * 50, Vec::new()) });
    }
    let told: Vec<(f64, f32)> = body.history.iter().map(|m| (m.at, m.games[0].1)).collect();
    let late: Vec<_> = told.iter().filter(|(_, stutter)| *stutter > 0.0).collect();
    assert_eq!(late, [&(5.0, 0.1)], "{told:?}");
}

#[test]
fn the_last_minute_of_each_program_and_process_is_known() {
    let mut body = Body::default();
    for second in 1..200 {
        let moved = |into: u64, written: Option<u64>| Moved {
            disk: written.map(|out| Flow { into: 0, out }),
            links: Flow { into, out: second * 10 },
        };
        let web = |pid: i32, into: u64, disk: bool| Proc {
            moved: Some(moved(second * into, disk.then_some(second * 500))),
            ..proc(pid, "web", second * 10, 5)
        };
        let all = vec![web(10, 1000, true), web(11, 200, false), proc(12, "calm", 0, 1)];
        body.take(sample(second, second * 20, all));
    }
    let web = body.past("web", None).unwrap();
    assert_eq!(web.len(), TREND, "and no more than that");
    let did = web.back().unwrap();
    let moves = did.traffic.unwrap();
    assert_eq!((did.held, moves.links), (10.0, Pace { into: 1200.0, out: 20.0 }));
    assert_eq!(moves.disk, Some(Pace { into: 0.0, out: 500.0 }));
    let one = body.past("web", Some(11)).unwrap();
    let last = one.back().unwrap();
    let moves = last.traffic.unwrap();
    assert_eq!((one.len(), moves.links.into), (TREND, 200.0));
    assert!((last.beats * 2.0 - did.beats).abs() < 0.01);
    assert_eq!(moves.disk, None, "that only the system knows");
    assert_eq!(body.past("calm", None).unwrap().back().unwrap().traffic, None, "nobody looked");
    assert!(body.past("gone", None).is_none());

    // one that ended is forgotten
    body.take(sample(200, 4000, vec![proc(12, "calm", 0, 1)]));
    assert!(body.past("web", None).is_none() && body.own.len() == 1);
}

#[test]
fn what_was_recorded_before_the_first_look_is_the_start_of_the_last_minute() {
    let kept = |name: &str, share: f32| Kept {
        name: name.into(),
        share,
        held: Held { ram: 100, swapped: 0 },
        count: 1,
        parts: vec![share],
        traffic: Some(Traffic { disk: None, links: Pace { into: 50.0, out: 0.0 } }),
    };
    let mut tape = Tape::default();
    for n in 0..8 {
        let at = 960.0 + f64::from(n) * 5.0;
        let loads = vec![kept("web", 0.1)];
        tape.end_with(Frame { at, share: 0.2, loads, ..Frame::default() });
    }
    let mut body = Body::default();
    for second in 1..4 {
        let procs = vec![proc(10, "web", second * 30, 300), proc(11, "new", second * 20, 1)];
        body.take(Sample {
            wall: 1000.0 + second as f64 * LOOK,
            ..sample(second, second * 50, procs)
        });
    }
    let at = 1000.0 + 3.0 * LOOK;
    body.remember(tape, at);
    let web = body.past("web", None).unwrap();
    let all = [web.len(), body.signs.cpu.trend.len(), body.loads[0].trend.len()];
    // back to the first frame, which is 41.5 seconds before the last look
    assert_eq!(all, [84; 3]);
    let first = web[0];
    assert!((first.beats - beats(0.1)).abs() < 0.1 && first.held == 100.0, "{first:?}");
    assert_eq!(first.traffic.unwrap().links.into, 50.0);
    assert!((body.signs.cpu.trend[0] - 0.2).abs() < 1e-3);
    // from the last frame it goes to what was seen first
    let way: Vec<f32> = web.iter().skip(70).map(|did| did.beats).collect();
    assert!(way.windows(2).all(|pair| pair[0] <= pair[1] + 0.01), "{way:?}");
}
