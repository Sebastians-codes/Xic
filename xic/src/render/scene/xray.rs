//! Windows and panels that are seen through to the wallpaper, whatever else
//! lies behind them. What they asked to have blurred is cut from one blurred
//! picture of the wallpaper, made once for all of them; behind a window that
//! asked for no blur the wallpaper itself is drawn once more.

use layout::{Rect, Size};

use super::fading::fade;
use super::{Content, Element, Frosted, Own, Paint, Stage, append_window, intersection};

/// What is seen through so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Xray {
    pub windows: bool,
    /// Layer surfaces: a shell's bar and panels. Popups never are: they lie on
    /// what they belong to.
    pub panels: bool,
}

/// A window as it is to be appended.
pub(super) struct One {
    /// On the stage's monitor.
    pub rect: Rect,
    pub painted: Paint,
    pub corner_radius: i32,
    pub opacity: f32,
    pub fullscreen: bool,
    /// How large and how strong it is drawn as it opens or closes.
    pub come: (f32, f32),
    /// Whether anything but the wallpaper may show through it.
    pub carried: bool,
}

/// Has the pieces blurred behind surfaces cut from the wallpaper's picture,
/// on a monitor of `size`.
pub(super) fn frost(elements: &mut [Element], size: Size) {
    let monitor = Rect::new(0, 0, size.w, size.h);
    for element in elements {
        if let Content::Backdrop(of) = element.content {
            element.content = Content::Frosted(Frosted {
                monitor,
                drawn: monitor,
                blur: of.blur,
            });
        }
    }
}

/// Appends a window, what it is seen through to beneath it.
pub(super) fn window(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    one: &One,
    contents: impl FnOnce(&mut Vec<Element>),
) {
    // A fullscreen one has black behind it.
    let xray = stage.look.xray.windows && !one.fullscreen && !one.carried;
    let from = elements.len();
    let how = (one.corner_radius, one.opacity);
    append_window(
        elements,
        one.rect,
        one.painted,
        how,
        one.fullscreen,
        |out| {
            let from = out.len();
            contents(out);
            if xray {
                frost(&mut out[from..], stage.size);
            }
        },
    );
    fade(&mut elements[from..], one.rect, one.come);
    let own = matches!(
        one.painted,
        Paint::Client(Own {
            see_through: true,
            ..
        })
    );
    if !xray || !(own || one.opacity < 1.0) {
        return;
    }
    let mut shape = Element::new(Content::Fill, one.rect, 0);
    shape.corner_radius = one.corner_radius;
    fade(std::slice::from_mut(&mut shape), one.rect, one.come);
    let frosted = |e: &Element| {
        let whole = intersection(e.bounds(), shape.rect) == shape.rect;
        whole && matches!(e.content, Content::Frosted(_)) && e.opacity >= shape.opacity
    };
    if elements[from..].iter().any(frosted) {
        return;
    }
    let drawn = elements.len() - from;
    wallpaper(elements, stage.wallpaper, &shape);
    // Beneath the window.
    elements[from..].rotate_left(drawn);
}

/// Appends the first `count` elements, the wallpaper, once more: what of them
/// lies within `shape`.
fn wallpaper(elements: &mut Vec<Element>, count: usize, shape: &Element) {
    for at in 0..count {
        let mut part = elements[at];
        let clip = part
            .clip
            .map_or(shape.rect, |c| intersection(c, shape.rect));
        part.clip = Some(clip);
        part.corner_radius = shape.corner_radius;
        part.opacity *= shape.opacity;
        let seen = part.bounds().size;
        if seen.w > 0 && seen.h > 0 {
            elements.push(part);
        }
    }
}

#[cfg(test)]
mod tests;
