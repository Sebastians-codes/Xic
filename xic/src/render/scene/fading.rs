//! Windows growing in and shrinking out: what a fade does to the elements a
//! window is drawn with.

use layout::Rect;

use super::xray::{self, One};
use super::{Content, Element, Own, Paint, Stage, effects, local, shadow, shift};
use crate::desktop::fades::{self, Gone};
use crate::server::WindowRef;

/// Draws the elements of a window `scale` times as large about the centre of
/// `rect`, and `opacity` times as opaque.
pub(super) fn fade(elements: &mut [Element], rect: Rect, how: (f32, f32)) {
    let centre = |at: i32, length: i32| at as f32 + length as f32 / 2.0;
    let about = (
        centre(rect.loc.x, rect.size.w),
        centre(rect.loc.y, rect.size.h),
    );
    fade_about(elements, about, how);
}

/// The same about any point. What was blurred for them stays the picture it
/// is: they are cut from another part of it.
pub fn fade_about(elements: &mut [Element], (cx, cy): (f32, f32), (scale, opacity): (f32, f32)) {
    if (scale, opacity) == (1.0, 1.0) {
        return;
    }
    let to = |at: i32, c: f32| (c + (at as f32 - c) * scale).round() as i32;
    let shrink = |r: Rect| {
        let (x, y) = (to(r.loc.x, cx), to(r.loc.y, cy));
        Rect::new(x, y, to(r.right(), cx) - x, to(r.bottom(), cy) - y)
    };
    for element in elements {
        element.rect = shrink(element.rect);
        element.clip = element.clip.map(shrink);
        element.opacity *= opacity;
        // Its pixels would come and go from one frame to the next.
        element.smooth |= scale < 1.0 && matches!(element.content, Content::Surface(_));
    }
}

/// The closing windows of the stage's monitor, and how much of each shows.
fn here<'a>(stage: Stage<'a>) -> impl Iterator<Item = (&'a fades::Closing, f32)> {
    let here = move |on| {
        let info = stage.layout.monitor_info(on);
        info.is_some_and(|i| i.connector == stage.monitor.connector)
    };
    let fades = stage.fades.closing(stage.now);
    fades.filter(move |(c, _)| here(c.on))
}

/// Appends the shadows of the windows shrinking out, which belong with the
/// others under all windows.
pub(super) fn closing_shadows(elements: &mut Vec<Element>, stage: Stage<'_>) {
    for (closing, shown) in here(stage).filter(|(c, _)| !c.fullscreen && !c.floating) {
        let rect = local(closing.rect, stage.origin);
        let strength = stage.look.shadow.at(closing.lit);
        let from = elements.len();
        elements.extend(shadow(&stage.look, rect, strength));
        fade(&mut elements[from..], rect, fades::look(shown));
    }
}

/// Appends those of the windows shrinking out as they close that `of` picks.
pub(super) fn closing(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    kept: &mut impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    own: &impl Fn(WindowRef) -> Own,
    of: impl Fn(&fades::Closing) -> bool,
) {
    for (closing, shown) in here(stage).filter(|(c, _)| of(c)) {
        let rect = local(closing.rect, stage.origin);
        let painted = match closing.gone {
            Gone::Client(window) => Paint::Client(own(window)),
            Gone::Demo { colour, number } => Paint::Demo { colour, number },
        };
        let (corner_radius, mut opacity) = effects(&stage.look, false, closing.fullscreen);
        if let Paint::Client(Own {
            opacity: Some(own), ..
        }) = painted
        {
            opacity = own;
        }
        let come = fades::look(shown);
        let from = elements.len();
        // A float's shadow falls on the windows beneath it.
        if closing.floating && !closing.fullscreen {
            let strength = stage.look.shadow.floating_at(closing.lit);
            elements.extend(shadow(&stage.look, rect, strength));
            fade(&mut elements[from..], rect, come);
        }
        let one = One {
            rect,
            painted,
            corner_radius,
            opacity,
            fullscreen: closing.fullscreen,
            come,
            carried: false,
        };
        xray::window(elements, stage, &one, |out| {
            if let Gone::Client(window) = closing.gone {
                let from = out.len();
                kept(window, closing.rect, out);
                shift(&mut out[from..], stage.origin);
            }
        });
    }
}

#[cfg(test)]
mod tests;
