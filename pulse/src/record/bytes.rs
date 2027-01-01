//! A frame as bytes. Whole numbers only, seven bits to the byte, since most are small; a share
//! is told in ten thousandths, which is a hundredth of a beat.

use std::sync::Arc;
use std::time::Duration;

use super::{Frame, Kept, Names};
use crate::body::{Pace, Traffic, Waiting};
use crate::game::{Gait, Spell};
use crate::read::vitals::{Battery, Charge, Doing};
use crate::read::{Held, Memory};

const SHARE: f32 = 10_000.0;
const MAKERS: [&str; 3] = ["NVIDIA", "AMD", "Intel"];

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn number(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }

    fn share(&mut self, share: f32) {
        self.number((share.max(0.0) * SHARE).round() as u64);
    }

    /// Nothing is 0, and what is there one more than it is.
    fn maybe(&mut self, n: Option<u64>) {
        self.number(n.map_or(0, |n| n + 1));
    }

    /// Seconds, in hundredths of a millisecond.
    fn wait(&mut self, seconds: f32) {
        self.number((seconds.max(0.0) * 1e5).round() as u64);
    }

    /// The number of a name, or 0 and the name itself where the file does not have it yet.
    fn name(&mut self, name: &Arc<str>, names: &mut Names) {
        let id = names.ids.get(name).map(|id| *id as u64);
        self.maybe(id);
        if id.is_none() {
            self.text(name);
            names.add(name.clone());
        }
    }

    /// What is known and what is not nothing, one bit each, and then those that are not.
    fn traffic(&mut self, traffic: Option<Traffic>) {
        let Some(Traffic { disk, links }) = traffic else { return self.number(0) };
        let whole = |pace: Pace| [pace.into, pace.out].map(|by| by as u64);
        let [disks, links] = [disk.unwrap_or_default(), links].map(whole);
        let moves = |pace: [u64; 2]| u64::from(pace != [0; 2]);
        self.number(1 | u64::from(disk.is_some()) << 1 | moves(disks) << 2 | moves(links) << 3);
        let all = [disks, links].into_iter().filter(|pace| *pace != [0; 2]);
        all.flatten().for_each(|by| self.number(by));
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.0.extend_from_slice(text.as_bytes());
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn number(&mut self) -> Option<u64> {
        let mut n = 0;
        for at in 0..10 {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= u64::from(byte & 0x7F) << (7 * at);
            if byte & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn share(&mut self) -> Option<f32> {
        Some(self.number()? as f32 / SHARE)
    }

    fn maybe(&mut self) -> Option<Option<u64>> {
        Some(self.number()?.checked_sub(1))
    }

    /// How many of something follow. Each takes a byte at least, so no more than are left.
    fn count(&mut self) -> Option<usize> {
        let count = self.number()? as usize;
        (count <= self.0.len()).then_some(count)
    }

    fn wait(&mut self) -> Option<f32> {
        Some(self.number()? as f32 / 1e5)
    }

    /// `known` answers for the name of a number, and hears of those that are new.
    fn name(
        &mut self,
        known: &mut impl FnMut(usize, Option<Arc<str>>) -> Option<Arc<str>>,
    ) -> Option<Arc<str>> {
        if let Some(id) = self.maybe()? {
            return known(id as usize, None);
        }
        known(0, Some(self.text()?))
    }

    fn traffic(&mut self) -> Option<Option<Traffic>> {
        let bits = self.number()?;
        let mut pace = |bit: u64| {
            let moves = bits & bit != 0;
            let mut by = || if moves { self.number().map(|by| by as f32) } else { Some(0.0) };
            Some(Pace { into: by()?, out: by()? })
        };
        let (disk, links) = (pace(4)?, pace(8)?);
        let disk = (bits & 2 != 0).then_some(disk);
        Some((bits & 1 != 0).then_some(Traffic { disk, links }))
    }

    fn text(&mut self) -> Option<Arc<str>> {
        let long = self.count()?;
        let (text, rest) = self.0.split_at(long);
        self.0 = rest;
        Some(std::str::from_utf8(text).ok()?.into())
    }
}

/// The frame, how long it is before it. Names that are new to `names` are added and written out.
pub fn write(frame: &Frame, names: &mut Names) -> Vec<u8> {
    let mut out = Out::default();
    out.number((frame.at * 1000.0) as u64);
    out.share(frame.share);
    out.number(frame.threads.len() as u64);
    out.0.extend(frame.threads.iter().map(|share| (share * 250.0).round() as u8));
    let Waiting { cpu, memory, disk } = frame.waiting;
    [cpu, memory, disk].into_iter().for_each(|share| out.share(share));
    let m = frame.memory;
    [m.total, m.available, m.free, m.swap_total, m.swap_free, m.packed]
        .into_iter()
        .for_each(|bytes| out.number(bytes >> 10));
    let (net, disk) = (frame.network, frame.disk);
    [net.into, net.out, disk.into, disk.out].into_iter().for_each(|pace| out.number(pace as u64));
    out.maybe(frame.heat.map(|heat| (heat.max(0.0) * 10.0).round() as u64));
    out.number(frame.cards.len() as u64);
    for (maker, doing) in &frame.cards {
        out.number(MAKERS.iter().position(|known| known == maker).unwrap_or(0) as u64);
        out.number(u64::from(doing.is_some()));
        if let Some(Doing { busy, heat, held, .. }) = doing {
            out.maybe(busy.map(u64::from));
            out.maybe(heat.map(|heat| heat.max(0) as u64 / 100));
            out.maybe(held.map(|held| held >> 20));
        }
    }
    out.maybe(frame.battery.map(|battery| u64::from(battery.full)));
    if let Some(battery) = frame.battery {
        out.number(battery.charge as u64);
        out.maybe(battery.left.map(|left| left.as_secs()));
    }
    out.number(frame.loads.len() as u64);
    for load in &frame.loads {
        out.name(&load.name, names);
        out.share(load.share);
        out.number(load.held.ram >> 10);
        out.number(load.held.swapped >> 10);
        out.number(u64::from(load.count));
        out.number(load.parts.len() as u64);
        load.parts.iter().for_each(|share| out.share(*share));
    }
    out.number(frame.games.len() as u64);
    for game in &frame.games {
        // not as the names of programs are: one who knows nothing of games counts those
        out.text(&game.name);
        for rate in [game.refresh, game.rate, game.low] {
            out.number((rate * 10.0).round() as u64);
        }
        out.wait(game.usual);
        out.number(game.gait as u64);
        out.number(u64::from(game.stutters));
        out.number(game.waits.len() as u64);
        game.waits.iter().for_each(|wait| out.wait(*wait));
    }
    // one who knows nothing of what follows reads on from the next frame
    out.number(u64::from(frame.battery.and_then(|battery| battery.power).unwrap_or(0)));
    frame.loads.iter().for_each(|load| out.traffic(load.traffic));
    let mut whole = (out.0.len() as u32).to_le_bytes().to_vec();
    whole.append(&mut out.0);
    whole
}

/// The next frame, with its length before it, and what comes after; `None` where not all of it is
/// there.
pub fn cut(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let long = u32::from_le_bytes(*bytes.first_chunk()?) as usize;
    bytes.split_at_checked(long.checked_add(4)?)
}

/// Reads a frame whose file's names are known up to there, and adds those that are new.
pub fn learn(bytes: &[u8], names: &mut Names) -> Option<Frame> {
    let known = names.all.len();
    let frame = read(bytes, |id, new| match new {
        Some(name) => {
            names.add(name.clone());
            Some(name)
        }
        None => names.all.get(id).cloned(),
    });
    if frame.is_none() {
        for name in names.all.drain(known..) {
            names.ids.remove(&name);
        }
    }
    frame
}

/// Reads a frame again whose file's names are all known.
pub fn frame(bytes: &[u8], names: &[Arc<str>]) -> Option<Frame> {
    read(bytes, |id, new| new.or_else(|| names.get(id).cloned()))
}

fn read(
    bytes: &[u8],
    mut name: impl FnMut(usize, Option<Arc<str>>) -> Option<Arc<str>>,
) -> Option<Frame> {
    let mut from = In(cut(bytes)?.0.get(4..)?);
    let at = from.number()? as f64 / 1000.0;
    let share = from.share()?;
    let threads = from.count()?;
    let (busy, rest) = from.0.split_at(threads);
    let threads = busy.iter().map(|share| f32::from(*share) / 250.0).collect();
    from.0 = rest;
    let waiting = Waiting { cpu: from.share()?, memory: from.share()?, disk: from.share()? };
    let mut kilobytes = || Some(from.number()? << 10);
    let memory = Memory {
        total: kilobytes()?,
        available: kilobytes()?,
        free: kilobytes()?,
        swap_total: kilobytes()?,
        swap_free: kilobytes()?,
        packed: kilobytes()?,
    };
    let mut pace = || Some(Pace { into: from.number()? as f32, out: from.number()? as f32 });
    let (network, disk) = (pace()?, pace()?);
    let heat = from.maybe()?.map(|heat| heat as f32 / 10.0);
    let mut cards = Vec::new();
    for _ in 0..from.count()? {
        let maker = MAKERS.get(from.number()? as usize)?;
        let mut doing = None;
        if from.number()? == 1 {
            doing = Some(Doing {
                busy: from.maybe()?.map(|busy| busy as u8),
                heat: from.maybe()?.map(|heat| heat as i32 * 100),
                held: from.maybe()?.map(|held| held << 20),
                ..Doing::default()
            });
        }
        cards.push((*maker, doing));
    }
    let mut battery = None;
    if let Some(full) = from.maybe()? {
        let charge = match from.number()? {
            1 => Charge::Filling,
            2 => Charge::Draining,
            _ => Charge::Resting,
        };
        battery = Some(Battery {
            full: full as u8,
            charge,
            left: from.maybe()?.map(Duration::from_secs),
            power: None,
        });
    }
    let mut loads = Vec::new();
    for _ in 0..from.count()? {
        let name = from.name(&mut name)?;
        let share = from.share()?;
        let held = Held { ram: from.number()? << 10, swapped: from.number()? << 10 };
        let count = from.number()? as u32;
        let mut parts = Vec::new();
        for _ in 0..from.count()? {
            parts.push(from.share()?);
        }
        loads.push(Kept { name, share, held, count, parts, traffic: None });
    }
    // frames from before pulse knew games end here
    let many = if from.0.is_empty() { 0 } else { from.count()? };
    let mut games = Vec::with_capacity(many);
    for _ in 0..many {
        let name = from.text()?;
        let mut rate = || Some(from.number()? as f32 / 10.0);
        let (refresh, rate, low) = (rate()?, rate()?, rate()?);
        let usual = from.wait()?;
        let gait = *Gait::ALL.get(from.number()? as usize)?;
        let stutters = from.number()? as u32;
        let waits = (0..from.count()?).map(|_| from.wait()).collect::<Option<_>>()?;
        games.push(Spell { name, refresh, rate, low, usual, gait, stutters, waits });
    }
    // here those from before it asked what the battery gives, and then what each one moves
    if !from.0.is_empty() {
        let power = Some(from.number()? as u32).filter(|power| *power > 0);
        battery.iter_mut().for_each(|battery| battery.power = power);
    }
    if !from.0.is_empty() {
        for load in &mut loads {
            load.traffic = from.traffic()?;
        }
    }
    Some(Frame {
        at,
        share,
        threads,
        waiting,
        memory,
        network,
        disk,
        heat,
        cards,
        battery,
        loads,
        games,
    })
}

impl Names {
    fn add(&mut self, name: Arc<str>) {
        self.ids.insert(name.clone(), self.all.len());
        self.all.push(name);
    }
}
