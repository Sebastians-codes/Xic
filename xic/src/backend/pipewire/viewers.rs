//! A stream's viewers: the buffers they share, with the metadata beside
//! them, and the place each is handed pictures in.

use std::os::fd::OwnedFd;
use std::time::Duration;

use pipewire::event::Buffer;
use pipewire::parameter::{HEADER, memory};
use pipewire::pool::{self, Exchange, Pool};
use pipewire::request;

use super::shared::Shared;

/// One plane of a buffer the caller made.
#[derive(Debug)]
pub struct Plane {
    /// A dmabuf rather than plain memory.
    pub dmabuf: bool,
    pub descriptor: OwnedFd,
    pub offset: u32,
    pub stride: u32,
    pub size: u32,
}

/// A buffer's part in shared memory, and where in it things are.
#[derive(Debug)]
struct Slot {
    shared: Shared,
    header: Option<usize>,
    busy: Option<usize>,
    chunks: usize,
    /// Each plane's size and stride, once made.
    planes: Vec<(u32, u32)>,
    shown: Duration,
}

/// The size of a plane's chunk: its offset, size, stride and flags.
const CHUNK: usize = 16;

#[derive(Debug, Default)]
pub struct Viewers {
    /// What the server calls the buffers' user.
    mix: u32,
    slots: Vec<Slot>,
    pool: Option<Pool>,
    /// Where each viewer looks for pictures, by its link, known before or
    /// after the buffers; whether it has two places.
    places: Vec<(u32, Shared, bool)>,
    sequence: u64,
}

impl Slot {
    fn new(shared: Shared, buffer: &Buffer) -> Self {
        let mut at = 0;
        let (mut header, mut busy) = (None, None);
        for &(kind, size) in &buffer.metas {
            if (kind, size) == HEADER {
                header = Some(at);
            } else if (kind, size) == pool::BUSY {
                busy = Some(at);
            }
            at += (size as usize).next_multiple_of(8);
        }
        Slot {
            shared,
            header,
            busy,
            chunks: at,
            planes: Vec::new(),
            shown: Duration::ZERO,
        }
    }

    fn held(&self) -> Option<u32> {
        let (_, size) = pool::BUSY;
        let words = self.shared.words_from(self.busy?, size as usize);
        Some(pool::count(words))
    }

    /// Says what is in the buffer.
    fn describe(&self, sequence: u64) {
        for (index, &(size, stride)) in self.planes.iter().enumerate() {
            let at = self.chunks + index * CHUNK;
            let chunk = self.shared.words_from(at, CHUNK);
            for (at, value) in [(0, 0), (4, size), (8, stride), (12, 0)] {
                chunk.set(at, value);
            }
        }
        if let Some(at) = self.header {
            let header = self.shared.words_from(at, HEADER.1 as usize);
            header.set(0, 0);
            header.set(4, 0);
            header.set_long(8, super::nanoseconds(self.shown));
            header.set_long(16, 0);
            header.set_long(24, sequence);
        }
    }
}

impl Viewers {
    /// Where the link `mix` looks for pictures; `None` when it is gone.
    pub fn exchange(&mut self, mix: u32, place: Option<Shared>, double: bool) {
        self.places.retain(|p| p.0 != mix);
        self.places.extend(place.map(|place| (mix, place, double)));
    }

    /// Takes in the buffers there are to be, instead of any before.
    pub fn enter(&mut self, mix: u32, buffers: Vec<(Shared, Buffer)>) {
        self.mix = mix;
        self.pool = None;
        let slot = |(shared, buffer)| Slot::new(shared, &buffer);
        self.slots = buffers.into_iter().map(slot).collect();
    }

    /// The buffers are given back.
    pub fn clear(&mut self) {
        self.pool = None;
        self.slots.clear();
    }

    fn exchanges(&self) -> Vec<Exchange<'_>> {
        let all = self.places.iter();
        all.map(|(_, place, double)| Exchange::new(place.words(), *double))
            .collect()
    }

    /// Takes the memory made for the buffers: what the server is told of it,
    /// and the descriptors to send. `None` if they are no longer wanted.
    pub fn provide(
        &mut self,
        buffers: Vec<Vec<Plane>>,
    ) -> Option<(u32, Vec<Vec<request::Plane>>, Vec<OwnedFd>)> {
        if buffers.len() != self.slots.len() {
            return None;
        }
        let mut descriptors = Vec::new();
        let mut all = Vec::with_capacity(buffers.len());
        for (slot, planes) in self.slots.iter_mut().zip(buffers) {
            slot.planes = planes.iter().map(|p| (p.size, p.stride)).collect();
            let mut said = Vec::with_capacity(planes.len());
            for plane in planes {
                said.push(request::Plane {
                    kind: match plane.dmabuf {
                        true => memory::DMABUF,
                        false => memory::FILE,
                    },
                    descriptor: descriptors.len(),
                    offset: plane.offset,
                    size: plane.size,
                });
                descriptors.push(plane.descriptor);
            }
            all.push(said);
        }
        self.pool = Some(Pool::new(self.slots.len()));
        Some((self.mix, all, descriptors))
    }

    /// A buffer nobody looks at any more, if anyone looks at all.
    pub fn take(&mut self) -> Option<usize> {
        let mut pool = self.pool.take()?;
        let exchanges = self.exchanges();
        let held = |index: usize| self.slots.get(index).and_then(Slot::held);
        let found = match exchanges.is_empty() {
            true => None,
            false => pool.take(&exchanges, held),
        };
        drop(exchanges);
        self.pool = Some(pool);
        found
    }

    pub fn failed(&mut self, index: usize) {
        if let Some(pool) = &mut self.pool {
            pool.failed(index);
        }
    }

    pub fn filled(&mut self, index: usize, shown: Duration) {
        if let (Some(pool), Some(slot)) = (&mut self.pool, self.slots.get_mut(index)) {
            slot.shown = shown;
            pool.filled(index);
        }
    }

    pub fn is_ready(&self) -> bool {
        self.pool.as_ref().is_some_and(Pool::is_ready)
    }

    /// Puts the newest picture, or that there is none, where the viewers
    /// look this turn.
    pub fn hand_over(&self, odd: bool) -> Option<usize> {
        let newest = self.pool.as_ref().and_then(Pool::newest);
        if let Some(slot) = newest.and_then(|index| self.slots.get(index)) {
            slot.describe(self.sequence);
        }
        for exchange in self.exchanges() {
            match newest {
                Some(index) => exchange.put(index, odd),
                None => exchange.empty(odd),
            }
        }
        newest
    }

    /// What [`Viewers::hand_over`] put is out.
    pub fn handed(&mut self, picture: Option<usize>) {
        if let (Some(_), Some(pool)) = (picture, &mut self.pool) {
            pool.hand_over();
            self.sequence += 1;
        }
    }
}
