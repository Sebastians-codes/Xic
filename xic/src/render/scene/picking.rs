//! What a monitor shows while a screenshot is picked: its frozen picture
//! dimmed, what is marked at full brightness with a line around it, and the
//! size of a region beside it. In the monitor's own pixels.

use layout::{Rect, Size};

use super::{Content, Element, Scene, Shown};
use crate::render::glyphs;
use crate::render::scale::physical;

/// How much of the picture's light the dimming takes.
const DIM: f32 = 0.5;
/// Behind the size: nearly black, a little seen through.
const PANEL: (u32, f32) = (0x0014_141b, 0.88);

/// In logical pixels: the line around what is marked, the one around
/// that, how far the size keeps
/// from it, how high its digits are, and the room around them.
const LINE: i32 = 2;
const EDGE: i32 = 1;
const APART: i32 = 10;
pub const DIGIT: i32 = 13;
const ROOM: i32 = 7;

/// A picture as a scene shows all of it.
#[derive(Clone, Copy, Debug)]
pub struct Frozen {
    pub shown: Shown,
    pub size: Size,
    /// The monitor showed a fullscreen window: it keeps its way of refreshing.
    pub fullscreen: bool,
}

/// The digits: their picture, and the size of one cell.
#[derive(Clone, Copy, Debug)]
pub struct Digits {
    pub shown: Shown,
    pub cell: (i32, i32),
}

/// What stands out, on the monitor's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bright {
    pub rect: Rect,
    pub corner_radius: i32,
    /// A window's own picture, whatever lay over it on the monitor. Without
    /// one, the part of the monitor's picture.
    pub own: Option<Shown>,
    /// Its size is told.
    pub told: bool,
}

pub struct Style {
    /// How far the picture has dimmed, 0 to 1.
    pub dimmed: f32,
    pub line: u32,
    /// The monitor's, in 120ths.
    pub scale: u32,
}

/// Rebuilds `scene`.
pub fn build(
    scene: &mut Scene,
    frozen: &Frozen,
    digits: Option<&Digits>,
    bright: Option<Bright>,
    style: &Style,
) {
    let whole = Rect::new(0, 0, frozen.size.w, frozen.size.h);
    (scene.size, scene.fullscreen) = (frozen.size, frozen.fullscreen);
    scene.elements.clear();
    let picture = Element::new(Content::Surface(frozen.shown), whole, 0);
    scene.elements.push(picture);
    let mut dim = Element::new(Content::Fill, whole, 0);
    dim.opacity = DIM * style.dimmed;
    scene.elements.push(dim);
    let Some(bright) = bright else {
        return;
    };
    let mut lit = picture;
    lit.corner_radius = bright.corner_radius;
    if let Some(own) = bright.own {
        // Of what lies over or under the window nothing shines through it.
        let mut behind = Element::new(Content::Fill, bright.rect, PANEL.0);
        behind.corner_radius = bright.corner_radius;
        scene.elements.push(behind);
        (lit.content, lit.rect) = (Content::Surface(own), bright.rect);
    } else {
        lit.clip = Some(bright.rect);
    }
    scene.elements.push(lit);
    // Where one of the two lines cannot be told from what it is on, the
    // other can.
    let line = physical(LINE, style.scale).max(1);
    let edge = physical(EDGE, style.scale).max(1);
    let outer = frame(
        &bright,
        line,
        edge,
        (against(style.line), PANEL.1 * style.dimmed),
    );
    scene.elements.push(outer);
    let ring = frame(&bright, 0, line, (style.line, style.dimmed));
    scene.elements.push(ring);
    if let Some(digits) = digits.filter(|_| bright.told) {
        size(scene, bright.rect, digits, style.scale);
    }
}

/// Dark beside a light colour, white beside a dark one.
fn against(colour: u32) -> u32 {
    let light: u32 = colour.to_be_bytes()[1..]
        .iter()
        .map(|&c| u32::from(c))
        .sum();
    if light > 3 * 128 {
        PANEL.0
    } else {
        0x00ff_ffff
    }
}

/// A line of `width` around what is marked, `off` pixels from it.
fn frame(bright: &Bright, off: i32, width: i32, (colour, opacity): (u32, f32)) -> Element {
    let (r, out) = (bright.rect, off + width);
    let around = Rect::new(
        r.loc.x - out,
        r.loc.y - out,
        r.size.w + out * 2,
        r.size.h + out * 2,
    );
    let mut line = Element::new(Content::Border(width), around, colour);
    if bright.corner_radius > 0 {
        line.corner_radius = bright.corner_radius + out;
    }
    line.opacity = opacity;
    line
}

/// Where the panel of the size goes: under the region, over it where there is
/// no room, else inside at its foot.
fn beside(region: Rect, panel: Size, whole: Size, apart: i32) -> Rect {
    let x = region.loc.x + (region.size.w - panel.w) / 2;
    let x = x.min(whole.w - panel.w - apart).max(apart);
    let under = region.bottom() + apart;
    let over = region.loc.y - apart - panel.h;
    let y = match (under + panel.h <= whole.h, over >= 0) {
        (true, _) => under,
        (false, true) => over,
        (false, false) => region.bottom() - apart - panel.h,
    };
    Rect::new(x, y, panel.w, panel.h)
}

/// Appends the size of `region`.
fn size(scene: &mut Scene, region: Rect, digits: &Digits, scale: u32) {
    let (w, h) = digits.cell;
    let mut count = 0;
    let told = (region.size.w, region.size.h);
    glyphs::spell(told, |_| count += 1);
    let room = physical(ROOM, scale);
    let panel = Size {
        w: count * w + room * 2,
        h: h + room,
    };
    let at = beside(region, panel, scene.size, physical(APART, scale));
    let mut behind = Element::new(Content::Fill, at, PANEL.0);
    (behind.opacity, behind.corner_radius) = (PANEL.1, panel.h / 2);
    scene.elements.push(behind);
    let mut x = at.loc.x + room;
    glyphs::spell(told, |glyph| {
        let mut shown = digits.shown;
        shown.source = [(glyph as i32 * w) << 8, 0, w << 8, h << 8];
        let rect = Rect::new(x, at.loc.y + room / 2, w, h);
        scene
            .elements
            .push(Element::new(Content::Surface(shown), rect, 0));
        x += w;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Size = Size { w: 1000, h: 600 };
    const PANEL: Size = Size { w: 100, h: 20 };

    #[test]
    fn the_size_goes_under_the_region_then_over_it_then_inside() {
        let place = |region| beside(region, PANEL, WHOLE, 10).loc;
        let at = |x, y| layout::Point { x, y };
        assert_eq!(place(Rect::new(400, 100, 200, 100)), at(450, 210));
        assert_eq!(place(Rect::new(400, 400, 200, 190)), at(450, 370));
        assert_eq!(place(Rect::new(0, 0, 1000, 600)), at(450, 570));
    }

    #[test]
    fn the_size_stays_on_the_monitor() {
        let left = beside(Rect::new(0, 0, 5, 5), PANEL, WHOLE, 10);
        assert_eq!(left.loc.x, 10);
        let right = beside(Rect::new(990, 0, 10, 5), PANEL, WHOLE, 10);
        assert_eq!(right.right(), 990);
    }

    /// A white line around what is white would not be seen.
    #[test]
    fn the_line_has_a_dark_one_around_it() {
        let bright = Bright {
            rect: Rect::new(100, 100, 50, 40),
            corner_radius: 8,
            own: None,
            told: false,
        };
        let light = frame(&bright, 0, 2, (0x00ff_ffff, 1.0));
        let dark = frame(&bright, 2, 1, (super::PANEL.0, 1.0));
        assert_eq!(light.rect, Rect::new(98, 98, 54, 44));
        assert_eq!(dark.rect, Rect::new(97, 97, 56, 46));
        assert_eq!((light.corner_radius, dark.corner_radius), (10, 11));
        assert_eq!(against(0x00ff_ffff), super::PANEL.0);
        assert_eq!(against(0x0010_1010), 0x00ff_ffff);
    }
}
