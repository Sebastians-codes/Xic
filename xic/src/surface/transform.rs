//! `wl_surface.set_buffer_transform`: how a client turned or mirrored what it
//! put in its buffer. The surface is the buffer with that undone: "upright",
//! the space in which buffer scale and viewport then apply. Each of the eight
//! is up to two mirrorings of upright pixels and then a swap of the axes,
//! which is also how both renderers apply it.

use super::region::Rect;

const MIRROR_X: u8 = 1;
const MIRROR_Y: u8 = 2;
const SWAP: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transform(u8);

impl Transform {
    /// From a `wl_output.transform` value; the unknown ones are refused
    /// before they get here.
    pub fn from_wire(value: i32) -> Self {
        const ALL: [u8; 8] = [
            0,
            MIRROR_X | SWAP,
            MIRROR_X | MIRROR_Y,
            MIRROR_Y | SWAP,
            MIRROR_X,
            SWAP,
            MIRROR_Y,
            MIRROR_X | MIRROR_Y | SWAP,
        ];
        let found = usize::try_from(value).ok().and_then(|i| ALL.get(i));
        Transform(found.copied().unwrap_or(0))
    }

    pub fn is_normal(self) -> bool {
        self.0 == 0
    }

    /// Whether the buffer's rows are the surface's columns.
    pub fn swaps(self) -> bool {
        self.0 & SWAP != 0
    }

    /// For a shader: mirror x (1), mirror y (2), then swap (4).
    pub fn bits(self) -> u32 {
        u32::from(self.0)
    }

    /// The upright size of a buffer of this size, or the buffer size of an
    /// upright one: the same exchange.
    pub fn turned(self, (width, height): (i32, i32)) -> (i32, i32) {
        match self.swaps() {
            true => (height, width),
            false => (width, height),
        }
    }

    /// The buffer pixel that upright pixel `at` of an upright picture of size
    /// `upright` comes from; `at` lies within it.
    pub fn texel(self, at: (i32, i32), upright: (i32, i32)) -> (i32, i32) {
        let x = match self.0 & MIRROR_X {
            0 => at.0,
            _ => upright.0 - 1 - at.0,
        };
        let y = match self.0 & MIRROR_Y {
            0 => at.1,
            _ => upright.1 - 1 - at.1,
        };
        self.turned((x, y))
    }

    /// Where in the upright picture the pixels of a buffer area are; the
    /// buffer is `buffer` large, and what lies outside it is cut off.
    pub fn upright_area(self, area: Rect, buffer: (i32, i32)) -> Rect {
        let area = within(area, buffer);
        let turned = match self.swaps() {
            true => Rect::new(area.y, area.x, area.height, area.width),
            false => area,
        };
        self.mirrored(turned, self.turned(buffer))
    }

    /// The buffer area holding an area of an upright picture of size
    /// `upright`.
    pub fn buffer_area(self, area: Rect, upright: (i32, i32)) -> Rect {
        let area = self.mirrored(within(area, upright), upright);
        match self.swaps() {
            true => Rect::new(area.y, area.x, area.height, area.width),
            false => area,
        }
    }

    /// An upright area mirrored as this transform mirrors; its own reverse.
    fn mirrored(self, area: Rect, upright: (i32, i32)) -> Rect {
        let x = match self.0 & MIRROR_X {
            0 => area.x,
            _ => upright.0 - area.x - area.width,
        };
        let y = match self.0 & MIRROR_Y {
            0 => area.y,
            _ => upright.1 - area.y - area.height,
        };
        Rect::new(x, y, area.width, area.height)
    }
}

/// The part of `area` on a picture of this size.
fn within(area: Rect, (width, height): (i32, i32)) -> Rect {
    let x = area.x.clamp(0, width.max(0));
    let y = area.y.clamp(0, height.max(0));
    let right = area.x.saturating_add(area.width).clamp(x, width.max(0));
    let bottom = area.y.saturating_add(area.height).clamp(y, height.max(0));
    Rect::new(x, y, right - x, bottom - y)
}

#[cfg(test)]
mod tests;
