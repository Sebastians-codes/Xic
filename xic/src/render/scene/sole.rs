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

/// Why no client buffer is the whole picture as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing shows.
    Empty,
    /// What lies on top is drawn by xic, not a client's buffer.
    Ours,
    /// The surface on top does not cover the monitor; its size.
    Partial(i32, i32),
    /// It is scaled, faded, rounded, clipped or turned on its way.
    Changed,
    /// Its buffer is in shared memory, not a dmabuf the display can read.
    NotDmabuf,
    /// Its buffer, of this size, is not the monitor's pixels one for one
    /// (another size, or cropped or stretched to fit).
    Sized(i32, i32),
    /// It has alpha over something other than black.
    SeeThrough,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Refused::Empty => write!(f, "nothing shows"),
            Refused::Ours => write!(f, "something of xic's lies on top"),
            Refused::Partial(w, h) => write!(f, "the surface on top is {w}x{h}, not all of it"),
            Refused::Changed => write!(f, "the surface on top is scaled, faded, rounded or turned"),
            Refused::NotDmabuf => write!(f, "the surface on top is in shared memory"),
            Refused::Sized(w, h) => write!(
                f,
                "the buffer on top is {w}x{h}, or cropped or stretched, not the monitor's pixels"
            ),
            Refused::SeeThrough => write!(f, "the buffer on top has alpha over more than black"),
        }
    }
}

/// The surface whose buffer is, pixel for pixel, the whole picture of
/// `scene`: nothing lies over it, it covers the monitor unchanged, and
/// nothing shows through it. `image` says what a surface's buffer is.
pub fn sole(scene: &Scene, image: impl FnOnce(SurfaceKey) -> Option<Image>) -> Option<SurfaceKey> {
    why_not(scene, image).ok()
}

/// [`sole`]'s surface, or why there is none.
pub fn why_not(
    scene: &Scene,
    image: impl FnOnce(SurfaceKey) -> Option<Image>,
) -> Result<SurfaceKey, Refused> {
    // The topmost element that shows at all.
    let top = scene.elements.iter().rposition(|e| on(e, scene.size));
    whole(scene, top.ok_or(Refused::Empty)?, image)
}

/// How many elements of a fullscreen window's `scene` are its picture, where
/// the last of them is a surface that could be the monitor's whole picture
/// but for the rest, all clients' surfaces, lying over it: those may be
/// shown apart, by another plane. `None` if there is no such surface, or
/// nothing over it.
pub fn beneath(
    scene: &Scene,
    image: impl FnOnce(SurfaceKey) -> Option<Image>,
) -> Option<(usize, SurfaceKey)> {
    let (elements, size) = (&scene.elements, scene.size);
    let filling = |e: &Element| matches!(e.content, Content::Surface(_)) && covers(e.rect, size);
    let top = elements.iter().rposition(filling)?;
    let mut over = elements[top + 1..].iter().filter(|e| on(e, size));
    let clients = |e: &Element| {
        use Content::{Backdrop, Frosted, Surface};
        matches!(e.content, Surface(_) | Backdrop(_) | Frosted(_))
    };
    let apart = scene.fullscreen && over.clone().all(clients) && over.next().is_some();
    let key = apart.then(|| whole(scene, top, image).ok()).flatten()?;
    Some((top + 1, key))
}

/// Whether the element at `top`, were nothing over it, is the whole picture.
fn whole(
    scene: &Scene,
    top: usize,
    image: impl FnOnce(SurfaceKey) -> Option<Image>,
) -> Result<SurfaceKey, Refused> {
    let size = scene.size;
    let element = &scene.elements[top];
    let Content::Surface(shown) = element.content else {
        return Err(Refused::Ours);
    };
    if !covers(element.rect, size) {
        return Err(Refused::Partial(element.rect.size.w, element.rect.size.h));
    }
    if !plain(element, size) || !shown.transform.is_normal() {
        return Err(Refused::Changed);
    }
    let found = image(shown.key).filter(|i| i.import.is_some());
    let found = found.ok_or(Refused::NotDmabuf)?;
    let sized = Refused::Sized(found.width, found.height);
    let (Some(w), Some(h)) = (size.w.checked_mul(256), size.h.checked_mul(256)) else {
        return Err(sized);
    };
    let whole = [0, 0, w, h];
    if (found.width, found.height) != (size.w, size.h) || shown.source != whole {
        return Err(sized);
    }
    // Alpha over black is what the pixels hold without it.
    match found.opaque || on_black(scene, top) {
        true => Ok(shown.key),
        false => Err(Refused::SeeThrough),
    }
}

#[cfg(test)]
mod tests;
