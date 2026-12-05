//! Blur behind surfaces that ask for it: its settings, and which blurred
//! pictures a frame has to make anew. Each surface's blur is of the area
//! around what it asked for, made once and kept until something that lies
//! under it, or the area itself, changes. Pure; the pictures are the GPU
//! renderer's.

use layout::Rect;

use super::cpu;
use super::scene::{Content, Element, Scene, SurfaceKey, intersection};
use crate::config;

/// How strong the blur is, and whether there is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blur {
    pub on: bool,
    /// Halvings of the picture on the way down, and doublings back.
    pub passes: i32,
    /// How far apart each pass samples, in pixels of its picture.
    pub offset: i32,
}

impl Default for Blur {
    fn default() -> Self {
        Blur {
            on: true,
            passes: config::BLUR_PASSES,
            offset: config::BLUR_OFFSET,
        }
    }
}

impl Blur {
    /// How far a pixel's blur reaches: a change this near an area changes
    /// what shows in it. Each pass samples `offset` of its own pixels, twice
    /// as large as the pass before, on the way down and again back up.
    pub fn reach(&self) -> i32 {
        let passes = self.passes.clamp(0, 16);
        self.offset.max(0).saturating_mul(2 << passes)
    }
}

/// A blurred picture to make: of what lies under the elements from `at` on,
/// over `area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub key: SurfaceKey,
    /// The first element of this backdrop in the scene.
    pub at: usize,
    pub area: Rect,
}

/// What is kept from the frame before.
#[derive(Debug, Default)]
pub struct Blurs {
    /// The scene the kept pictures show.
    last: Scene,
    blur: Option<Blur>,
    /// Reused: damage under one backdrop.
    under: Vec<Rect>,
}

/// Each surface's backdrop in a scene: where its first element is, and the
/// area its picture covers.
fn backdrops(scene: &Scene) -> impl Iterator<Item = (usize, SurfaceKey, Rect)> {
    let elements = scene.elements.iter().enumerate();
    elements.filter_map(|(at, element)| {
        let Content::Backdrop(backdrop) = element.content else {
            return None;
        };
        // Its further pieces follow it and share the picture.
        let before = at.checked_sub(1).map(|i| scene.elements[i].content);
        (before != Some(element.content)).then_some((at, backdrop.key, backdrop.area))
    })
}

fn grown(area: Rect, by: i32) -> Rect {
    Rect::new(
        area.loc.x.saturating_sub(by),
        area.loc.y.saturating_sub(by),
        area.size.w.saturating_add(by.saturating_mul(2)),
        area.size.h.saturating_add(by.saturating_mul(2)),
    )
}

fn meet(a: Rect, b: Rect) -> bool {
    let both = intersection(a, b).size;
    both.w > 0 && both.h > 0
}

impl Blurs {
    /// Fills `work` with the pictures `scene` needs made anew, bottom first,
    /// and adds to `damage` what each of them changes on the monitor. A frame
    /// in which nothing under a backdrop changed gets neither.
    pub fn plan(
        &mut self,
        scene: &Scene,
        blur: Blur,
        work: &mut Vec<Work>,
        damage: &mut Vec<Rect>,
    ) {
        work.clear();
        let same = self.blur == Some(blur) && self.last.size == scene.size;
        let screen = Rect::new(0, 0, scene.size.w, scene.size.h);
        for (at, key, area) in backdrops(scene) {
            let kept = backdrops(&self.last).find(|&(_, k, a)| same && k == key && a == area);
            let reached = grown(area, blur.reach());
            let stale = match kept {
                None => true,
                Some((was, ..)) => {
                    // A picture below made anew changes what this one saw.
                    let below = work.iter().any(|w| meet(w.area, reached));
                    let (old, new) = (&self.last.elements[..was], &scene.elements[..at]);
                    below || changed(old, new, screen, reached, &mut self.under)
                }
            };
            if stale {
                work.push(Work { key, at, area });
                damage.push(intersection(area, screen));
            }
        }
        self.last.copy_from(scene);
        self.blur = Some(blur);
    }

    /// Forgets every picture: the next frame makes them all.
    pub fn forget(&mut self) {
        self.blur = None;
    }
}

/// Whether what lies under changed within `area`; `damage` is room to work.
fn changed(
    old: &[Element],
    new: &[Element],
    screen: Rect,
    area: Rect,
    damage: &mut Vec<Rect>,
) -> bool {
    cpu::damage_between(old, new, screen, damage);
    damage.iter().any(|&r| meet(r, area))
}

#[cfg(test)]
mod tests;
