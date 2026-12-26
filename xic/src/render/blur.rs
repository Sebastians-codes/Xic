//! Blur behind surfaces that ask for it and windows made faint: its settings,
//! and which blurred pictures a frame has to make anew. Each surface's blur is
//! of the area around what it asked for, or all of a faint window, made once
//! and kept until something that lies under it, or the area itself, changes. Those seen through to the wallpaper
//! share one picture of that. Pure; the pictures are the GPU renderer's.

use layout::Rect;

use super::cpu;
use super::scene::{Backdrop, Content, Element, Frosted, Scene, SurfaceKey, intersection};
use crate::config;
use crate::server::Handle;

/// How strong the blur is, and whether there is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blur {
    pub on: bool,
    /// Halvings of the picture on the way down, and doublings back.
    pub passes: i32,
    /// How far apart each pass samples, in pixels of its picture.
    pub offset: i32,
    /// The brightest the blurred picture gets, in percent; 100 leaves it.
    pub ceiling: i32,
}

impl Default for Blur {
    fn default() -> Self {
        Blur {
            on: true,
            passes: config::BLUR_PASSES,
            offset: config::BLUR_OFFSET,
            ceiling: config::BLUR_CEILING,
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
    pub backdrop: Backdrop,
    /// The first element of this backdrop in the scene.
    pub at: usize,
}

/// What is kept from the frame before.
#[derive(Debug, Default)]
pub struct Blurs {
    /// The scene the kept pictures show.
    last: Scene,
    /// Reused: damage under one backdrop.
    under: Vec<Rect>,
}

/// What the wallpaper's picture is kept under: a name no client's surface
/// has.
pub fn wallpaper() -> SurfaceKey {
    SurfaceKey {
        client: Handle::made(u32::MAX),
        surface: Handle::made(u32::MAX - 1),
    }
}

/// The backdrops in a scene, bottom first: the wallpaper's, if a piece is cut
/// from it, then each surface's; and how many elements lie under each.
pub fn backdrops(scene: &Scene) -> impl Iterator<Item = (usize, Backdrop)> {
    let of_wallpaper = frosted(scene).next().map(|(of, _)| {
        let (key, area) = (wallpaper(), of.monitor);
        let (count, blur) = (scene.wallpaper.min(scene.elements.len()), of.blur);
        (count, Backdrop { key, area, blur })
    });
    of_wallpaper.into_iter().chain(of_surfaces(scene))
}

/// The pieces cut from the wallpaper's picture, and where they show.
fn frosted(scene: &Scene) -> impl Iterator<Item = (Frosted, Rect)> {
    scene.elements.iter().filter_map(|e| match e.content {
        Content::Frosted(of) => Some((of, e.bounds())),
        _ => None,
    })
}

fn of_surfaces(scene: &Scene) -> impl Iterator<Item = (usize, Backdrop)> {
    let elements = scene.elements.iter().enumerate();
    elements.filter_map(|(at, element)| {
        let Content::Backdrop(backdrop) = element.content else {
            return None;
        };
        // Its further pieces follow it and share the picture.
        let before = at.checked_sub(1).map(|i| scene.elements[i].content);
        (before != Some(element.content)).then_some((at, backdrop))
    })
}

/// `area` and `by` pixels around it.
pub fn grown(area: Rect, by: i32) -> Rect {
    Rect::new(
        area.loc.x.saturating_sub(by),
        area.loc.y.saturating_sub(by),
        area.size.w.saturating_add(by.saturating_mul(2)),
        area.size.h.saturating_add(by.saturating_mul(2)),
    )
}

/// Where a backdrop's picture is seen.
fn shows(scene: &Scene, of: Backdrop, mut at: impl FnMut(Rect)) {
    match of.key == wallpaper() {
        true => frosted(scene).for_each(|(_, area)| at(area)),
        false => at(of.area),
    }
}

fn meet(a: Rect, b: Rect) -> bool {
    let both = intersection(a, b).size;
    both.w > 0 && both.h > 0
}

/// Reused for every frame by whoever spreads damage.
#[derive(Debug, Default)]
pub struct Spread {
    /// Damage under one backdrop.
    under: Vec<Rect>,
    /// The areas whose pictures change, bottom first.
    remade: Vec<Rect>,
}

impl Spread {
    /// Adds to the damage between `old` and `scene` the areas of the blurs
    /// whose pictures that changes: a change under one, within its reach,
    /// shows all over its area. What changes over a blur leaves its picture,
    /// and is damage only where it is. Without an old picture of the same
    /// size the damage is everything already.
    pub fn spread(&mut self, old: Option<&Scene>, scene: &Scene, damage: &mut Vec<Rect>) {
        let Some(old) = old.filter(|o| o.size == scene.size) else {
            return;
        };
        let screen = Rect::new(0, 0, scene.size.w, scene.size.h);
        self.remade.clear();
        // Bottom first: a picture changed is a change under those over it.
        for (at, backdrop) in backdrops(scene) {
            let reached = grown(backdrop.area, backdrop.blur.reach());
            let was = backdrops(old).find(|&(_, k)| k == backdrop);
            let stale = was.is_none_or(|(was, _)| {
                let below = self.remade.iter().any(|&r| meet(r, reached));
                let (old, new) = (&old.elements[..was], &scene.elements[..at]);
                below || changed(old, new, screen, reached, &mut self.under)
            });
            if stale {
                let from = self.remade.len();
                shows(scene, backdrop, |area| self.remade.push(area));
                for &area in &self.remade[from..] {
                    cpu::add(damage, intersection(area, screen));
                }
            }
        }
    }
}

impl Blurs {
    /// Fills `work` with the pictures `scene` needs made anew, bottom first:
    /// those not `held` any more, and those something changed under. A frame
    /// in which nothing under a backdrop changed gets none.
    pub fn plan(&mut self, scene: &Scene, held: impl Fn(Backdrop) -> bool, work: &mut Vec<Work>) {
        work.clear();
        let screen = Rect::new(0, 0, scene.size.w, scene.size.h);
        let same = self.last.size == scene.size;
        for (at, backdrop) in backdrops(scene) {
            let was = backdrops(&self.last).find(|&(_, k)| same && k == backdrop);
            let kept = was.filter(|_| held(backdrop));
            let reached = grown(backdrop.area, backdrop.blur.reach());
            let stale = match kept {
                None => true,
                Some((was, _)) => {
                    // A picture below made anew changes what this one saw.
                    let mut below = false;
                    for made in work.iter() {
                        shows(scene, made.backdrop, |area| below |= meet(area, reached));
                    }
                    let (old, new) = (&self.last.elements[..was], &scene.elements[..at]);
                    below || changed(old, new, screen, reached, &mut self.under)
                }
            };
            if stale {
                work.push(Work { backdrop, at });
            }
        }
        self.last.copy_from(scene);
    }

    /// Forgets every picture: the next frame makes them all.
    pub fn forget(&mut self) {
        self.last.elements.clear();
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
