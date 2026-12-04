//! Which textures there should be and what must be copied into them: one per
//! surface on the screen, kept while it stays and updated only where its
//! client damaged it. Pure.

use layout::Rect;

use super::instances::Texture;
use crate::render::cpu::Image;
use crate::render::scene::{Content, Scene, Shown, SurfaceKey, intersection};
use crate::surface::HISTORY;

/// The most textures at once; the shader's array has this many places.
pub const SLOTS: u32 = 256;

/// What textures may cost. A client can claim a buffer of any size for
/// nothing (a sparse file), so what does not fit is simply not drawn.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The widest or highest texture.
    pub side: i32,
    /// Bytes of one texture, and of all of them.
    pub texture: u64,
    pub total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            side: 16384,
            // An 8K buffer is 127 MiB.
            texture: 128 << 20,
            total: 512 << 20,
        }
    }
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
    /// The texture could not be made: nothing until the buffer changes size.
    refused: bool,
}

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
    entries: Vec<Entry>,
}

/// What changed of a buffer between `from` and what is shown now.
fn changes(shown: Shown, from: u64, image: Image, mut each: impl FnMut(Rect)) {
    let whole = Rect::new(0, 0, image.width, image.height);
    let behind = shown.version.checked_sub(from);
    let Some(behind) = behind.filter(|&b| b <= HISTORY as u64) else {
        return each(whole);
    };
    let scale = shown.scale.max(1);
    for r in shown.recent.into_iter().take(behind as usize) {
        let scaled = Rect::new(
            r.loc.x.saturating_mul(scale),
            r.loc.y.saturating_mul(scale),
            r.size.w.saturating_mul(scale),
            r.size.h.saturating_mul(scale),
        );
        let area = intersection(scaled, whole);
        if area.size.w > 0 && area.size.h > 0 {
            each(area);
        }
    }
}

impl Cache {
    pub fn new(limits: Limits) -> Self {
        Cache {
            limits,
            entries: Vec::new(),
        }
    }

    /// Works out the textures for `scene`: appends the copies to make to
    /// `uploads` and the slots whose textures can go to `dropped`.
    pub fn plan(
        &mut self,
        scene: &Scene,
        mut image: impl FnMut(SurfaceKey) -> Option<Image>,
        uploads: &mut Vec<Upload>,
        dropped: &mut Vec<u32>,
    ) {
        self.entries.iter_mut().for_each(|e| e.seen = false);
        for element in &scene.elements {
            let Content::Surface(shown) = element.content else {
                continue;
            };
            let Some(found) = image(shown.key).filter(|i| i.width > 0 && i.height > 0) else {
                continue;
            };
            self.surface(shown, found, uploads, dropped);
        }
        self.entries.retain(|entry| {
            if !entry.seen {
                dropped.push(entry.slot);
            }
            entry.seen
        });
    }

    fn surface(
        &mut self,
        shown: Shown,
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
        if let Some(at) = self.entries.iter().position(|e| e.key == shown.key) {
            let entry = &mut self.entries[at];
            if entry.image == image {
                entry.seen = true;
                if entry.version != shown.version && !entry.refused {
                    changes(shown, entry.version, image, |a| {
                        upload(entry.slot, a, false)
                    });
                    entry.version = shown.version;
                }
                return;
            }
            // Another size or kind of buffer: a new texture.
            dropped.push(entry.slot);
            self.entries.swap_remove(at);
        }
        if !self.fits(image) {
            return;
        }
        let taken = |slot: &u32| self.entries.iter().any(|e| e.slot == *slot);
        let Some(slot) = (0..SLOTS).find(|s| !taken(s)) else {
            return;
        };
        upload(slot, whole, true);
        self.entries.push(Entry {
            key: shown.key,
            slot,
            image,
            version: shown.version,
            seen: true,
            refused: false,
        });
    }

    /// Whether one more texture of `image` is within the limits.
    fn fits(&self, image: Image) -> bool {
        let limits = self.limits;
        let held = self.entries.iter().filter(|e| !e.refused);
        let used: u64 = held.map(|e| bytes(e.image)).sum();
        image.width <= limits.side
            && image.height <= limits.side
            && bytes(image) <= limits.texture
            && used + bytes(image) <= limits.total
    }

    /// The texture of a slot could not be made.
    pub fn refuse(&mut self, slot: u32) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.slot == slot) {
            entry.refused = true;
        }
    }

    pub fn texture(&self, key: SurfaceKey) -> Option<Texture> {
        let entry = self.entries.iter().find(|e| e.key == key && !e.refused)?;
        Some(Texture {
            slot: entry.slot,
            opaque: entry.image.opaque,
        })
    }

    /// Forgets everything, when the textures are gone.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests;
