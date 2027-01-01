//! What goes around a window: the corners and opacity it is drawn with, its
//! shadow and its focus ring.

use layout::Rect;

use super::{Content, Element, Look};

/// The corner radius and opacity a window is drawn with. One that covers the
/// monitor has neither: it hides all there is behind it.
pub(super) fn effects(look: &Look, focused: bool, fullscreen: bool) -> (i32, f32) {
    match (fullscreen, focused) {
        (true, _) => (0, 1.0),
        (false, true) => (look.corner_radius, look.active_opacity),
        (false, false) => (look.corner_radius, look.inactive_opacity),
    }
}

/// The shadow of a window at `rect`, `strength` (0 to 1) of the look's colour:
/// none while shadows are off. It belongs before the window's contents, or,
/// for windows that may not lie on one another, before all of them.
pub fn shadow(look: &Look, rect: Rect, strength: f32) -> Option<Element> {
    let shadow = look.shadow;
    if !shadow.on {
        return None;
    }
    let content = Content::Shadow {
        blur: shadow.radius,
        offset: shadow.offset,
    };
    let mut element = Element::new(content, rect, shadow.colour);
    element.corner_radius = look.corner_radius;
    element.opacity = strength;
    Some(element)
}

/// The ring of a window at `rect`: inside a demo window; around a client's,
/// where it covers nothing of what the client drew. `lit` (0 to 1) is how far
/// the focus has come to the window.
pub(super) fn focus_ring(look: &Look, rect: Rect, around: bool, lit: f32) -> Option<Element> {
    let width = match around {
        true => look.client_ring_width,
        false => look.focus_ring_width,
    };
    if width == 0 || lit <= 0.0 {
        return None;
    }
    let out = if around { width } else { 0 };
    let ring = Rect::new(
        rect.loc.x - out,
        rect.loc.y - out,
        rect.size.w + 2 * out,
        rect.size.h + 2 * out,
    );
    let mut ring = match look.client_ring.filter(|_| around).map(u32::to_be_bytes) {
        Some([r, g, b, a]) => {
            let colour = u32::from_be_bytes([0, r, g, b]);
            let mut ring = Element::new(Content::Border(width), ring, colour);
            ring.opacity = f32::from(a) / 255.0;
            ring
        }
        None => {
            let mut ring = Element::new(ring_content(look, width), ring, look.focus_ring);
            ring.opacity = look.ring_opacity;
            ring
        }
    };
    ring.opacity *= lit;
    if look.corner_radius > 0 {
        // Around the corners, as far from them as from the sides.
        ring.corner_radius = look.corner_radius + out;
    }
    Some(ring)
}

/// A ring in the focus ring's colours, just inside `rect`.
pub fn ring(look: &Look, rect: Rect, radius: i32, width: i32) -> Element {
    let mut ring = Element::new(ring_content(look, width), rect, look.focus_ring);
    ring.opacity = look.ring_opacity;
    ring.corner_radius = radius;
    ring
}

/// A frame of this width in the ring's colours.
pub(super) fn ring_content(look: &Look, width: i32) -> Content {
    let (one, middle) = (look.focus_ring, look.focus_ring_middle);
    match look.focus_ring_end == one && middle.is_none_or(|middle| middle == one) {
        true => Content::Border(width),
        false => Content::Gradient {
            width,
            middle,
            end: look.focus_ring_end,
            angle: look.ring_angle,
        },
    }
}
