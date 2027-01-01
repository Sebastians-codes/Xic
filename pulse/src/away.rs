//! What happened while nobody looked: the day's frames in, what is worth a word of them out. Pure.
//! What is merely busy is told here as well, as somebody asks for it.

use std::collections::HashMap;
use std::sync::Arc;

use crate::body::{UNKNOWN, Zone, beats, rate};
use crate::read::vitals::Charge;
use crate::record::{Frame, Kept};

/// Degrees that are hot, and the part of the memory that is left when it is nearly full.
const HOT: f32 = 85.0;
const SCARCE: f32 = 0.06;
/// Minutes for which something has to be so, and for which it may pause without an end.
const LONG: u32 = 2;
const PAUSE: f64 = 180.0;
/// Minutes for which a process has had one thread of the processor for itself.
const STUCK: u32 = 10;
/// A program grew by so many bytes, and by such a part of what it was; what it takes as it begins
/// is no growth, for so many seconds.
const MORE: f32 = (1 << 30) as f32;
const LARGER: f32 = 0.5;
const BEGINS: f64 = 600.0;
/// Stutters that are told, and the parts of a hundred a battery has to lose.
const STUTTERS: u32 = 8;
const LOST: u8 = 5;
/// Seconds without a frame that are told: the machine slept, or was off.
const OFF: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// It ran as hot as so many degrees. Named is who heated it.
    Hot(f32),
    /// It beat as fast as that. Named is who raised it.
    Busy(f32),
    /// No more than so many bytes were left. Named is who held most.
    Full(u64),
    /// One process kept a whole thread busy.
    Stuck,
    /// It took so many bytes more.
    Grew(f32),
    /// A game did so many times.
    Stuttered(u32),
    /// The battery went from so full to so full.
    Drained(u8, u8),
    /// Nobody recorded: it slept, or was off.
    Off,
}

impl What {
    /// Which one of several is told first.
    pub fn rank(self) -> u8 {
        match self {
            Self::Full(_) => 0,
            Self::Hot(_) => 1,
            Self::Stuck => 2,
            Self::Stuttered(_) => 3,
            Self::Grew(_) => 4,
            Self::Busy(_) => 5,
            Self::Drained(..) | Self::Off => 6,
        }
    }

    /// Whether it is something to look after, and not only what the machine did.
    pub fn is_trouble(self) -> bool {
        !matches!(self, Self::Busy(_) | Self::Drained(..) | Self::Off)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub from: f64,
    pub to: f64,
    /// When it was at its worst: the moment to go to.
    pub peak: f64,
    pub what: What,
    /// The program it is about; of the battery and of a pause there is none.
    pub name: Option<Arc<str>>,
}

/// Something that is so for some minutes.
#[derive(Debug)]
struct Spell {
    from: f64,
    to: f64,
    minutes: u32,
    /// How bad it was, and when that was.
    worst: (f32, f64),
    by: HashMap<Arc<str>, f32>,
}

#[derive(Debug, Default)]
struct Minute {
    at: f64,
    frames: u32,
    heat: f32,
    rate: f32,
    left: (u64, f32),
    programs: HashMap<Arc<str>, Program>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Program {
    beats: f32,
    held: f32,
    stuck: u32,
}

/// What a program held since it is known.
#[derive(Debug)]
struct Growth {
    began: f64,
    last: f64,
    /// The least, and the most since: when and how much.
    low: (f64, f32),
    high: (f64, f32),
}

impl Growth {
    fn event(&self, name: &Arc<str>) -> Option<Event> {
        let more = self.high.1 - self.low.1;
        let grew = more >= MORE && more >= self.low.1 * LARGER;
        let (from, to) = (self.low.0, self.high.0);
        let name = Some(name.clone());
        grew.then_some(Event { from, to, peak: to, what: What::Grew(more), name })
    }
}

/// Follows the record, and knows what happened in it.
#[derive(Debug, Default)]
pub struct Events {
    done: Vec<Event>,
    minute: Minute,
    last: f64,
    hot: Option<Spell>,
    busy: Option<Spell>,
    full: Option<Spell>,
    stuck: HashMap<Arc<str>, Spell>,
    grown: HashMap<Arc<str>, Growth>,
    games: HashMap<Arc<str>, Spell>,
    /// Since when it runs on the battery, until when, and how full that was.
    drained: Option<([f64; 2], [u8; 2])>,
}

/// Goes on with a spell, or ends it: then it is answered.
fn follow(spell: &mut Option<Spell>, now: Option<f32>, at: f64) -> Option<Spell> {
    let Some(bad) = now else {
        return spell.take_if(|spell| at - spell.to > PAUSE);
    };
    let first = || Spell { from: at, to: at, minutes: 0, worst: (bad, at), by: HashMap::new() };
    let spell = spell.get_or_insert_with(first);
    (spell.to, spell.minutes) = (at, spell.minutes + 1);
    if bad > spell.worst.0 {
        spell.worst = (bad, at);
    }
    None
}

impl Spell {
    /// Who had the largest part in it.
    fn culprit(&self) -> Option<Arc<str>> {
        let most = self.by.iter().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)));
        most.map(|(name, _)| name.clone())
    }

    fn event(&self, least: u32, what: impl Fn(f32) -> What) -> Option<Event> {
        (self.minutes >= least).then(|| Event {
            from: self.from,
            to: self.to + 60.0,
            peak: self.worst.1 + 30.0,
            what: what(self.worst.0),
            name: self.culprit(),
        })
    }
}

fn full(left: f32) -> What {
    // the less is left the worse it is
    What::Full((-left) as u64)
}

impl Events {
    pub fn take(&mut self, frame: &Frame) {
        let minute = (frame.at / 60.0).floor() * 60.0;
        if self.minute.frames > 0 && self.minute.at != minute {
            self.close();
        }
        if self.last > 0.0 && frame.at - self.last > OFF {
            let (from, to) = (self.last, frame.at);
            self.end(f64::INFINITY);
            self.done.push(Event { from, to, peak: from, what: What::Off, name: None });
        }
        self.last = frame.at;
        let now = &mut self.minute;
        now.at = minute;
        now.frames += 1;
        now.heat += frame.heat.unwrap_or(0.0);
        now.rate += rate(frame.share);
        now.left = (frame.memory.available, 1.0 - frame.memory.part());
        let thread = 1.0 / frame.threads.len().max(1) as f32;
        let busy = |load: &Kept| {
            // as the diagnosis has it: one thread, nearly all of it, and no second one
            let share = load.parts.first().copied().unwrap_or(0.0) / thread;
            thread < 0.5 && (0.93..1.07).contains(&share)
        };
        for load in frame.loads.iter().filter(|load| &*load.name != UNKNOWN) {
            let program = now.programs.entry(load.name.clone()).or_default();
            program.beats += beats(load.share);
            program.held = load.held.all() as f32;
            program.stuck += u32::from(busy(load));
        }
        for game in frame.games.iter().filter(|game| game.stutters > 0) {
            let first = Spell {
                from: frame.at,
                to: 0.0,
                minutes: 0,
                worst: (0.0, 0.0),
                by: HashMap::new(),
            };
            let spell = self.games.entry(game.name.clone()).or_insert(first);
            (spell.to, spell.minutes) = (frame.at, spell.minutes + game.stutters);
            if game.stutter() > spell.worst.0 {
                spell.worst = (game.stutter(), frame.at);
            }
        }
        if let Some(battery) = frame.battery {
            match &mut self.drained {
                Some((time, full)) if battery.charge == Charge::Draining => {
                    (time[1], full[1]) = (frame.at, battery.full);
                }
                None if battery.charge == Charge::Draining => {
                    self.drained = Some(([frame.at; 2], [battery.full; 2]));
                }
                _ => self.done.extend(self.drained.take().and_then(drained)),
            }
        }
    }

    /// Takes in the minute that is over.
    fn close(&mut self) {
        let Minute { at, frames, heat, rate, left, programs } = std::mem::take(&mut self.minute);
        let (heat, rate) = (heat / frames as f32, rate / frames as f32);
        let scarce = left.0 > 0 && left.1 < SCARCE;
        let hot = follow(&mut self.hot, (heat >= HOT).then_some(heat), at);
        self.done.extend(hot.and_then(|spell| spell.event(LONG, What::Hot)));
        let hard = rate >= Zone::Hard.from();
        let busy = follow(&mut self.busy, hard.then_some(rate), at);
        self.done.extend(busy.and_then(|spell| spell.event(LONG, What::Busy)));
        let filled = follow(&mut self.full, scarce.then_some(-(left.0 as f32)), at);
        self.done.extend(filled.and_then(|spell| spell.event(1, full)));
        for (name, program) in programs {
            let spells = [(&mut self.hot, program.beats), (&mut self.busy, program.beats)];
            for (spell, part) in spells.into_iter().chain([(&mut self.full, program.held)]) {
                if let Some(spell) = spell.as_mut().filter(|spell| spell.to == at) {
                    *spell.by.entry(name.clone()).or_default() += part;
                }
            }
            if program.stuck == frames {
                let first =
                    Spell { from: at, to: at, minutes: 0, worst: (0.0, at), by: HashMap::new() };
                let spell = self.stuck.entry(name.clone()).or_insert(first);
                (spell.to, spell.minutes) = (at, spell.minutes + 1);
                spell.by.insert(name.clone(), 1.0);
            }
            let now = (at, program.held);
            let first = Growth { began: at, last: at, low: now, high: now };
            let growth = self.grown.entry(name.clone()).or_insert(first);
            growth.last = at;
            if at - growth.began < BEGINS || now.1 < growth.low.1 {
                (growth.low, growth.high) = (now, now);
            } else if now.1 > growth.high.1 {
                growth.high = now;
            } else if now.1 < (growth.low.1 + growth.high.1) / 2.0 {
                // it gave most of it back: that was it
                self.done.extend(growth.event(&name));
                (growth.low, growth.high) = (now, now);
            }
        }
        self.end(at);
    }

    /// Ends what is over by then.
    fn end(&mut self, at: f64) {
        for (spell, least, what) in [
            (&mut self.hot, LONG, What::Hot as fn(f32) -> What),
            (&mut self.busy, LONG, What::Busy),
            (&mut self.full, 1, full),
        ] {
            let over = spell.take_if(|spell| at - spell.to > PAUSE);
            self.done.extend(over.and_then(|spell| spell.event(least, what)));
        }
        for (_, spell) in self.stuck.extract_if(|_, spell| at - spell.to >= 60.0) {
            self.done.extend(spell.event(STUCK, |_| What::Stuck));
        }
        for (name, growth) in self.grown.extract_if(|_, growth| at - growth.last > PAUSE) {
            self.done.extend(growth.event(&name));
        }
        for (name, spell) in self.games.extract_if(|_, spell| at - spell.to > OFF) {
            self.done.extend(stuttered(&name, &spell));
        }
        if at == f64::INFINITY {
            self.done.extend(self.drained.take().and_then(drained));
        }
    }

    /// All of it, the newest first. What still goes on is among it.
    pub fn all(&self) -> Vec<Event> {
        let mut all = self.done.clone();
        let goes_on = |spell: &Option<Spell>, least: u32, what: fn(f32) -> What| {
            spell.as_ref().and_then(|spell| spell.event(least, what))
        };
        all.extend(goes_on(&self.hot, LONG, What::Hot));
        all.extend(goes_on(&self.busy, LONG, What::Busy));
        all.extend(goes_on(&self.full, 1, full));
        all.extend(self.stuck.values().filter_map(|spell| spell.event(STUCK, |_| What::Stuck)));
        all.extend(self.grown.iter().filter_map(|(name, growth)| growth.event(name)));
        all.extend(self.games.iter().filter_map(|(name, spell)| stuttered(name, spell)));
        all.extend(self.drained.and_then(drained));
        all.sort_by(|a, b| b.to.total_cmp(&a.to).then(b.from.total_cmp(&a.from)));
        all
    }
}

fn drained((time, full): ([f64; 2], [u8; 2])) -> Option<Event> {
    let [from, to] = time;
    let what = What::Drained(full[0], full[1]);
    let much = full[0].saturating_sub(full[1]) >= LOST;
    much.then_some(Event { from, to, peak: from, what, name: None })
}

fn stuttered(name: &Arc<str>, spell: &Spell) -> Option<Event> {
    (spell.minutes >= STUTTERS).then(|| Event {
        from: spell.from,
        to: spell.to,
        peak: spell.worst.1,
        what: What::Stuttered(spell.minutes),
        name: Some(name.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Gait, Spell as Played};
    use crate::read::vitals::Battery;
    use crate::read::{Held, Memory};

    const GB: u64 = 1 << 30;

    fn kept(name: &str, share: f32, held: u64) -> Kept {
        let held = Held { ram: held, swapped: 0 };
        Kept { name: name.into(), share, held, count: 1, parts: vec![share], traffic: None }
    }

    /// A frame of a usual day.
    fn calm(at: f64) -> Frame {
        let memory = Memory { total: 16 * GB, available: 9 * GB, ..Memory::default() };
        let loads = vec![kept("web", 0.02, 2 * GB), kept("edi", 0.01, GB)];
        let threads = vec![0.1; 16];
        Frame { at, share: 0.05, threads, memory, heat: Some(55.0), loads, ..Frame::default() }
    }

    /// What is told of so many minutes, each frame of them changed by `change`.
    fn told(minutes: u32, change: impl Fn(u32, &mut Frame)) -> Vec<Event> {
        let mut events = Events::default();
        for n in 0..minutes * 12 {
            let mut frame = calm(6000.0 + f64::from(n) * 5.0);
            change(n / 12, &mut frame);
            events.take(&frame);
        }
        events.all()
    }

    fn named(event: &Event) -> (What, Option<&str>) {
        (event.what, event.name.as_deref())
    }

    #[test]
    fn of_a_usual_day_there_is_nothing_to_tell() {
        assert_eq!(told(600, |_, _| {}), []);
    }

    #[test]
    fn heat_and_work_are_told_with_who_was_to_blame() {
        let events = told(60, |minute, frame| {
            // it pauses for a minute, and that is still one time
            if (20..30).contains(&minute) && minute != 25 {
                (frame.heat, frame.share) = (Some(88.0 + minute as f32 / 10.0), 0.9);
                frame.loads[1].share = 0.8;
            }
        });
        let [a, b] = &events[..] else { panic!("{events:?}") };
        let (hot, busy) = if matches!(a.what, What::Hot(_)) { (a, b) } else { (b, a) };
        assert_eq!((hot.from, hot.to), (7200.0, 7800.0));
        assert_eq!(hot.peak, 7770.0, "the last minute was the hottest");
        assert!(matches!(named(hot), (What::Hot(of), Some("edi")) if (of - 90.9).abs() < 0.01));
        assert!(matches!(named(busy), (What::Busy(of), Some("edi")) if (of - 167.0).abs() < 0.1));
        assert!(hot.what.is_trouble() && !busy.what.is_trouble());
    }

    #[test]
    fn growing_is_told_but_not_beginning() {
        let grows = |minute: u32| GB + u64::from(minute) * GB / 30;
        let events = told(120, |minute, frame| frame.loads[0].held.ram = grows(minute));
        let [event] = &events[..] else { panic!("{events:?}") };
        assert!(matches!(named(event), (What::Grew(more), Some("web")) if more > 3e9), "{event:?}");
        // it takes what it needs in its first minutes, and no more after that
        let events = told(120, |minute, frame| {
            frame.loads[0].held.ram = grows(minute.min(9) * 10);
        });
        assert_eq!(events, []);
    }

    #[test]
    fn a_full_memory_a_stuck_process_and_a_game_are_told() {
        let events = told(90, |minute, frame| {
            if minute == 5 {
                frame.memory.available = GB / 2;
            }
            if (20..40).contains(&minute) {
                frame.loads[1].parts = vec![1.0 / 16.0];
            }
            if (50..55).contains(&minute) {
                let game = Played {
                    name: "Quake".into(),
                    refresh: 60.0,
                    rate: 60.0,
                    low: 50.0,
                    usual: 0.016,
                    gait: Gait::Even,
                    stutters: 1,
                    waits: vec![0.1],
                };
                frame.games.push(game);
            }
        });
        let told: Vec<_> = events.iter().map(named).collect();
        let full = What::Full(GB / 2);
        let wanted =
            [(What::Stuttered(60), Some("Quake")), (What::Stuck, Some("edi")), (full, Some("web"))];
        assert_eq!(told, wanted, "the newest first");
    }

    #[test]
    fn a_night_and_the_battery_are_told() {
        let mut events = Events::default();
        for n in 0..240 {
            let mut frame =
                calm(6000.0 + f64::from(n) * 5.0 + if n < 120 { 0.0 } else { 30_000.0 });
            let full = 90 - (n / 10) as u8;
            let charge = if n < 120 { Charge::Draining } else { Charge::Filling };
            frame.battery = Some(Battery { full, charge, ..Battery::default() });
            events.take(&frame);
        }
        let told: Vec<_> = events.all().iter().map(|event| event.what).collect();
        assert_eq!(told, [What::Off, What::Drained(90, 79)]);
    }
}
