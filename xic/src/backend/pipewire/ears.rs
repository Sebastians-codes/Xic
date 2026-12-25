//! Listening to what programs play: a node of ours that streams are linked
//! to, and what they hand over each turn added up for each of its ports.
//! Whose a stream is, and what becomes of its sound, is the caller's.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use pipewire::capture::{Capture, Effect};
use pipewire::event::{Area, Buffer, Held};
use pipewire::graph::Playing;
use pipewire::message;
use pipewire::parameter::memory;
use pipewire::record::Record;
use pipewire::turn::{self, Clock};

use super::link::Link;
use super::shared::Shared;
use super::{broken, nanoseconds};
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;

const CHUNK: usize = 16;

/// When a turn is heard, and the samples of each port.
pub type Turn<'a> = (Clock, &'a [Vec<f32>]);

/// A buffer of someone's, mapped.
struct Slot {
    area: Shared,
    chunk: usize,
    plane: Held,
    /// The samples, where they are not in the area.
    apart: Option<Shared>,
}

/// One stream's channel, linked to one of our ports.
struct Linked {
    port: u32,
    mix: u32,
    gain: f32,
    place: Option<(Shared, bool)>,
    slots: Vec<Slot>,
}

pub struct Ears {
    link: Link,
    capture: Capture,
    memory: HashMap<u32, OwnedFd>,
    own: Option<(Shared, File)>,
    driver: Option<Shared>,
    linked: Vec<Linked>,
    /// Reused: a turn's samples of each port; none for one nobody plays to.
    sides: Vec<Vec<f32>>,
}

impl Slot {
    /// The samples handed over, taken `gain` times as loud, added to `onto`.
    fn add(&self, gain: f32, onto: &mut [f32]) {
        let chunk = self.area.words_from(self.chunk, CHUNK);
        let Some((offset, size)) = turn::filled(chunk, &self.plane) else {
            return;
        };
        let words = match &self.apart {
            Some(apart) => apart.words_from(offset, size),
            None => self.area.words_from(self.plane.at as usize + offset, size),
        };
        turn::add(words, gain, onto);
    }
}

impl Ears {
    /// `pairs` pairs of ports; the microphone is heard on one if asked for.
    pub fn new(
        socket: UnixStream,
        name: &str,
        pairs: u32,
        microphone: Option<u32>,
    ) -> io::Result<Self> {
        let mut out = Vec::new();
        let capture = Capture::new(name, pairs, microphone, &mut out);
        let mut link = Link::new(socket)?;
        link.say(out, Vec::new())?;
        Ok(Ears {
            link,
            capture,
            memory: HashMap::new(),
            own: None,
            driver: None,
            linked: Vec::new(),
            sides: vec![Vec::new(); pairs as usize * 2],
        })
    }

    pub fn watch(&self, polled: &mut PollSet) {
        polled.watch(self.link.as_fd(), self.link.unsent());
        if let Some((_, start)) = &self.own {
            polled.watch(start.as_fd(), false);
        }
    }

    /// Takes in what the server says; for each stream `whose` says which
    /// pair it goes to, if any, and can ask whether one goes to a pair already.
    pub fn hear(
        &mut self,
        mut whose: impl FnMut(&Playing, &dyn Fn(u32) -> bool) -> Option<u32>,
    ) -> io::Result<()> {
        self.link.flush()?;
        self.link.read()?;
        while let Some((bytes, descriptors)) = self.link.next()? {
            let message = message::parse(&bytes).map_err(broken)?;
            let (mut out, mut effects) = (Vec::new(), Vec::new());
            let heard = self.capture.hear(message, &mut out, &mut effects);
            heard.map_err(broken)?;
            let mut descriptors: Vec<Option<OwnedFd>> = descriptors.into_iter().map(Some).collect();
            let mut take = |index: usize| {
                let found = descriptors.get_mut(index).and_then(Option::take);
                found.ok_or_else(|| broken("a descriptor that did not come"))
            };
            for effect in effects {
                match effect {
                    Effect::Playing(playing) => {
                        let pair = whose(&playing, &|pair| self.capture.taken(pair));
                        self.capture.assign(playing.node, pair, &mut out);
                    }
                    effect => self.act(effect, &mut take)?,
                }
            }
            self.link.say(out, Vec::new())?;
        }
        Ok(())
    }

    fn act(
        &mut self,
        effect: Effect,
        take: &mut dyn FnMut(usize) -> io::Result<OwnedFd>,
    ) -> io::Result<()> {
        match effect {
            Effect::Playing(_) => {}
            Effect::AddMemory { id, descriptor } => {
                self.memory.insert(id, take(descriptor)?);
            }
            Effect::RemoveMemory { id } => drop(self.memory.remove(&id)),
            Effect::Transport { start, area } => {
                let record = self.map(area)?;
                let known = Record::new(record.words());
                known
                    .ok_or_else(|| broken("its version is not one xic knows"))?
                    .join();
                self.own = Some((record, File::from(take(start)?)));
            }
            Effect::Driver(area) => {
                self.driver = area.map(|area| self.map(area)).transpose()?;
                // Its id is the clock's second word.
                let id = { self.driver.as_ref() }.map(|d| d.words().get(4));
                if let Some(record) = self.record() {
                    record.follow(id.unwrap_or(pipewire::event::NOTHING));
                }
            }
            Effect::Buffers { port, mix, buffers } => {
                let slots = buffers.iter().map(|b| self.slot(b));
                let slots = slots.collect::<io::Result<_>>()?;
                self.linked(port, mix).slots = slots;
            }
            Effect::Exchange {
                port,
                mix,
                double,
                area,
            } => match area {
                Some(area) => {
                    let place = self.map(area)?;
                    self.linked(port, mix).place = Some((place, double));
                }
                None => self.linked(port, mix).place = None,
            },
            Effect::Gain { port, mix, gain } => self.linked(port, mix).gain = gain,
            Effect::Run(running) => {
                if let Some(record) = self.record() {
                    record.run(running);
                }
            }
            Effect::Failed(why) => return Err(broken(why)),
        }
        // One without a place and without buffers is gone.
        self.linked
            .retain(|l| l.place.is_some() || !l.slots.is_empty() || l.gain != 1.0);
        Ok(())
    }

    fn linked(&mut self, port: u32, mix: u32) -> &mut Linked {
        let mut all = self.linked.iter();
        let found = all.position(|l| (l.port, l.mix) == (port, mix));
        let index = found.unwrap_or_else(|| {
            self.linked.push(Linked {
                port,
                mix,
                gain: 1.0,
                place: None,
                slots: Vec::new(),
            });
            self.linked.len() - 1
        });
        &mut self.linked[index]
    }

    fn slot(&self, buffer: &Buffer) -> io::Result<Slot> {
        let plane = buffer.planes.first().copied();
        let plane = plane.ok_or_else(|| broken("a buffer of nothing"))?;
        let apart = match plane.kind {
            memory::HERE => None,
            memory::NAMED | memory::FILE => Some(self.map(Area {
                memory: plane.at,
                offset: plane.offset,
                size: plane.size,
            })?),
            _ => return Err(broken("samples in memory of another kind")),
        };
        Ok(Slot {
            area: self.map(buffer.area)?,
            chunk: turn::chunk(buffer),
            plane,
            apart,
        })
    }

    fn map(&self, area: Area) -> io::Result<Shared> {
        let memory = self.memory.get(&area.memory);
        let memory = memory.ok_or_else(|| broken("memory it never shared"))?;
        Shared::map(memory.as_fd(), area)
    }

    fn record(&self) -> Option<Record<'_>> {
        Record::new(self.own.as_ref()?.0.words())
    }

    /// Our part in a turn, if it is one.
    pub fn turn(&mut self) -> io::Result<Option<Turn<'_>>> {
        let Some((record, start)) = &self.own else {
            return Ok(None);
        };
        match (&mut &*start).read(&mut [0; 8]) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        }
        let Some(record) = Record::new(record.words()) else {
            return Ok(None);
        };
        if !record.wake(nanoseconds(monotonic())) {
            return Ok(None);
        }
        let clock = { self.driver.as_ref() }.and_then(|d| Clock::read(d.words()));
        self.sides.iter_mut().for_each(Vec::clear);
        if let Some(clock) = &clock {
            for linked in &self.linked {
                let Some((place, double)) = &linked.place else {
                    continue;
                };
                let index = turn::take(place.words(), *double, clock);
                let slot = index.and_then(|index| linked.slots.get(index));
                let side = self.sides.get_mut(linked.port as usize);
                if let (Some(slot), Some(side)) = (slot, side) {
                    side.resize(clock.frames, 0.0);
                    slot.add(linked.gain, side);
                }
            }
        }
        // Nobody waits for us: there is none to signal.
        record.finish(&[], nanoseconds(monotonic()), |_| {});
        Ok(clock.map(|clock| (clock, &self.sides[..])))
    }
}
