//! The pointer as a cursor plane's picture, or what lies over a game as an
//! overlay plane's: the elements laid into a buffer of the plane's size, premultiplied alpha and all. Pure: pixels come from
//! whoever has them.

use layout::{Rect, Size};

use crate::render::cpu::{Image, Pixels};
use crate::render::round;
use crate::render::scene::{Content, Element, Shown, intersection};

/// A wider buffer than this is not for a small plane.
const WIDEST: i32 = 1024;

#[derive(Default)]
pub struct Sprite {
    /// The plane's, in pixels.
    size: (i32, i32),
    /// Row after row, `ARGB8888`.
    pixels: Vec<u32>,
    /// The elements the picture is of, about its corner.
    of: Vec<Element>,
    /// Reused for every picture.
    next: Vec<Element>,
    row: Vec<u32>,
}

/// What a picture came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Where its corner lies on the monitor.
    pub at: (i32, i32),
    /// It looks other than the last one.
    pub redrawn: bool,
}

/// Drawn over what lies under as it is, but for rounded corners, from a buffer the right way up.
fn plain(element: &Element) -> Option<Shown> {
    let Content::Surface(shown) = element.content else {
        return None;
    };
    let whole = element
        .clip
        .is_none_or(|c| intersection(c, element.rect) == element.rect);
    let unchanged = element.scale == 1.0 && element.opacity >= 1.0;
    (whole && unchanged && shown.transform.is_normal()).then_some(shown)
}

/// The rectangle around all of `elements`.
fn around(elements: &[Element]) -> Option<Rect> {
    let mut rects = elements.iter().map(|e| e.rect);
    let first = rects.next()?;
    Some(rects.fold(first, |a, b| {
        let (x, y) = (a.loc.x.min(b.loc.x), a.loc.y.min(b.loc.y));
        let w = a.right().max(b.right()).saturating_sub(x);
        let h = a.bottom().max(b.bottom()).saturating_sub(y);
        Rect::new(x, y, w, h)
    }))
}

/// Premultiplied `over` on `under`, alpha and all.
fn blend(under: u32, over: u32) -> u32 {
    let rest = 255 - (over >> 24);
    let channel = |shift: u32| {
        let (u, o) = ((under >> shift) & 0xff, (over >> shift) & 0xff);
        (o + (u * rest + 127) / 255).min(255) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// A premultiplied pixel of which only `part` is there.
fn faded(pixel: u32, part: f32) -> u32 {
    let channel = |shift: u32| {
        let value = ((pixel >> shift) & 0xff) as f32 * part;
        (value.round() as u32) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

impl Sprite {
    pub fn new(size: (u32, u32)) -> Self {
        let side = |v: u32| i32::try_from(v).unwrap_or(0).clamp(0, WIDEST);
        let size = (side(size.0), side(size.1));
        Sprite {
            size,
            pixels: vec![0; (size.0 * size.1) as usize],
            ..Sprite::default()
        }
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Makes the picture of `elements`, a monitor's pointer, back to front;
    /// `None` if a plane cannot show it: too large, drawn in some way of its
    /// own, or in a buffer the CPU cannot read.
    pub fn draw(&mut self, elements: &[Element], pixels: &mut impl Pixels) -> Option<Placed> {
        let bounds = around(elements)?;
        let Size { w, h } = bounds.size;
        if w > self.size.0 || h > self.size.1 {
            return None;
        }
        let mut next = std::mem::take(&mut self.next);
        next.clear();
        next.extend_from_slice(elements);
        for element in &mut next {
            element.rect.loc.x -= bounds.loc.x;
            element.rect.loc.y -= bounds.loc.y;
            element.clip = None;
        }
        let at = (bounds.loc.x, bounds.loc.y);
        let redrawn = next != self.of;
        let drawn = elements.iter().all(|e| plain(e).is_some());
        let drawn = drawn && (!redrawn || self.paint(&next, pixels));
        // A picture half made is none: the next one is made whole.
        match drawn {
            true => std::mem::swap(&mut self.of, &mut next),
            false => self.of.clear(),
        }
        self.next = next;
        drawn.then_some(Placed { at, redrawn })
    }

    fn paint(&mut self, elements: &[Element], pixels: &mut impl Pixels) -> bool {
        self.pixels.fill(0);
        elements.iter().all(|element| {
            let Some(shown) = plain(element) else {
                return false;
            };
            let found = pixels.image(shown.key);
            let found = found.filter(|i| i.import.is_none() && (1..=WIDEST).contains(&i.width));
            found.is_some_and(|image| self.lay(element, shown, image, pixels))
        })
    }

    /// Lays one surface over the picture where it lies; false if its pixels are
    /// gone.
    fn lay(
        &mut self,
        element: &Element,
        shown: Shown,
        image: Image,
        pixels: &mut impl Pixels,
    ) -> bool {
        let (rect, radius) = (element.rect, element.corner_radius);
        let sampling = shown.sampling((rect.size.w, rect.size.h));
        let within = |axis: usize, at: i32, most: i32| {
            let pixel = sampling.position(axis, at) >> 16;
            pixel.min(most.max(1) as u64 - 1) as i32
        };
        self.row.resize(image.width as usize, 0);
        let mut read = None;
        let solid = if image.opaque { 0xff00_0000 } else { 0 };
        for y in 0..rect.size.h {
            let from = within(1, y, image.height);
            if read.replace(from) != Some(from) && !pixels.read(shown.key, (0, from), &mut self.row)
            {
                return false;
            }
            let start = ((rect.loc.y + y) * self.size.0 + rect.loc.x) as usize;
            let Some(under) = self.pixels.get_mut(start..start + rect.size.w as usize) else {
                return false;
            };
            let corners = round::corners_in(rect, radius, rect.loc.y + y);
            for (x, under) in (0..).zip(under) {
                let mut over = self.row[within(0, x, image.width) as usize] | solid;
                if x < corners || x >= rect.size.w - corners {
                    let part = round::coverage(rect, radius, rect.loc.x + x, rect.loc.y + y);
                    over = faded(over, part);
                }
                *under = blend(*under, over);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
