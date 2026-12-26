//! The size and rate the user chose for each monitor, and those it offers.
//! The backend sets them: it is told what is wanted and says what came of it.

use layout::Size;

use super::screens::{self, each, shown};
use super::{Desktop, Monitors};
use crate::modes::{MOST_SIDE, Mode, Wish};
use crate::server::{ModesInfo, Snapshot};

/// Rates a setting may name, in Hz.
const RATES: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;

/// What the monitors offer, by their backend's numbers.
#[derive(Debug, Default)]
pub(super) struct Offers {
    all: Vec<(u32, Vec<Mode>)>,
    /// The user wants something else, and the backend was not told yet.
    news: bool,
}

/// NAME@WIDTHxHEIGHT:HZ, or without a rate for the fastest.
pub fn read_modes(value: &str) -> Option<Vec<Wish>> {
    each(value, |name, what| {
        let (size, rate) = match what.split_once(':') {
            Some((size, rate)) => (size, Some(rate)),
            None => (what, None),
        };
        let (w, h) = size.split_once('x')?;
        let side = |v: &str| {
            let v: i32 = v.trim().parse().ok()?;
            (1..=MOST_SIDE).contains(&v).then_some(v)
        };
        let refresh = match rate {
            Some(rate) => {
                let hertz: f64 = rate.trim().parse().ok()?;
                Some(
                    RATES
                        .contains(&hertz)
                        .then_some((hertz * 1000.0).round() as u32)?,
                )
            }
            None => None,
        };
        Some(Wish {
            name: name.to_owned(),
            size: Size {
                w: side(w)?,
                h: side(h)?,
            },
            refresh,
        })
    })
}

pub fn show_modes(all: &[Wish]) -> String {
    shown(all.iter().map(|wish| {
        let Size { w, h } = wish.size;
        let rate = wish
            .refresh
            .map(|mhz| format!(":{}", f64::from(mhz) / 1000.0));
        format!("{}@{w}x{h}{}", wish.name, rate.unwrap_or_default())
    }))
}

impl Monitors {
    fn offered(&self, number: u32) -> &[Mode] {
        let found = self.offers.all.iter().find(|(n, _)| *n == number);
        found.map_or(&[], |(_, modes)| modes)
    }

    /// How large monitor `number` is while the user chose nothing for it; as
    /// it is now if it does not say what it offers.
    pub(super) fn usual_size(&self, number: u32) -> Option<Size> {
        let usual = self.offered(number).iter().find(|m| m.usual);
        usual
            .map(|m| m.size)
            .or_else(|| Some(self.get(number)?.window))
    }

    /// How large it is to be, by what the user chose.
    pub(super) fn wanted_size(&self, number: u32) -> Option<Size> {
        let offered = self.offered(number);
        let name = &self.get(number)?.name;
        let wish = screens::of(&self.screens.wishes, |w| &w.name, name);
        let found = wish.and_then(|w| w.among(offered.iter().map(|m| (m.size, m.refresh))));
        let found = found.and_then(|at| offered.get(at)).map(|m| m.size);
        found.or_else(|| self.usual_size(number))
    }

    /// The monitor of this number is gone, and with it what it offers.
    pub(super) fn offers_none(&mut self, number: u32) {
        self.offers.all.retain(|(n, _)| *n != number);
    }
}

impl Desktop {
    /// The user wants these sizes and rates; every monitor not named has its
    /// usual one.
    pub fn set_modes(&mut self, wishes: Vec<Wish>) {
        self.monitors.offers.news |= self.monitors.screens.wishes != wishes;
        self.monitors.screens.wishes = wishes;
    }

    /// What the user wants, if that changed since this was last asked.
    pub fn take_wishes(&mut self) -> Option<Vec<Wish>> {
        let news = std::mem::take(&mut self.monitors.offers.news);
        news.then(|| self.monitors.screens.wishes.clone())
    }

    /// A backend's display offers these, and has the one marked so.
    pub fn offers(&mut self, number: u32, modes: Vec<Mode>) {
        self.monitors.offers_none(number);
        self.monitors.offers.all.push((number, modes));
        self.monitors.version += 1;
        self.changed = true;
    }

    /// Writes what each monitor offers into `into` for the shell, if any
    /// monitor changed since it was last written there.
    pub(in crate::desktop) fn write_modes(&self, into: &mut Snapshot) {
        if into.monitors_version == self.monitors.version {
            return;
        }
        into.monitors_version = self.monitors.version;
        into.modes.clear();
        into.modes.extend(self.monitors.there().map(|m| ModesInfo {
            output: m.connector().to_owned(),
            modes: self.monitors.offered(m.number).to_vec(),
        }));
    }
}

#[cfg(test)]
mod tests;
