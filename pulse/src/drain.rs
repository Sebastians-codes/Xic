//! What the battery was spent on since the cable was pulled. Pure: frames in.
//!
//! Nobody measures that. What the machine takes at its calmest is for the screen and the rest of
//! it; what it took beyond that at a moment is shared out by how much of the processor each
//! program had then. So the parts sum up to all that was spent, and it is said that it is a guess.

use std::collections::HashMap;
use std::sync::Arc;

use crate::body::UNKNOWN;
use crate::read::vitals::Charge;
use crate::record::{Frame, GAP};

/// Seconds on the cable after which a new account begins.
const PAUSE: f64 = 300.0;
/// The part of the moments that count as the calmest.
const CALM: f32 = 0.1;
/// Shares that are as good as none.
const LEAST: f32 = 2e-4;
/// Seconds that are told as now.
const NOW: f64 = 60.0;

#[derive(Debug)]
struct Look {
    at: f64,
    watts: f32,
    full: u8,
    loads: Vec<(Arc<str>, f32)>,
}

#[derive(Debug, Default)]
pub struct Drain {
    looks: Vec<Look>,
    /// The last frame was one on the battery.
    draining: bool,
    /// The watt hours of a full battery.
    pub whole: Option<f32>,
}

/// All that was spent, and on what.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spent {
    pub from: f64,
    pub to: f64,
    /// It still goes on.
    pub now: bool,
    /// How full it was then and is now.
    pub full: [u8; 2],
    /// In the last minute.
    pub watts: f32,
    /// What it took at its calmest.
    pub calm: f32,
    /// Watt hours: all, and what went to the screen and the rest.
    pub all: f32,
    pub rest: f32,
    /// What went to each program, the most first.
    pub loads: Vec<(Arc<str>, f32)>,
    /// The watts of each minute and how full it was, with when that began.
    pub trail: Vec<(f64, [f32; 2])>,
}

impl Drain {
    pub fn take(&mut self, frame: &Frame) {
        let battery = frame.battery.filter(|battery| battery.charge == Charge::Draining);
        self.draining = battery.is_some();
        let Some(battery) = battery else { return };
        let told = battery.power.map(|power| power as f32 / 1000.0);
        // A recorder from before pulse asked for the watts goes on until the session ends. But how
        // long it was to last says the same.
        let worked_out = || {
            let hours = battery.left.filter(|left| !left.is_zero())?.as_secs_f32() / 3600.0;
            Some(self.whole? * f32::from(battery.full) / 100.0 / hours)
        };
        let Some(watts) = told.or_else(worked_out) else { return };
        if self.looks.last().is_some_and(|last| frame.at - last.at > PAUSE) {
            self.looks.clear();
        }
        let loads = frame.loads.iter().filter(|load| load.share > LEAST && &*load.name != UNKNOWN);
        let loads = loads.map(|load| (load.name.clone(), load.share)).collect();
        self.looks.push(Look { at: frame.at, watts, full: battery.full, loads });
    }

    pub fn spent(&self) -> Option<Spent> {
        let (first, last) = (self.looks.first()?, self.looks.last()?);
        let mut watts: Vec<f32> = self.looks.iter().map(|look| look.watts).collect();
        watts.sort_by(f32::total_cmp);
        let calm = watts[(watts.len() as f32 * CALM) as usize];
        let mut spent = Spent {
            from: first.at,
            to: last.at,
            now: self.draining,
            full: [first.full, last.full],
            calm,
            ..Spent::default()
        };
        let mut loads: HashMap<&Arc<str>, f32> = HashMap::new();
        for pair in self.looks.windows(2) {
            let (look, hours) = (&pair[1], (pair[1].at - pair[0].at).min(GAP) as f32 / 3600.0);
            spent.all += look.watts * hours;
            let over = (look.watts - calm).max(0.0) * hours;
            let shares: f32 = look.loads.iter().map(|(_, share)| share).sum();
            if shares > 0.0 {
                for (name, share) in &look.loads {
                    *loads.entry(name).or_default() += over * share / shares;
                }
            }
        }
        let given: f32 = loads.values().sum();
        spent.rest = (spent.all - given).max(0.0);
        spent.loads = loads.into_iter().map(|(name, hours)| (name.clone(), hours)).collect();
        spent.loads.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let lately = self.looks.iter().rev().take_while(|look| look.at > last.at - NOW);
        let lately: Vec<f32> = lately.map(|look| look.watts).collect();
        spent.watts = lately.iter().sum::<f32>() / lately.len().max(1) as f32;
        let mut trail: Vec<(f64, [f32; 2], f32)> = Vec::new();
        for look in &self.looks {
            let at = (look.at / 60.0).floor() * 60.0;
            match trail.last_mut() {
                Some((of, sum, count)) if *of == at => {
                    *sum = [sum[0] + look.watts, sum[1] + f32::from(look.full)];
                    *count += 1.0;
                }
                _ => trail.push((at, [look.watts, f32::from(look.full)], 1.0)),
            }
        }
        let mean = |(at, sum, count): (f64, [f32; 2], f32)| (at, sum.map(|sum| sum / count));
        spent.trail = trail.into_iter().map(mean).collect();
        Some(spent)
    }
}

impl Spent {
    /// How much longer it would last now without a program, in hours, by what it took so far:
    /// `left` is how long it does.
    pub fn without(&self, spent: f32, left: f32) -> f32 {
        let part = (spent / self.all.max(1e-3)).clamp(0.0, 0.95);
        left * part / (1.0 - part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Held;
    use crate::read::vitals::Battery;
    use crate::record::Kept;

    fn frame(at: f64, watts: f32, shares: &[(&str, f32)]) -> Frame {
        let kept = |&(name, share): &(&str, f32)| Kept {
            name: name.into(),
            share,
            held: Held::default(),
            count: 1,
            parts: vec![share],
            traffic: None,
        };
        let charge = if watts > 0.0 { Charge::Draining } else { Charge::Resting };
        let power = (watts > 0.0).then_some((watts * 1000.0) as u32);
        let battery = Some(Battery { full: 80, charge, left: None, power });
        Frame { at, battery, loads: shares.iter().map(kept).collect(), ..Frame::default() }
    }

    #[test]
    fn what_was_written_without_watts_is_worked_out_by_how_long_it_was_to_last() {
        let mut drain = Drain::default();
        let old = |at: f64| {
            let left = Some(std::time::Duration::from_secs(2 * 3600));
            let battery = Battery { full: 50, charge: Charge::Draining, left, power: None };
            Frame { at, battery: Some(battery), ..Frame::default() }
        };
        drain.take(&old(0.0));
        assert_eq!(drain.spent(), None, "nobody knows how large it is");
        drain.whole = Some(80.0);
        drain.take(&old(5.0));
        assert_eq!(drain.spent().unwrap().watts, 20.0);
    }

    #[test]
    fn what_goes_beyond_the_calmest_is_shared_out_and_sums_up() {
        let mut drain = Drain::default();
        // an hour of 8 W, then one of 20 W in which one program did three times what another did
        for n in 0..1440 {
            let (watts, shares) = if n < 720 {
                (8.0, [("web", 0.01), ("game", 0.0)])
            } else {
                (20.0, [("web", 0.1), ("game", 0.3)])
            };
            drain.take(&frame(f64::from(n) * 5.0, watts, &shares));
        }
        let spent = drain.spent().unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        assert!(near(spent.all, 28.0) && near(spent.rest, 16.0), "{spent:?}");
        let [(first, most), (_, less)] = &spent.loads[..] else { panic!("{:?}", spent.loads) };
        assert!(&**first == "game" && near(*most, 9.0) && near(*less, 3.0), "{most} {less}");
        assert!(near(spent.watts, 20.0) && spent.now && spent.trail.len() == 120);
        // a third of it went to the game: without it, it lasts half as long again
        assert!(near(spent.without(spent.all / 3.0, 2.0), 1.0));
    }

    #[test]
    fn a_new_account_begins_when_the_cable_is_pulled_again() {
        let mut drain = Drain::default();
        assert_eq!(drain.spent(), None);
        drain.take(&frame(0.0, 10.0, &[]));
        drain.take(&frame(5.0, 10.0, &[]));
        // a short while on the cable is none
        drain.take(&frame(10.0, 0.0, &[]));
        assert!(!drain.spent().unwrap().now);
        drain.take(&frame(60.0, 10.0, &[]));
        assert_eq!(drain.spent().unwrap().from, 0.0);
        drain.take(&frame(1000.0, 0.0, &[]));
        drain.take(&frame(2000.0, 10.0, &[]));
        assert_eq!(drain.spent().unwrap().from, 2000.0);
    }
}
