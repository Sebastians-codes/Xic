//! Windows growing in and shrinking out: what a fade does to the elements a
//! window is drawn with.

use layout::Rect;

use super::{Element, Paint, Stage, append_window, effects};
use crate::desktop::fades::{self, Gone};
use crate::server::WindowRef;

/// Draws what was appended from `from` on `scale` times as large about the
/// centre of `rect`, and `opacity` times as opaque.
pub(super) fn fade(elements: &mut [Element], rect: Rect, (scale, opacity): (f32, f32)) {
    if (scale, opacity) == (1.0, 1.0) {
        return;
    }
    let centre = |at: i32, length: i32| at as f32 + length as f32 / 2.0;
    let (cx, cy) = (
        centre(rect.loc.x, rect.size.w),
        centre(rect.loc.y, rect.size.h),
    );
    let to = |at: i32, c: f32| (c + (at as f32 - c) * scale).round() as i32;
    let shrink = |r: Rect| {
        let (x, y) = (to(r.loc.x, cx), to(r.loc.y, cy));
        Rect::new(x, y, to(r.right(), cx) - x, to(r.bottom(), cy) - y)
    };
    for element in elements {
        element.rect = shrink(element.rect);
        element.clip = element.clip.map(shrink);
        element.opacity *= opacity;
    }
}

/// Appends the windows shrinking out as they close.
pub(super) fn closing(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    kept: &mut impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    opaque: &impl Fn(WindowRef) -> bool,
) {
    for (closing, shown) in stage.fades.closing(stage.now) {
        let rect = closing.rect;
        let painted = match closing.gone {
            Gone::Client(window) => Paint::Client {
                opaque: opaque(window),
            },
            Gone::Demo { colour, number } => Paint::Demo { colour, number },
        };
        let mut how = effects(stage.look, false, closing.fullscreen);
        if matches!(painted, Paint::Client { opaque: true }) {
            how.1 = 1.0;
        }
        let from = elements.len();
        append_window(elements, rect, painted, how, |out| {
            if let Gone::Client(window) = closing.gone {
                kept(window, rect, out);
            }
        });
        fade(&mut elements[from..], rect, fades::look(shown));
    }
}

#[cfg(test)]
mod tests;
