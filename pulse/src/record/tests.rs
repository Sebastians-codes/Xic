use super::*;
use crate::game::Gait;
use crate::read::tests::Folder;
use crate::read::vitals::Charge;

/// A frame that has something of everything, other for each `n`.
fn frame(at: f64, n: u64) -> Frame {
    let mb = 1 << 20;
    let kept = |name: &str, share: f32, parts: &[f32]| Kept {
        name: name.into(),
        share,
        held: Held { ram: n * mb, swapped: 3 * mb },
        count: 9,
        parts: parts.to_vec(),
        traffic: match parts.len() {
            0 => None,
            busy => Some(Traffic {
                disk: (n % 2 == 1).then_some(Pace { into: n as f32 * 1000.0, out: 0.0 }),
                links: Pace { into: 0.0, out: busy as f32 * 300.0 },
            }),
        },
    };
    let doing =
        Doing { busy: Some((n % 100) as u8), heat: Some(46_500), held: None, ..Doing::default() };
    Frame {
        at,
        share: 0.25,
        threads: vec![0.0, 1.0, 0.5],
        waiting: Waiting { cpu: 0.01, memory: 0.0, disk: 1.0 },
        memory: Memory { total: 1 << 34, available: n * mb, ..Memory::default() },
        network: Pace { into: 1_234_567.0, out: 0.0 },
        disk: Pace { into: 0.0, out: 4096.0 },
        heat: Some(61.5),
        cards: vec![("AMD", None), ("NVIDIA", Some(doing))],
        battery: Some(Battery {
            full: 88,
            charge: Charge::Draining,
            left: Some(Duration::from_secs(7500)),
            power: n.is_multiple_of(2).then_some(14_250),
        }),
        loads: vec![
            kept("web", 0.2, &[0.125, 0.075]),
            kept(&format!("own {}", n / 2), 0.05, &[]),
            kept("ö ×", 0.0, &[]),
        ],
        // not always, and its name is none of those the programs have
        games: (0..n % 3 % 2)
            .map(|_| Spell {
                name: "Ö game".into(),
                refresh: 164.5,
                rate: n as f32,
                low: 41.5,
                usual: 0.01,
                gait: Gait::Stutters,
                stutters: n as u32,
                waits: vec![0.01, 0.0, 0.25],
            })
            .collect(),
    }
}

fn read(folder: &Folder, now: f64) -> (Shared, Reading, Vec<Frame>) {
    let record = Shared::default();
    let mut reading = Reading::new(folder.0.clone(), record.clone());
    let mut seen = Vec::new();
    reading.look(now, |frame| seen.push(frame.clone())).unwrap();
    (record, reading, seen)
}

#[test]
fn what_was_written_is_read_again_and_what_comes_later_too() {
    let folder = Folder::new("record");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    // over a full hour, so into two files
    let frames: Vec<Frame> = (0..8).map(|n| frame(7200.0 - 20.0 + n as f64 * 5.0, n)).collect();
    frames[..6].iter().for_each(|frame| recorder.write(frame).unwrap());
    assert_eq!(files(&folder.0).len(), 2);
    let (record, mut reading, seen) = read(&folder, 7300.0);
    assert_eq!(seen, frames[..6]);
    frames[6..].iter().for_each(|frame| recorder.write(frame).unwrap());
    let mut more = Vec::new();
    reading.look(7300.0, |frame| more.push(frame.clone())).unwrap();
    assert_eq!(more, frames[6..]);

    let record = record.read().unwrap();
    for (at, frame) in frames.iter().enumerate() {
        assert_eq!(record.frame(at).as_ref(), Some(frame), "any of them, in any order");
    }
    assert_eq!(record.frame(8), None);
    assert_eq!([0.0, 7180.0, 7181.0, 9000.0].map(|at| record.index(at)), [0, 0, 1, 8]);
    assert_eq!(&*record.moments()[0].causes[0].name, "web");
}

#[test]
fn one_writes_and_the_next_takes_over() {
    let folder = Folder::new("one-writes");
    let first = Recorder::open(&folder.0).unwrap();
    assert!(first.is_some() && Recorder::open(&folder.0).unwrap().is_none());
    drop(first);
    assert!(Recorder::open(&folder.0).unwrap().is_some());
}

#[test]
fn a_file_cut_short_or_of_another_kind_loses_only_what_is_broken() {
    let folder = Folder::new("broken");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    (0..3).for_each(|n| recorder.write(&frame(10.0 + n as f64, n)).unwrap());
    let (_, path) = files(&folder.0).remove(0);
    let whole = fs::read(&path).unwrap();
    for end in 0..whole.len() {
        fs::write(&path, &whole[..end]).unwrap();
        let (_, _, seen) = read(&folder, 100.0);
        assert!(seen.iter().enumerate().all(|(n, seen)| *seen == frame(10.0 + n as f64, n as u64)));
        assert!(seen.len() < 3);
    }
    // any byte may be wrong: that is no panic, and no endless list
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 0xFF;
        fs::write(&path, &bytes).unwrap();
        assert!(read(&folder, 100.0).2.len() <= 3);
    }
    fs::write(&path, "something else entirely").unwrap();
    assert!(read(&folder, 100.0).2.is_empty());
}

#[test]
fn a_day_is_kept_and_no_more() {
    let folder = Folder::new("day");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    let hour = |n: u64| n as f64 * 3600.0 + 10.0;
    (0..20).for_each(|n| recorder.write(&frame(hour(n), n)).unwrap());
    let (record, mut reading, _) = read(&folder, hour(19));
    assert_eq!(record.read().unwrap().moments().len(), 20);
    (20..40).for_each(|n| recorder.write(&frame(hour(n), n)).unwrap());
    assert_eq!(files(&folder.0).len(), 26, "the files of a day, and the one it begins in");
    reading.look(hour(39), |_| {}).unwrap();
    let record = record.read().unwrap();
    assert_eq!(record.moments().first().unwrap().at, hour(16));
    assert_eq!(record.frame(0), Some(frame(hour(16), 16)));
    assert_eq!(record.frame(record.moments().len() - 1), Some(frame(hour(39), 39)));
}

#[test]
fn a_clock_set_back_adds_nothing_until_it_has_caught_up() {
    let folder = Folder::new("clock");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    for at in [100.0, 105.0, 50.0, 103.0, 110.0] {
        recorder.write(&frame(at, 1)).unwrap();
    }
    let times: Vec<f64> = read(&folder, 200.0).2.iter().map(|frame| frame.at).collect();
    assert_eq!(times, [100.0, 105.0, 110.0]);
}

#[test]
fn a_frame_is_all_of_the_time_since_the_one_before() {
    use crate::read::{Proc, Sample, Ticks};
    let folder = Folder::new("average");
    let mut recorder = Recorder::open(&folder.0).unwrap().unwrap();
    // busy for one second of five, between two looks of the recorder
    let busy = [0, 0, 0, 100, 100, 100, 100, 100, 100, 100, 200];
    for (second, ticks) in busy.into_iter().enumerate() {
        let all = Ticks { busy: ticks, total: second as u64 * 100 };
        let (name, held) = ("one".into(), Held::default());
        let proc = Proc {
            pid: 9,
            parent: 1,
            started: 1,
            name,
            mine: true,
            ticks,
            held,
            threads: 1,
            ..Proc::default()
        };
        let (at, wall) = (Duration::from_secs(second as u64), 1000.0 + second as f64);
        let sample = Sample { at, wall, all, procs: vec![proc], ..Sample::default() };
        recorder.take(&sample).unwrap();
    }
    let (_, _, seen) = read(&folder, 2000.0);
    let told: Vec<_> = seen.iter().map(|f| (f.at, f.share, f.loads[0].share)).collect();
    assert_eq!(told, [(1005.0, 0.2, 0.2), (1010.0, 0.2, 0.2)]);
}

#[test]
fn it_lies_with_the_state_of_other_programs() {
    let of = |set: &[(&str, &str)]| {
        let find = |name: &str| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
        folder(find).map(|path| path.display().to_string())
    };
    assert_eq!(of(&[("XDG_STATE_HOME", "/s"), ("HOME", "/h")]).as_deref(), Some("/s/pulse"));
    assert_eq!(of(&[("XDG_STATE_HOME", ""), ("HOME", "/h")]).unwrap(), "/h/.local/state/pulse");
    assert_eq!(of(&[]), None);
}

/// Frames five seconds apart, with a time after the first ten in which nobody recorded.
fn taped() -> Record {
    let mut record = Record::default();
    let segment = record.begin();
    let mut names = Names::default();
    for n in 0..20u64 {
        let at = 1000.0 + n as f64 * 5.0 + if n < 10 { 0.0 } else { 3600.0 };
        let share = if n % 2 == 0 { 0.2 } else { 0.6 };
        let frame = Frame { share, ..frame(at, n) };
        let bytes = bytes::write(&frame, &mut names);
        let (frame, _) = bytes::cut(&bytes).unwrap();
        record.add(segment, frame).unwrap();
    }
    record
}

#[test]
fn between_two_frames_it_was_between_both() {
    let record = taped();
    let tape = record.tape(1000.0, 1045.0);
    let share = |at: f64| tape.frame(at).unwrap().share;
    assert!((share(1005.0) - 0.6).abs() < 1e-3 && (share(1007.5) - 0.4).abs() < 1e-3);
    // one that is in only one of them fades
    let own = |at: f64| {
        let frame = tape.frame(at).unwrap();
        frame.loads.iter().find(|load| &*load.name == "own 0").map_or(0.0, |load| load.share)
    };
    assert!((own(1006.0) - 0.04).abs() < 1e-3 && own(1010.0) == 0.0, "{}", own(1006.0));
    let trend = tape.trend(1010.0, |frame| frame.share);
    assert_eq!(trend.len(), 21, "as far back as there is something");
    assert!((trend[20] - 0.2).abs() < 1e-3 && (trend[10] - 0.6).abs() < 1e-3);
}

#[test]
fn a_time_without_a_record_has_two_ends_and_no_beats() {
    let record = taped();
    let (before, after) = (1045.0, 1050.0 + 3600.0);
    assert_eq!(record.hole(2000.0), Some([before, after]));
    assert_eq!([1020.0, before, after, after + 1.0].map(|at| record.hole(at)), [None; 4]);
    assert!(record.beats(1100.0, 4000.0).iter().all(|b| b.at <= before + 2.0 || b.at >= after));
}

#[test]
fn a_moment_has_the_same_beats_whoever_comes_back_to_it() {
    let record = taped();
    let mut all = record.beats(1000.0, 1045.0);
    // the next ones are after the time in which nobody recorded
    all.retain(|beat| beat.at <= 1045.0);
    // the mean of 76 and 128 a minute, for 45 seconds
    assert!((all.len() as i32 - 78).abs() <= 3, "{}", all.len());
    assert!(all.windows(2).all(|pair| {
        let gap = pair[1].at - pair[0].at;
        gap > 0.0 && (gap - f64::from(pair[0].gap)).abs() < 1e-3
    }));
    assert_eq!(all.last().unwrap().gap, 3.0);
    let some = record.beats(1011.0, 1023.0);
    assert!(some.len() > 10 && some.iter().all(|beat| all.contains(beat)));
}

#[test]
fn a_game_of_the_past_runs_as_it_did_and_only_while_it_was_played() {
    let record = taped();
    let tape = record.tape(1000.0, 1045.0);
    // in every third frame from the second on, each of the five seconds before it
    let game = |at: f64| tape.games(at).first().map(|play| (play.rate, play.gait, play.away));
    assert_eq!(game(1004.0), Some((1.0, Gait::Stutters, false)));
    assert_eq!([game(1006.0), game(1014.0)], [None; 2]);
    assert_eq!(game(1016.0), Some((4.0, Gait::Stutters, false)));
    assert_eq!(game(1045.0 + 60.0), None);
    let late: Vec<f64> = tape.games(1020.0)[0].stutters(0.0).map(|(at, _)| at).collect();
    assert!(late.len() == 1 && (1019.0..1020.0).contains(&late[0]), "{late:?}");
    let stuttered = |moment: &&Moment| moment.games.iter().any(|(_, wait)| *wait == 0.25);
    let marked = record.moments().iter().filter(stuttered).count();
    assert_eq!(marked, 7);
}
