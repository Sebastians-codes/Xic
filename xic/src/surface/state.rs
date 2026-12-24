//! Double-buffered surface state: requests collect in a [`Delta`] that a
//! commit moves into [`Current`]. Lists are moved by appending, so a steady
//! stream of commits reuses their memory.

use std::time::Duration;

use super::fifo::Barrier;
use super::region::{Rect, Region};
use super::{BufferId, Effect, Kind, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attached {
    pub buffer: BufferId,
    pub width: i32,
    pub height: i32,
    /// The release point of the commit that attached it, by the number the
    /// client's synchronization keeps it under.
    pub release: Option<u32>,
}

/// Changes asked for and not yet in effect.
#[derive(Debug, Default)]
pub struct Delta {
    /// `Some(None)` detaches.
    pub attach: Option<Option<Attached>>,
    /// The buffer attached is counted as kept already.
    pub(crate) kept: bool,
    pub offset: (i32, i32),
    pub scale: Option<i32>,
    pub transform: Option<i32>,
    pub opaque: Region,
    pub opaque_set: bool,
    pub input: Region,
    pub input_set: bool,
    /// What is to be blurred behind the surface, as rectangles of it none
    /// over another; empty for nothing.
    pub blur: Option<Vec<Rect>>,
    /// The commit sets a `fifo-v1` barrier, or waits for one to clear.
    pub set_barrier: bool,
    pub wait_barrier: bool,
    /// The commit is not to be shown before this time of the presentation
    /// clock.
    pub timestamp: Option<Duration>,
    /// Whether the surface's pictures may tear.
    pub asynchronous: Option<bool>,
    /// What the surface's alpha is multiplied by, 0 to 1.
    pub opacity: Option<f32>,
    pub kind: Option<Kind>,
    /// In surface coordinates.
    pub damage: Vec<Rect>,
    pub buffer_damage: Vec<Rect>,
    /// Ids of the `wl_callback`s asked for.
    pub frames: Vec<u32>,
    /// A viewport's crop, `[x, y, width, height]` in 24.8 surface
    /// coordinates; `Some(None)` removes it.
    pub source: Option<Option<[i32; 4]>>,
    /// The size a viewport scales to.
    pub destination: Option<Option<(i32, i32)>>,
    /// Ids of the presentation feedbacks asked for this content.
    pub feedback: Vec<u32>,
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
    pub blur: Vec<Rect>,
    /// Since the last frame that showed the surface.
    pub damage: Vec<Rect>,
    pub buffer_damage: Vec<Rect>,
    /// Waiting for the surface to be shown.
    pub frames: Vec<u32>,
    pub barrier: Barrier,
    pub asynchronous: bool,
    pub opacity: f32,
    pub kind: Kind,
    /// Counts the changes of what the surface shows.
    pub version: u64,
    /// What the latest changes damaged, newest first, in surface coordinates.
    pub recent: [Rect; HISTORY],
    pub source: Option<[i32; 4]>,
    pub destination: Option<(i32, i32)>,
    /// Waiting to be told when this content was shown.
    pub feedback: Vec<u32>,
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

/// The damage of a change to how the content is drawn, not to itself.
pub const NOTHING: Rect = Rect {
    x: 0,
    y: 0,
    width: 0,
    height: 0,
};

/// A whole pixel in 24.8 fixed point.
const ONE: i32 = 256;

impl Current {
    pub fn turn(&self) -> Transform {
        Transform::from_wire(self.transform)
    }

    /// The size of the buffer's picture with the client's transform undone.
    fn upright(&self) -> Option<(i32, i32)> {
        let buffer = self.buffer?;
        Some(self.turn().turned((buffer.width, buffer.height)))
    }

    /// The surface's size: the viewport's if it says, else the buffer's,
    /// transform and scale undone.
    pub fn size(&self) -> Option<(i32, i32)> {
        let (width, height) = self.upright()?;
        let scale = self.scale.max(1);
        let cropped = self.source.map(|s| (s[2] / ONE, s[3] / ONE));
        let plain = (width / scale, height / scale);
        Some(self.destination.or(cropped).unwrap_or(plain))
    }

    /// The part of the upright picture shown, `[x, y, width, height]` in 24.8
    /// pixels of it.
    pub fn crop(&self) -> Option<[i32; 4]> {
        let (width, height) = self.upright()?;
        let scale = self.scale.max(1);
        Some(match self.source {
            Some(s) => s.map(|v| v.saturating_mul(scale)),
            None => [0, 0, width.saturating_mul(ONE), height.saturating_mul(ONE)],
        })
    }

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
            blur: Vec::new(),
            damage: Vec::new(),
            buffer_damage: Vec::new(),
            frames: Vec::new(),
            barrier: Barrier::Clear,
            asynchronous: false,
            opacity: 1.0,
            kind: Kind::Unsaid,
            version: 0,
            recent: [EVERYTHING; HISTORY],
            source: None,
            destination: None,
            feedback: Vec::new(),
        }
    }
}

/// One rectangle covering a change's damage, buffer damage brought to surface
/// coordinates; everything if it said nothing.
fn covering(damage: &[Rect], buffer: &[Rect], of: &Current) -> Rect {
    let (turn, scale) = (of.turn(), of.scale);
    let size = of.buffer.map_or((0, 0), |b| (b.width, b.height));
    let down = |r: &Rect| {
        let r = match turn.is_normal() {
            true => *r,
            false => turn.upright_area(*r, size),
        };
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
            out.extend(old.map(Effect::dropping));
        }
        self.offset = add(self.offset, std::mem::take(&mut newer.offset));
        self.set_barrier |= std::mem::take(&mut newer.set_barrier);
        // It waits for its parent and for nothing else it asked to.
        newer.wait_barrier = false;
        newer.timestamp = None;
        self.asynchronous = newer.asynchronous.take().or(self.asynchronous);
        self.opacity = newer.opacity.take().or(self.opacity);
        self.kind = newer.kind.take().or(self.kind);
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
        self.blur = newer.blur.take().or_else(|| self.blur.take());
        // Content that never took effect is never shown.
        if newer.changes() {
            out.extend(self.feedback.drain(..).map(Effect::Unseen));
        }
        self.feedback.append(&mut newer.feedback);
        self.source = newer.source.take().or(self.source);
        self.destination = newer.destination.take().or(self.destination);
        append_damage(&mut self.damage, &mut newer.damage);
        append_damage(&mut self.buffer_damage, &mut newer.buffer_damage);
        self.frames.append(&mut newer.frames);
    }

    /// Counts the buffer attached as kept from now on.
    pub(crate) fn keep(&mut self, out: &mut Vec<Effect>) {
        let attached = self.attach.flatten().filter(|_| !self.kept);
        out.extend(attached.map(|a| Effect::Hold(a.buffer)));
        self.kept = true;
    }

    /// Moves this delta into effect. `held`: its buffer is already counted
    /// as kept, as a cached delta's is.
    pub(crate) fn apply(&mut self, held: bool, to: &mut Current, out: &mut Vec<Effect>) {
        let held = std::mem::take(&mut self.kept) || held;
        let (changes, redraws) = (self.changes(), self.redraws());
        if let Some(attach) = self.attach.take() {
            if !held {
                out.extend(attach.map(|a| Effect::Hold(a.buffer)));
            }
            let old = std::mem::replace(&mut to.buffer, attach);
            out.extend(old.map(Effect::dropping));
        }
        to.offset = add(to.offset, std::mem::take(&mut self.offset));
        // Waiting, if it had to, is done.
        self.wait_barrier = false;
        self.timestamp = None;
        to.asynchronous = self.asynchronous.take().unwrap_or(to.asynchronous);
        to.opacity = self.opacity.take().unwrap_or(to.opacity);
        to.kind = self.kind.take().unwrap_or(to.kind);
        if std::mem::take(&mut self.set_barrier) {
            to.barrier = Barrier::Set;
        }
        to.scale = self.scale.take().unwrap_or(to.scale);
        to.transform = self.transform.take().unwrap_or(to.transform);
        if std::mem::take(&mut self.opaque_set) {
            to.opaque.clone_from(&self.opaque);
        }
        if std::mem::take(&mut self.input_set) {
            to.input.clone_from(&self.input);
        }
        if let Some(blur) = self.blur.take() {
            to.blur = blur;
        }
        let resized = self.source.is_some() || self.destination.is_some();
        to.source = self.source.take().unwrap_or(to.source);
        to.destination = self.destination.take().unwrap_or(to.destination);
        if changes {
            // Under a viewport, buffer damage doesn't say where it shows.
            let viewed = to.source.is_some() || to.destination.is_some();
            let unclear = resized || (viewed && !self.buffer_damage.is_empty());
            let damage = match (redraws, unclear) {
                // Only fainter or less so: no pixel has to be taken in again.
                (false, _) => NOTHING,
                (true, true) => EVERYTHING,
                (true, false) => covering(&self.damage, &self.buffer_damage, to),
            };
            to.changed(damage);
            out.extend(to.feedback.drain(..).map(Effect::Unseen));
        }
        to.feedback.append(&mut self.feedback);
        append_damage(&mut to.damage, &mut self.damage);
        append_damage(&mut to.buffer_damage, &mut self.buffer_damage);
        to.frames.append(&mut self.frames);
    }

    /// Whether applying it changes what the surface shows.
    fn changes(&self) -> bool {
        self.opacity.is_some() || self.redraws()
    }

    /// Whether applying it changes the content itself, or where that shows.
    fn redraws(&self) -> bool {
        self.attach.is_some()
            || self.source.is_some()
            || self.destination.is_some()
            || !self.damage.is_empty()
            || !self.buffer_damage.is_empty()
    }

    /// Gives up a delta that was never committed.
    pub(crate) fn discard(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.frames.drain(..).map(Effect::Discard));
        out.extend(self.feedback.drain(..).map(Effect::Unseen));
    }

    /// Gives up a cached delta.
    pub(crate) fn drop_held(&mut self, out: &mut Vec<Effect>) {
        let held = self.attach.take().flatten();
        out.extend(held.map(Effect::dropping));
        self.discard(out);
    }
}

impl Current {
    pub(crate) fn drop_all(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.buffer.take().map(Effect::dropping));
        out.extend(self.frames.drain(..).map(Effect::Discard));
        out.extend(self.feedback.drain(..).map(Effect::Unseen));
    }
}
