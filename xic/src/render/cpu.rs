//! The CPU renderer: draws a scene into `XRGB8888` pixels, only where it is
//! told something changed, and works out where that is. Pure: memory in,
//! memory out. Blur is left to the GPU renderer.

use std::os::fd::BorrowedFd;

use layout::{Rect, Size};

use super::scene::{Content, Element, Scene, Shown, SurfaceKey, intersection};
use crate::server::ClientId;
use crate::server::Lent;
use crate::surface::dmabuf::Dmabuf;

mod damage;
mod effects;

pub(crate) use damage::add;
pub use damage::damage_between;
use damage::empty;
#[cfg(test)]
use damage::join;

/// More damaged rectangles than this are joined into one.
const MOST_RECTS: usize = 16;

/// Where the renderer gets clients' pixels from.
pub trait Pixels {
    /// Lays the pixels of a surface shown `size` large over `into`: its row
    /// `from.1`, from column `from.0`. Nothing for what is not there.
    fn row(&mut self, shown: &Shown, size: (i32, i32), from: (i32, i32), into: &mut [u32]);

    /// What a surface's buffer is, for a renderer that keeps textures.
    fn image(&mut self, _key: SurfaceKey) -> Option<Image> {
        None
    }

    /// Copies buffer pixels as they are, from `at`, into `into`; false when
    /// there are none to be had.
    fn read(&mut self, _key: SurfaceKey, _at: (i32, i32), _into: &mut [u32]) -> bool {
        false
    }

    /// The sealed shared memory a surface's buffer is in, for a renderer
    /// whose GPU can read it there.
    fn host(&self, _key: SurfaceKey) -> Option<Host<'_>> {
        None
    }

    /// The client that stands for many programs, for a renderer that gives
    /// each client a share of its textures.
    fn proxy(&self) -> Option<ClientId> {
        None
    }

    /// A renderer's frame copies from the surface's buffer: it is not given
    /// back to its client until `unpin`.
    fn pin(&mut self, _key: SurfaceKey) {}

    /// The frames that pinned buffers are done.
    fn unpin(&mut self) {}

    /// The dmabuf a surface shows, for a renderer that imports it.
    fn dmabuf(&self, _key: SurfaceKey) -> Option<&Dmabuf> {
        None
    }

    /// Lends the buffer a surface shows to a display that reads it where it
    /// is: it is not given back to its client until the loan is.
    fn lend(&mut self, _key: SurfaceKey) -> Option<Lent> {
        None
    }

    /// Whether a surface asks for its frames to be shown at once, tearing.
    fn tears(&self, _key: SurfaceKey) -> bool {
        false
    }

    /// What program a surface is of, for a log.
    fn app_of(&self, _key: SurfaceKey) -> &str {
        "?"
    }
}

/// Where a buffer is in its client's sealed pool.
pub struct Host<'a> {
    /// Names the pool's pages.
    pub pool: u64,
    pub file: BorrowedFd<'a>,
    /// Of the pool.
    pub length: usize,
    /// Of the buffer: where it starts, and its rows' distance, in bytes.
    pub offset: usize,
    pub stride: usize,
}

/// A client buffer's size in its own pixels, and whether its alpha counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub opaque: bool,
    /// A dmabuf, by its serial: sampled where it is, nothing copied.
    pub import: Option<u64>,
}

/// For a scene without clients.
pub struct NoPixels;

impl Pixels for NoPixels {
    fn row(&mut self, _: &Shown, _: (i32, i32), _: (i32, i32), _: &mut [u32]) {}
}

/// Pixels of a whole monitor, row after row.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub size: Size,
}

/// Fills `out` with the areas where `new` can differ from `old`; everything if
/// there is no old picture of the same size.
pub fn damage(old: Option<&Scene>, new: &Scene, out: &mut Vec<Rect>) {
    out.clear();
    let whole = Rect::new(0, 0, new.size.w, new.size.h);
    let Some(old) = old.filter(|o| o.size == new.size) else {
        out.push(whole);
        return;
    };
    damage_between(&old.elements, &new.elements, whole, out);
}

impl Canvas<'_> {
    /// Redraws the given areas of the scene.
    pub fn draw(&mut self, scene: &Scene, areas: &[Rect], pixels: &mut impl Pixels) {
        let whole = Rect::new(0, 0, self.size.w, self.size.h);
        for &area in areas {
            let area = intersection(area, whole);
            // Where no element is, there is black.
            self.fill(area, 0, 1.0);
            for element in &scene.elements {
                let seen = intersection(element.bounds(), area);
                match element.content {
                    Content::Surface(shown) => self.surface(element, shown, seen, pixels),
                    _ => self.element(element, seen),
                }
            }
        }
    }

    fn element(&mut self, element: &Element, area: Rect) {
        if empty(area) {
            return;
        }
        let rect = element.scaled();
        match element.content {
            Content::Fill => self.filled(element, area),
            Content::Border(width) if element.corner_radius > 0 => self.ring(element, width, area),
            Content::Border(width) => {
                for side in sides(rect, width) {
                    self.fill(intersection(side, area), element.colour, element.opacity);
                }
            }
            Content::Number(value) => digits(rect, value, |block| {
                self.fill(intersection(block, area), element.colour, element.opacity);
            }),
            Content::Gradient {
                width,
                middle,
                end,
                angle,
            } => self.gradient(element, width, (middle, end, angle), area),
            Content::Shadow { blur, offset } => self.shadow(element, (blur, offset), area),
            // Drawn by `surface`, which fetches its pixels; and no blur.
            Content::Surface(_) | Content::Backdrop(_) | Content::Frosted(_) => {}
        }
    }

    /// `area` must lie on the canvas.
    fn fill(&mut self, area: Rect, colour: u32, opacity: f32) {
        if empty(area) || opacity <= 0.0 {
            return;
        }
        let stride = self.size.w as usize;
        let (x, w) = (area.loc.x as usize, area.size.w as usize);
        for y in area.loc.y..area.bottom() {
            let start = y as usize * stride + x;
            let Some(row) = self.pixels.get_mut(start..start + w) else {
                return;
            };
            if opacity >= 1.0 {
                row.fill(colour);
            } else {
                let alpha = (opacity * 256.0) as u32;
                row.iter_mut().for_each(|p| *p = blend(*p, colour, alpha));
            }
        }
    }
}

/// `over` on `under`, with `alpha` out of 256.
fn blend(under: u32, over: u32, alpha: u32) -> u32 {
    let channel = |shift: u32| {
        let (u, o) = ((under >> shift) & 0xff, (over >> shift) & 0xff);
        ((o * alpha + u * (256 - alpha)) >> 8) << shift
    };
    channel(16) | channel(8) | channel(0)
}

pub(super) fn sides(rect: Rect, width: i32) -> [Rect; 4] {
    let (x, y, w, h) = (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h);
    let width = width.min(w).min(h);
    [
        Rect::new(x, y, w, width),
        Rect::new(x, y + h - width, w, width),
        Rect::new(x, y + width, width, h - 2 * width),
        Rect::new(x + w - width, y + width, width, h - 2 * width),
    ]
}

/// 3×5 block digits, one bit per block, top row first.
const DIGITS: [u16; 10] = [
    0b111_101_101_101_111,
    0b010_110_010_010_111,
    0b111_001_111_100_111,
    0b111_001_111_001_111,
    0b101_101_111_001_001,
    0b111_100_111_001_111,
    0b111_100_111_101_111,
    0b111_001_001_001_001,
    0b111_101_111_101_111,
    0b111_101_111_001_111,
];

/// The blocks of `value`, centred in `rect` and a third of its height.
pub(super) fn digits(rect: Rect, value: u32, mut block: impl FnMut(Rect)) {
    let count = value.checked_ilog10().unwrap_or(0) as i32 + 1;
    // A digit is 3 blocks wide, with one between digits.
    let wide = 4 * count - 1;
    let side = (rect.size.h / 15).min(rect.size.w / (wide + 2));
    if side <= 0 {
        return;
    }
    let left = rect.loc.x + (rect.size.w - wide * side) / 2;
    let top = rect.loc.y + (rect.size.h - 5 * side) / 2;
    let mut rest = value;
    for place in (0..count).rev() {
        let bits = DIGITS[(rest % 10) as usize];
        rest /= 10;
        for bit in 0..15 {
            if bits & (1 << (14 - bit)) != 0 {
                let x = left + (4 * place + bit % 3) * side;
                block(Rect::new(x, top + bit / 3 * side, side, side));
            }
        }
    }
}

#[cfg(test)]
mod tests;
