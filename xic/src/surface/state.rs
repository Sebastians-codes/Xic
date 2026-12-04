//! Double-buffered surface state: requests collect in a [`Delta`] that a
//! commit moves into [`Current`]. Lists are moved by appending, so a steady
//! stream of commits reuses their memory.

use super::region::{Rect, Region};
use super::{BufferId, Effect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attached {
    pub buffer: BufferId,
    pub width: i32,
    pub height: i32,
}

/// Changes asked for and not yet in effect.
#[derive(Debug, Default)]
pub struct Delta {
    /// `Some(None)` detaches.
    pub attach: Option<Option<Attached>>,
    pub offset: (i32, i32),
    pub scale: Option<i32>,
    pub transform: Option<i32>,
    pub opaque: Region,
    pub opaque_set: bool,
    pub input: Region,
    pub input_set: bool,
    /// In surface coordinates.
    pub damage: Vec<Rect>,
    pub buffer_damage: Vec<Rect>,
    /// Ids of the `wl_callback`s asked for.
    pub frames: Vec<u32>,
}

/// The state in effect.
#[derive(Debug)]
pub struct Current {
    pub buffer: Option<Attached>,
    /// Summed `attach`/`offset` movement.
    pub offset: (i32, i32),
    pub scale: i32,
    pub transform: i32,
    pub opaque: Region,
    pub input: Region,
    /// Since the last frame that showed the surface.
    pub damage: Vec<Rect>,
    pub buffer_damage: Vec<Rect>,
    /// Waiting for the surface to be shown.
    pub frames: Vec<u32>,
    /// Counts the changes of what the surface shows.
    pub version: u64,
    /// What the latest changes damaged, newest first, in surface coordinates.
    pub recent: [Rect; HISTORY],
}

/// How many changes back damage is remembered: more than the frames a
/// renderer's buffer can lag behind.
pub const HISTORY: usize = 3;
/// The damage of a change that did not say.
pub const EVERYTHING: Rect = Rect {
    x: 0,
    y: 0,
    width: i32::MAX,
    height: i32::MAX,
};

impl Current {
    fn changed(&mut self, damage: Rect) {
        self.version += 1;
        self.recent.rotate_right(1);
        self.recent[0] = damage;
    }
}

impl Default for Current {
    fn default() -> Self {
        Current {
            buffer: None,
            offset: (0, 0),
            scale: 1,
            transform: 0,
            opaque: Region::default(),
            input: Region::everything(),
            damage: Vec::new(),
            buffer_damage: Vec::new(),
            frames: Vec::new(),
            version: 0,
            recent: [EVERYTHING; HISTORY],
        }
    }
}

/// One rectangle covering a change's damage, buffer damage brought to surface
/// coordinates; everything if it said nothing.
fn covering(damage: &[Rect], buffer: &[Rect], scale: i32) -> Rect {
    let down = |r: &Rect| {
        let scale = scale.max(1);
        let end = |from: i32, length: i32| from.saturating_add(length).saturating_add(scale - 1);
        let (x, y) = (r.x.div_euclid(scale), r.y.div_euclid(scale));
        let right = end(r.x, r.width).div_euclid(scale);
        let bottom = end(r.y, r.height).div_euclid(scale);
        Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    };
    let all = damage.iter().copied().chain(buffer.iter().map(down));
    all.reduce(|a, b| a.union(&b)).unwrap_or(EVERYTHING)
}

fn append_damage(into: &mut Vec<Rect>, from: &mut Vec<Rect>) {
    from.drain(..)
        .for_each(|r| super::region::add_damage(into, r));
}

fn add(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

impl Delta {
    /// Moves a newer delta on top of this cached one, which keeps buffers.
    pub(crate) fn absorb(&mut self, newer: &mut Delta, out: &mut Vec<Effect>) {
        if let Some(attach) = newer.attach.take() {
            out.extend(attach.map(|a| Effect::Hold(a.buffer)));
            let old = self.attach.replace(attach).flatten();
            out.extend(old.map(|a| Effect::Drop(a.buffer)));
        }
        self.offset = add(self.offset, std::mem::take(&mut newer.offset));
        self.scale = newer.scale.take().or(self.scale);
        self.transform = newer.transform.take().or(self.transform);
        if std::mem::take(&mut newer.opaque_set) {
            self.opaque.clone_from(&newer.opaque);
            self.opaque_set = true;
        }
        if std::mem::take(&mut newer.input_set) {
            self.input.clone_from(&newer.input);
            self.input_set = true;
        }
        append_damage(&mut self.damage, &mut newer.damage);
        append_damage(&mut self.buffer_damage, &mut newer.buffer_damage);
        self.frames.append(&mut newer.frames);
    }

    /// Moves this delta into effect. `held`: its buffer is already counted
    /// as kept, as a cached delta's is.
    pub(crate) fn apply(&mut self, held: bool, to: &mut Current, out: &mut Vec<Effect>) {
        let changes =
            self.attach.is_some() || !self.damage.is_empty() || !self.buffer_damage.is_empty();
        if let Some(attach) = self.attach.take() {
            if !held {
                out.extend(attach.map(|a| Effect::Hold(a.buffer)));
            }
            let old = std::mem::replace(&mut to.buffer, attach);
            out.extend(old.map(|a| Effect::Drop(a.buffer)));
        }
        to.offset = add(to.offset, std::mem::take(&mut self.offset));
        to.scale = self.scale.take().unwrap_or(to.scale);
        to.transform = self.transform.take().unwrap_or(to.transform);
        if std::mem::take(&mut self.opaque_set) {
            to.opaque.clone_from(&self.opaque);
        }
        if std::mem::take(&mut self.input_set) {
            to.input.clone_from(&self.input);
        }
        if changes {
            to.changed(covering(&self.damage, &self.buffer_damage, to.scale));
        }
        append_damage(&mut to.damage, &mut self.damage);
        append_damage(&mut to.buffer_damage, &mut self.buffer_damage);
        to.frames.append(&mut self.frames);
    }

    /// Gives up a delta that was never committed.
    pub(crate) fn discard(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.frames.drain(..).map(Effect::Discard));
    }

    /// Gives up a cached delta.
    pub(crate) fn drop_held(&mut self, out: &mut Vec<Effect>) {
        let held = self.attach.take().flatten();
        out.extend(held.map(|a| Effect::Drop(a.buffer)));
        self.discard(out);
    }
}

impl Current {
    pub(crate) fn drop_all(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.buffer.take().map(|a| Effect::Drop(a.buffer)));
        out.extend(self.frames.drain(..).map(Effect::Discard));
    }
}
