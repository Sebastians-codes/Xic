//! Which textures there should be and what must be copied into them: one per
//! surface on the screen, kept while it stays and updated only where its
//! client damaged it. Pure.

use layout::Rect;

use super::instances::Texture;
use crate::render::cpu::Image;
use crate::render::scene::{Content, Scene, Shown, SurfaceKey, intersection};
use crate::server::ClientId;
use crate::surface::{HISTORY, Rect as Area};

/// The most textures at once; the shader's array has this many places.
pub const SLOTS: u32 = 256;
/// The last of those places are for blurred pictures, not clients' buffers.
pub const BLURRED: u32 = 16;
/// Those before them are for pictures the renderer keeps (`kept.rs`), from
/// `OWN` on: a monitor's and a window's. The ones ahead are the clients'.
pub const KEPT: u32 = 2;
pub const OWN: u32 = SLOTS - BLURRED - KEPT;

/// What textures may cost. A client can claim a buffer of any size for
/// nothing (a sparse file), so what does not fit is simply not drawn; and one
/// client may take only a part of what all share, to leave the others theirs.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The widest or highest texture.
    pub side: i32,
    /// Bytes of one texture, and of all of them.
    pub texture: u64,
    pub total: u64,
    /// What one client's may take of that, and what the one's that stands
    /// for many programs: X11's satellite.
    pub client: Share,
    pub proxy: Share,
}

/// One client's part of the textures.
#[derive(Clone, Copy, Debug)]
pub struct Share {
    /// Bytes of all of its copied textures.
    pub bytes: u64,
    /// The places in the array they may have, imported buffers' too.
    pub places: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            side: 16384,
            // An 8K buffer is 127 MiB.
            texture: 128 << 20,
            total: 512 << 20,
            // Two 8K buffers, and three quarters of the places.
            client: Share {
                bytes: 256 << 20,
                places: 180,
            },
            // All but one largest texture's room, and 32 places.
            proxy: Share {
                bytes: 384 << 20,
                places: OWN - 32,
            },
        }
    }
}

fn bit(monitor: u32) -> u32 {
    1_u32.checked_shl(monitor).unwrap_or(0)
}

fn bytes(image: Image) -> u64 {
    u64::from(image.width.unsigned_abs()) * u64::from(image.height.unsigned_abs()) * 4
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    key: SurfaceKey,
    slot: u32,
    image: Image,
    version: u64,
    /// Seen in the frame being planned.
    seen: bool,
    /// The monitors whose latest frame showed it, a bit each.
    shown_on: u32,
    /// The monitor that showed it last.
    home: u32,
    /// The texture could not be made: nothing until the buffer changes size.
    refused: bool,
    /// Its content could not be copied: all of it is copied next time.
    stale: bool,
    /// Frames since an imported buffer was last shown.
    unseen: u32,
}

/// How many frames an imported buffer's texture is kept while its surface
/// shows another: clients draw into a few in turn.
const KEPT_UNSEEN: u32 = 16;

/// Pixels to copy from a surface's buffer into its texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Upload {
    pub key: SurfaceKey,
    pub slot: u32,
    pub image: Image,
    /// In buffer pixels, within the image.
    pub area: Rect,
    /// The texture has to be made first.
    pub create: bool,
}

#[derive(Debug, Default)]
pub struct Cache {
    pub limits: Limits,
    /// The client that stands for many programs, if one is connected.
    pub proxy: Option<ClientId>,
    entries: Vec<Entry>,
    /// The slot each surface of the frame planned shows: several may show one
    /// imported buffer. Reused.
    shows: Vec<(SurfaceKey, u32)>,
}

/// What changed of the buffer of a surface shown `size` large, between
/// version `from` and what is shown now.
fn changes(shown: Shown, size: (i32, i32), from: u64, image: Image, mut each: impl FnMut(Rect)) {
    let whole = Rect::new(0, 0, image.width, image.height);
    let behind = shown.version.checked_sub(from);
    let Some(behind) = behind.filter(|&b| b <= HISTORY as u64) else {
        return each(whole);
    };
    let sampling = shown.sampling(size);
    let turn = shown.transform;
    let upright = turn.turned((image.width, image.height));
    let all = Rect::new(0, 0, upright.0, upright.1);
    for r in shown.recent.into_iter().take(behind as usize) {
        // From the texel under its first pixel to the one past its last.
        let span = |axis: usize, from: i32, to: i32| {
            let start = sampling.position(axis, from) >> 16;
            let end = sampling.position(axis, to).div_ceil(1 << 16);
            let narrow = |v: u64| i32::try_from(v).unwrap_or(i32::MAX);
            (narrow(start), narrow(end.saturating_sub(start)))
        };
        let (x, w) = span(0, r.loc.x, r.right());
        let (y, h) = span(1, r.loc.y, r.bottom());
        let area = intersection(Rect::new(x, y, w, h), all);
        if area.size.w > 0 && area.size.h > 0 {
            let area = Area::new(area.loc.x, area.loc.y, area.size.w, area.size.h);
            let held = turn.buffer_area(area, upright);
            each(Rect::new(held.x, held.y, held.width, held.height));
        }
    }
}

impl Cache {
    pub fn new(limits: Limits) -> Self {
        Cache {
            limits,
            proxy: None,
            entries: Vec::new(),
            shows: Vec::new(),
        }
    }

    /// Monitor `monitor` shows nothing any more.
    pub fn leave(&mut self, monitor: u32) {
        let others = !bit(monitor);
        self.entries.iter_mut().for_each(|e| e.shown_on &= others);
    }

    /// Works out the textures for `scene`, a frame of monitor `monitor`:
    /// appends the copies to make to `uploads` and the slots whose textures
    /// can go to `dropped`. What another monitor shows is kept.
    pub fn plan(
        &mut self,
        scene: &Scene,
        monitor: u32,
        mut image: impl FnMut(SurfaceKey) -> Option<Image>,
        uploads: &mut Vec<Upload>,
        dropped: &mut Vec<u32>,
    ) {
        self.entries.iter_mut().for_each(|e| e.seen = false);
        self.shows.clear();
        for element in &scene.elements {
            let Content::Surface(shown) = element.content else {
                continue;
            };
            let Some(found) = image(shown.key).filter(|i| i.width > 0 && i.height > 0) else {
                continue;
            };
            let size = (element.rect.size.w, element.rect.size.h);
            self.surface(shown, size, found, uploads, dropped);
        }
        self.entries.retain_mut(|entry| {
            if entry.seen {
                (entry.unseen, entry.home) = (0, monitor);
                entry.shown_on |= bit(monitor);
            } else {
                entry.shown_on &= !bit(monitor);
                // Counted in the frames of whoever showed it last.
                entry.unseen += u32::from(entry.home == monitor);
            }
            let rotating = entry.image.import.is_some() && entry.unseen <= KEPT_UNSEEN;
            let kept = entry.shown_on != 0 || rotating;
            if !kept {
                dropped.push(entry.slot);
            }
            kept
        });
    }

    fn surface(
        &mut self,
        shown: Shown,
        size: (i32, i32),
        image: Image,
        uploads: &mut Vec<Upload>,
        dropped: &mut Vec<u32>,
    ) {
        let mut upload = |slot, area, create| {
            uploads.push(Upload {
                key: shown.key,
                slot,
                image,
                area,
                create,
            });
        };
        let whole = Rect::new(0, 0, image.width, image.height);
        // An imported buffer has a texture of its own; a copied one belongs
        // to its surface.
        let same = |e: &Entry| match image.import {
            Some(_) => e.image.import == image.import,
            None => e.image.import.is_none() && e.key == shown.key,
        };
        if let Some(at) = self.entries.iter().position(same) {
            let entry = &mut self.entries[at];
            if entry.image == image {
                (entry.key, entry.seen) = (shown.key, true);
                self.shows.push((shown.key, entry.slot));
                if image.import.is_some() || entry.refused {
                    return;
                }
                if entry.stale {
                    upload(entry.slot, whole, false);
                } else if entry.version != shown.version {
                    changes(shown, size, entry.version, image, |a| {
                        upload(entry.slot, a, false)
                    });
                }
                (entry.version, entry.stale) = (shown.version, false);
                return;
            }
            // Another size or kind of buffer: a new texture.
            dropped.push(entry.slot);
            self.entries.swap_remove(at);
        }
        if !self.fits(shown.key.client, image) {
            return;
        }
        let taken = |slot: &u32| self.entries.iter().any(|e| e.slot == *slot);
        let Some(slot) = (0..OWN).find(|s| !taken(s)) else {
            return;
        };
        upload(slot, whole, true);
        self.shows.push((shown.key, slot));
        self.entries.push(Entry {
            key: shown.key,
            slot,
            image,
            version: shown.version,
            seen: true,
            shown_on: 0,
            home: 0,
            refused: false,
            stale: false,
            unseen: 0,
        });
    }

    /// Whether one more texture of `image` for `client` is within the limits.
    fn fits(&self, client: ClientId, image: Image) -> bool {
        let limits = self.limits;
        let share = match self.proxy == Some(client) {
            true => limits.proxy,
            false => limits.client,
        };
        let (mut all, mut theirs, mut places) = (0, 0, 0);
        for entry in &self.entries {
            let own = entry.key.client == client;
            places += u32::from(own);
            // Imported buffers take none of our memory, nor does a texture
            // that could not be made.
            if !entry.refused && entry.image.import.is_none() {
                all += bytes(entry.image);
                theirs += if own { bytes(entry.image) } else { 0 };
            }
        }
        let size = bytes(image);
        image.width <= limits.side
            && image.height <= limits.side
            && places < share.places
            && (image.import.is_some()
                || size <= limits.texture
                    && theirs + size <= share.bytes
                    && all + size <= limits.total)
    }

    /// An upload could not be made this time: it is tried again, without
    /// giving up on the surface.
    pub fn retry(&mut self, upload: &Upload) {
        let found = self.entries.iter().position(|e| e.slot == upload.slot);
        let Some(at) = found else {
            return;
        };
        match upload.create {
            true => drop(self.entries.swap_remove(at)),
            false => self.entries[at].stale = true,
        }
    }

    /// The slots of the imported buffers in the frame planned.
    pub fn imported(&self) -> impl Iterator<Item = u32> {
        let shown = self.entries.iter().filter(|e| e.seen && !e.refused);
        shown.filter(|e| e.image.import.is_some()).map(|e| e.slot)
    }

    /// The texture of a slot could not be made.
    pub fn refuse(&mut self, slot: u32) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.slot == slot) {
            entry.refused = true;
        }
    }

    pub fn texture(&self, key: SurfaceKey) -> Option<Texture> {
        let slot = self.shows.iter().find(|s| s.0 == key)?.1;
        let current = |e: &&Entry| e.slot == slot && e.seen && !e.refused;
        let entry = self.entries.iter().find(current)?;
        Some(Texture {
            slot: entry.slot,
            opaque: entry.image.opaque,
        })
    }

    /// Forgets everything, when the textures are gone.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.shows.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests;
