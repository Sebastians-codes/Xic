//! What is not as it should be: found in the record of the last day, minute by minute. Pure:
//! frames in, findings out. It knows one day, so what it calls usual is what that day was like.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::body::{UNKNOWN, beats};
use crate::record::Frame;

/// Minutes that are looked back.
const DAY: u32 = 24 * 60;
/// Memory grows if it did for as many minutes as one of these: the longest that holds is told.
const GROWING: [usize; 4] = [480, 240, 120, 60];
/// In each of so many parts of that time, by so much in all, and by such a part of what it was.
const PARTS: usize = 6;
const MORE: f32 = 200.0;
const LARGER: f32 = 0.3;
/// Beats from which a program is not at rest, and the minutes after which that is told.
const AWAKE: f32 = 2.0;
const RESTLESS: usize = 120;
/// Minutes for which a process has had one thread of the processor for itself.
const STUCK: usize = 10;
/// Beats from which a program is loud, how many times its usual that is, and the minutes one has
/// to know it for.
const LOUD: f32 = 10.0;
const LOUDER: f32 = 3.0;
const KNOWN: usize = 120;
/// Degrees that are a fever, and after how many minutes.
const FEVER: f32 = 90.0;
const HOT: usize = 5;
/// Seconds of a game that are looked back, and the stutters in them that are told.
const PLAYED: f64 = 300.0;
const STUTTERS: u32 = 8;
/// A program goes with the stutters if it has so many beats in the frames that have some, and so
/// many times what it has in the others: the game itself is as busy in all of them.
const WITH: f32 = 5.0;
const ELSE: f32 = 3.0;
/// The part of the memory that is left when it is nearly full.
const SCARCE: f32 = 0.06;
/// Findings that are told at once.
const MOST: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// So many bytes are left. Named is who holds most.
    Full(u64),
    /// So many degrees, for so many minutes. Named is who heats it.
    Fever(f32, usize),
    /// One process has had a whole thread for so many minutes.
    Stuck(usize),
    /// So many beats, where else it was no more than so many.
    Loud(f32, f32),
    /// So many bytes more in so many minutes.
    Grows(u64, usize),
    /// A game did so many times in the last minutes.
    Stutters(u32),
    /// So many beats all the time, for so many minutes.
    Restless(f32, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub name: Arc<str>,
    pub kind: Kind,
    /// Another program it goes with.
    pub with: Option<Arc<str>>,
}

impl Finding {
    fn of(name: Arc<str>, kind: Kind) -> Self {
        Self { name, kind, with: None }
    }
}

/// Some seconds of a game: how often it stuttered, and what the programs did.
#[derive(Debug)]
struct Played {
    at: f64,
    stutters: u32,
    beats: HashMap<Arc<str>, f32>,
}

/// A program over one minute.
#[derive(Clone, Copy, Debug, Default)]
struct Minute {
    /// Which of those that were recorded: two that follow one another are neighbours here, also
    /// if the machine slept in between.
    number: u32,
    beats: f32,
    /// What it held at the end of it, in megabytes.
    held: f32,
    stuck: bool,
}

/// The minute that is not over yet.
#[derive(Debug, Default)]
struct Open {
    /// Which one by the clock.
    minute: u64,
    frames: u32,
    programs: HashMap<Arc<str>, Minute>,
    heat: f32,
    left: (u64, f32),
}

#[derive(Debug, Default)]
pub struct Watch {
    open: Open,
    /// How many are over.
    number: u32,
    programs: HashMap<Arc<str>, VecDeque<Minute>>,
    /// How hot it was in each, as far back as it had a fever.
    fever: Vec<f32>,
    /// The bytes that were left of the memory in the last, and which part of it.
    left: (u64, f32),
    /// The games that are played, and the last minutes of each.
    games: Vec<(Arc<str>, VecDeque<Played>)>,
}

impl Watch {
    /// Takes in the next frame. Answers whether a minute is over, and there may be findings.
    pub fn take(&mut self, frame: &Frame) -> bool {
        self.play(frame);
        let minute = (frame.at / 60.0) as u64;
        let over = self.open.frames > 0 && self.open.minute != minute;
        if over {
            self.close();
        }
        let open = &mut self.open;
        open.minute = minute;
        open.frames += 1;
        open.heat += frame.heat.unwrap_or(0.0);
        let memory = frame.memory;
        open.left = (memory.available, 1.0 - memory.part());
        let thread = 1.0 / frame.threads.len().max(1) as f32;
        for load in frame.loads.iter().filter(|load| &*load.name != UNKNOWN) {
            let first = Minute { stuck: open.frames == 1, ..Minute::default() };
            let minute = open.programs.entry(load.name.clone()).or_insert(first);
            minute.beats += beats(load.share);
            minute.held = load.held.all() as f32 / (1 << 20) as f32;
            // not nearly all of it, as one that has much to do, and no second one
            let busiest = load.parts.first().copied().unwrap_or(0.0) / thread;
            minute.stuck &= thread < 0.5 && (0.93..1.07).contains(&busiest);
        }
        over
    }

    fn play(&mut self, frame: &Frame) {
        let mut known = std::mem::take(&mut self.games);
        for game in &frame.games {
            let found = known.iter().position(|(name, _)| *name == game.name);
            let (name, mut played) = found
                .map_or_else(|| (game.name.clone(), VecDeque::new()), |found| known.remove(found));
            played.retain(|of| of.at > frame.at - PLAYED);
            let loads = frame.loads.iter().filter(|load| &*load.name != UNKNOWN);
            let beats = loads.map(|load| (load.name.clone(), beats(load.share))).collect();
            played.push_back(Played { at: frame.at, stutters: game.stutters, beats });
            self.games.push((name, played));
        }
    }

    fn close(&mut self) {
        let Open { frames, programs, heat, left, .. } = std::mem::take(&mut self.open);
        self.number += 1;
        let frames = frames as f32;
        for (name, minute) in programs {
            let minutes = self.programs.entry(name).or_default();
            let beats = minute.beats / frames;
            minutes.push_back(Minute { number: self.number, beats, ..minute });
        }
        let first = self.number.saturating_sub(DAY);
        self.programs.retain(|_, minutes| {
            while minutes.front().is_some_and(|minute| minute.number <= first) {
                minutes.pop_front();
            }
            !minutes.is_empty()
        });
        let heat = heat / frames;
        if heat >= FEVER {
            self.fever.push(heat)
        } else {
            self.fever.clear()
        }
        self.left = left;
    }

    /// What is wrong now, the worst first, and nothing if all is well.
    pub fn findings(&self) -> Vec<Finding> {
        let mut all = Vec::new();
        let now = |minutes: &VecDeque<Minute>| {
            minutes.back().copied().filter(|minute| minute.number == self.number)
        };
        let most = |of: fn(Minute) -> f32| {
            let running = self.programs.iter().filter_map(|(name, all)| Some((name, now(all)?)));
            running.max_by(|a, b| of(a.1).total_cmp(&of(b.1))).map(|(name, _)| name.clone())
        };
        if self.number > 0
            && self.left.1 < SCARCE
            && let Some(name) = most(|minute| minute.held)
        {
            all.push(Finding::of(name, Kind::Full(self.left.0)));
        }
        if self.fever.len() >= HOT
            && let Some(name) = most(|minute| minute.beats)
        {
            let heat = self.fever.iter().sum::<f32>() / self.fever.len() as f32;
            all.push(Finding::of(name, Kind::Fever(heat, self.fever.len())));
        }
        all.extend(self.games.iter().filter_map(|(name, played)| stutters(name, played)));
        let mut found: Vec<(Kind, &Arc<str>)> = Vec::new();
        for (name, minutes) in &self.programs {
            if now(minutes).is_none() {
                continue;
            }
            // as long as it has been there without a break
            let neighbours = minutes.iter().rev().zip((0..=self.number).rev());
            let whole = neighbours.take_while(|(minute, number)| minute.number == *number).count();
            let whole: Vec<Minute> = minutes.iter().skip(minutes.len() - whole).copied().collect();
            let kind = stuck(&whole).or_else(|| loud(minutes)).or_else(|| grows(&whole, minutes));
            found.extend(kind.or_else(|| restless(&whole)).map(|kind| (kind, name)));
        }
        found.sort_by(|(a, one), (b, other)| {
            let (a, b) = (rank(*a), rank(*b));
            a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(one.cmp(other))
        });
        let mut told: HashSet<Arc<str>> = all.iter().map(|finding| finding.name.clone()).collect();
        for (kind, name) in found {
            if told.insert(name.clone()) {
                all.push(Finding::of(name.clone(), kind));
            }
        }
        all.truncate(MOST);
        all
    }
}

/// Which kind goes before which, and among its own what more of it is.
fn rank(kind: Kind) -> (u8, f32) {
    match kind {
        Kind::Full(_) => (0, 0.0),
        Kind::Fever(heat, _) => (1, heat),
        Kind::Stuck(minutes) => (2, minutes as f32),
        Kind::Loud(beats, _) => (3, beats),
        Kind::Grows(bytes, _) => (4, bytes as f32),
        Kind::Stutters(times) => (5, times as f32),
        Kind::Restless(beats, _) => (6, beats),
    }
}

/// A game that stutters again and again, and the program that is busy whenever it does.
fn stutters(name: &Arc<str>, played: &VecDeque<Played>) -> Option<Finding> {
    let times: u32 = played.iter().map(|of| of.stutters).sum();
    if times < STUTTERS {
        return None;
    }
    let (late, good): (Vec<_>, Vec<_>) = played.iter().partition(|of| of.stutters > 0);
    let mean = |of: &[&Played], name: &Arc<str>| {
        let sum: f32 = of.iter().filter_map(|of| of.beats.get(name)).sum();
        sum / of.len().max(1) as f32
    };
    let names = late.iter().flat_map(|of| of.beats.keys()).collect::<HashSet<_>>().into_iter();
    let busy = names.map(|name| (name, mean(&late, name), mean(&good, name)));
    let busy = busy.filter(|(_, then, other)| *then >= WITH && *then >= other * ELSE);
    // with nothing to compare there is nobody to blame
    let busy = busy.filter(|_| late.len() > 2 && good.len() > 2);
    let with = busy.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(name, ..)| name.clone());
    Some(Finding { name: name.clone(), kind: Kind::Stutters(times), with })
}

fn stuck(minutes: &[Minute]) -> Option<Kind> {
    let long = minutes.iter().rev().take_while(|minute| minute.stuck).count();
    (long >= STUCK).then_some(Kind::Stuck(long))
}

/// Much louder than it was before, but for the last minutes, which may be the same noise.
fn loud(minutes: &VecDeque<Minute>) -> Option<Kind> {
    let before = minutes.len().checked_sub(10).filter(|before| *before >= KNOWN)?;
    let now = minutes.iter().rev().take(2).map(|minute| minute.beats).fold(f32::MAX, f32::min);
    let mut usual: Vec<f32> = minutes.iter().take(before).map(|minute| minute.beats).collect();
    usual.sort_by(f32::total_cmp);
    let most = usual[before * 99 / 100];
    (now >= LOUD && now >= LOUDER * most.max(1.0)).then_some(Kind::Loud(now, most))
}

/// The least it held in each part of the time has to rise from part to part: what it takes for a
/// while and gives back is no growth, and neither is what it takes once. And it has to hold more
/// than it ever did on that day: one that fills up and empties has been there before.
fn grows(minutes: &[Minute], day: &VecDeque<Minute>) -> Option<Kind> {
    GROWING.into_iter().filter(|long| *long <= minutes.len()).find_map(|long| {
        let parts = minutes[minutes.len() - long..].chunks(long / PARTS);
        let least = parts.map(|part| part.iter().map(|m| m.held).fold(f32::MAX, f32::min));
        let least: Vec<f32> = least.collect();
        let (first, last) = (least[0], minutes.last()?.held);
        let more = last - first;
        let steady = least.windows(2).all(|pair| pair[1] - pair[0] >= more * 0.08);
        let much = more >= MORE && more >= first * LARGER;
        let before = day.iter().take(day.len() - long).map(|minute| minute.held);
        let most = before.fold(0.0, f32::max);
        (steady && much && last > most)
            .then_some(Kind::Grows((more * (1 << 20) as f32) as u64, long))
    })
}

/// Never at rest, and evenly so: one that somebody works with is louder and quieter by turns.
fn restless(minutes: &[Minute]) -> Option<Kind> {
    let awake = minutes.iter().rev().map(|minute| minute.beats).take_while(|b| *b >= AWAKE);
    let mut awake: Vec<f32> = awake.collect();
    let long = awake.len();
    awake.sort_by(f32::total_cmp);
    let even = long >= RESTLESS && awake[long / 10] >= awake[long * 9 / 10] * 0.6;
    even.then(|| Kind::Restless(awake[long / 2], long))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Gait, Spell};
    use crate::read::{Held, Memory};
    use crate::record::Kept;

    /// Minutes as `each` makes them: programs with their beats and megabytes, and the degrees.
    fn after(minutes: u32, each: impl Fn(u32) -> (Vec<(&'static str, f32, f32)>, f32)) -> Watch {
        let mut watch = Watch::default();
        for minute in 0..=minutes {
            for part in 0..12 {
                let (programs, heat) = each(minute);
                let kept = |(name, beats, held): (&str, f32, f32)| Kept {
                    name: name.into(),
                    share: beats / 130.0,
                    held: Held { ram: (held * (1 << 20) as f32) as u64, swapped: 0 },
                    count: 1,
                    parts: vec![beats / 130.0],
                    traffic: None,
                };
                let over = watch.take(&Frame {
                    at: f64::from(minute * 60 + part * 5),
                    threads: vec![0.0; 16],
                    heat: Some(heat),
                    memory: Memory { total: 1 << 34, available: 1 << 33, ..Memory::default() },
                    loads: programs.into_iter().map(kept).collect(),
                    ..Frame::default()
                });
                assert_eq!(over, minute > 0 && part == 0);
            }
        }
        watch
    }

    #[test]
    fn a_game_that_stutters_is_told_with_who_is_busy_when_it_does() {
        let after = |frames: u32, each: &dyn Fn(u32) -> (u32, Vec<(&'static str, f32)>)| {
            let mut watch = Watch::default();
            for frame in 0..frames {
                let (stutters, programs) = each(frame);
                let kept = |(name, beats): (&str, f32)| Kept {
                    name: name.into(),
                    share: beats / 130.0,
                    held: Held::default(),
                    count: 1,
                    parts: Vec::new(),
                    traffic: None,
                };
                let game = Spell {
                    name: "Quake".into(),
                    refresh: 165.0,
                    rate: 120.0,
                    low: 60.0,
                    usual: 0.008,
                    gait: Gait::Even,
                    stutters,
                    waits: Vec::new(),
                };
                watch.take(&Frame {
                    at: f64::from(frame * 5),
                    threads: vec![0.0; 16],
                    loads: programs.into_iter().map(kept).collect(),
                    games: vec![game],
                    ..Frame::default()
                });
            }
            watch.findings()
        };
        // a build now and then, in which it stutters; the game and the music go on all the time
        let found = after(40, &|frame| {
            let build = frame % 10 < 3;
            let busy =
                vec![("quake", 40.0), ("music", 6.0), ("rustc", if build { 50.0 } else { 2.0 })];
            (u32::from(build), busy)
        });
        let with = Some("rustc".into());
        assert_eq!(found, [Finding { name: "Quake".into(), kind: Kind::Stutters(12), with }]);
        // all the time: nobody is to blame
        let found = after(40, &|_| (1, vec![("quake", 40.0), ("rustc", 50.0)]));
        assert_eq!(found, [Finding::of("Quake".into(), Kind::Stutters(40))]);
        let now_and_then = after(40, &|frame| (u32::from(frame % 10 == 0), vec![("quake", 40.0)]));
        assert_eq!(now_and_then, []);
    }

    fn told(watch: &Watch) -> Vec<(String, Kind)> {
        watch.findings().into_iter().map(|found| (found.name.to_string(), found.kind)).collect()
    }

    /// Up and down between the two, never the same.
    fn some(minute: u32, from: f32, to: f32) -> f32 {
        from + (to - from) * ((minute * 7919 % 101) as f32 / 100.0)
    }

    #[test]
    fn a_usual_day_has_no_findings() {
        let watch = after(900, |minute| {
            let mut all = vec![("browser", some(minute, 0.5, 9.0), some(minute, 900.0, 1500.0))];
            // once started it holds what it holds
            all.push(("editor", some(minute, 0.0, 1.0), 300.0 + 40.0 * (minute as f32).min(20.0)));
            // a compiler is loud, and always was
            if minute % 30 < 6 {
                all.push(("rustc", 90.0, 2000.0));
            }
            // what grows and gives it back
            all.push(("cache", 0.1, 200.0 + (minute % 90) as f32 * 12.0));
            (all, some(minute, 45.0, 92.0))
        });
        assert_eq!(told(&watch), []);
        assert_eq!(Watch::default().findings(), []);
    }

    #[test]
    fn memory_that_only_grows_is_told_and_since_when() {
        let grown = |minute: u32| vec![("leak", 0.1, 500.0 + minute as f32 * 5.0)];
        let watch = after(130, |minute| (grown(minute), 50.0));
        let [(name, Kind::Grows(more, 120))] = &told(&watch)[..] else { panic!("{watch:?}") };
        assert!(name == "leak" && more.abs_diff(595 << 20) < 1 << 20, "{more}");
        assert_eq!(told(&after(50, |minute| (grown(minute), 50.0))), [], "too early to say");
        // it was ended, and is there again: from then on
        let again = |minute: u32| if minute == 100 { vec![] } else { grown(minute) };
        assert_eq!(told(&after(130, |minute| (again(minute), 50.0))), []);
    }

    #[test]
    fn one_that_never_rests_and_one_that_is_stuck() {
        let watch = after(200, |minute| {
            let thread = if minute >= 180 { 130.0 / 16.0 } else { 0.0 };
            let all = vec![("steady", some(minute, 3.0, 4.0), 50.0), ("stuck", thread, 50.0)];
            (all, 50.0)
        });
        let told = told(&watch);
        assert_eq!(told[0], ("stuck".to_owned(), Kind::Stuck(20)));
        assert!(matches!(told[1], (_, Kind::Restless(3.4..3.6, 200))), "{told:?}");
        assert_eq!(told.len(), 2);
    }

    #[test]
    fn much_louder_than_all_day_and_a_fever_that_somebody_makes() {
        let watch = after(300, |minute| {
            let now = minute >= 293;
            let all = vec![
                ("mail", if now { 40.0 } else { some(minute, 0.0, 5.0) }, 50.0),
                ("other", 1.0, 50.0),
            ];
            (all, if now { 95.0 } else { 50.0 })
        });
        let all = told(&watch);
        assert!(matches!(all[0], (_, Kind::Fever(95.0, 7))) && all[0].0 == "mail", "{all:?}");
        assert_eq!(all.len(), 1, "one is said of each, the worst");
        let quiet = after(300, |minute| {
            (vec![("mail", if minute >= 293 { 40.0 } else { some(minute, 0.0, 5.0) }, 50.0)], 50.0)
        });
        assert!(matches!(told(&quiet)[..], [(_, Kind::Loud(..))]), "{:?}", told(&quiet));
    }
}
