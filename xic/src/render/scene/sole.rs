//! Whether one client buffer, as it is, is all a monitor's picture: what a
//! display can show without anything being drawn. Pure.

use layout::{Rect, Size};

use super::{Content, Element, Scene, SurfaceKey, intersection};
use crate::config;
use crate::render::cpu::Image;

/// How far beyond a monitor a surface that covers it may reach: at scales
/// that are no whole number, the logical monitor is a little larger than its
/// pixels.
const SLACK: i32 = 3;

fn covers(rect: Rect, size: Size) -> bool {
    let reaches = |length: i32, wanted: i32| (wanted..=wanted + SLACK).contains(&length);
    rect.loc.x == 0
        && rect.loc.y == 0
        && reaches(rect.size.w, size.w)
        && reaches(rect.size.h, size.h)
}

/// Drawn over all of the monitor just as it is.
fn plain(element: &Element, size: Size) -> bool {
    let whole = Rect::new(0, 0, size.w, size.h);
    element.scale == 1.0
        && element.opacity >= 1.0
        && element.corner_radius == 0
        && element.clip.is_none_or(|c| intersection(c, whole) == whole)
}

fn on(element: &Element, size: Size) -> bool {
    let seen = intersection(element.bounds(), Rect::new(0, 0, size.w, size.h)).size;
    seen.w > 0 && seen.h > 0
}

/// Whether what lies under the element at `top` is the black behind a
/// fullscreen window. What is blurred of it for that element is black too.
fn on_black(scene: &Scene, top: usize) -> bool {
    let under = scene.elements[..top].iter().rev();
    let mut under = under.filter(|e| on(e, scene.size));
    let found = under.find(|e| !matches!(e.content, Content::Backdrop(_)));
    found.is_some_and(|e| {
        e.content == Content::Fill
            && e.colour == config::WINDOW_BACKGROUND
            && covers(e.rect, scene.size)
            && plain(e, scene.size)
    })
}

/// The surface whose buffer is, pixel for pixel, the whole picture of
/// `scene`: nothing lies over it, it covers the monitor unchanged, and
/// nothing shows through it. `image` says what a surface's buffer is.
pub fn sole(scene: &Scene, image: impl FnOnce(SurfaceKey) -> Option<Image>) -> Option<SurfaceKey> {
    let size = scene.size;
    // The topmost element that shows at all.
    let top = scene.elements.iter().rposition(|e| on(e, size))?;
    let element = &scene.elements[top];
    let Content::Surface(shown) = element.content else {
        return None;
    };
    if !covers(element.rect, size) || !plain(element, size) || !shown.transform.is_normal() {
        return None;
    }
    let found = image(shown.key).filter(|i| i.import.is_some())?;
    let whole = [0, 0, size.w.checked_mul(256)?, size.h.checked_mul(256)?];
    let exact = (found.width, found.height) == (size.w, size.h) && shown.source == whole;
    // Alpha over black is what the pixels hold without it.
    (exact && (found.opaque || on_black(scene, top))).then_some(shown.key)
}

#[cfg(test)]
mod tests;
