//! What windows and panels are seen through to: the wallpaper, whatever else
//! lies behind them, or all there is. What they asked to have blurred of the
//! wallpaper is cut from one blurred picture of it, made once for all of them;
//! behind a window that lets through by itself and asked for no blur the
//! wallpaper is drawn once more as it is. A window made faint by its opacity
//! never asked to be seen through: all behind it is blurred.

use layout::{Rect, Size};

use super::fading::fade;
use super::{Backdrop, Content, Element, Frosted, Own, Paint, Stage, append_window, intersection};
use crate::render::blur::Blur;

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

/// A piece of the wallpaper's picture, on a monitor of `size`.
fn cut(blur: Blur, size: Size) -> Content {
    let monitor = Rect::new(0, 0, size.w, size.h);
    Content::Frosted(Frosted {
        monitor,
        drawn: monitor,
        blur,
    })
}

/// Has the pieces blurred behind surfaces cut from the wallpaper's picture,
/// on a monitor of `size`.
pub(super) fn frost(elements: &mut [Element], size: Size) {
    for element in elements {
        if let Content::Backdrop(of) = element.content {
            element.content = cut(of.blur, size);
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
    let open = !one.fullscreen && !one.carried;
    let xray = stage.look.xray.windows && open;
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
    let faint = open && one.opacity < 1.0;
    let blurred = faint && stage.look.blur.on;
    if !(blurred || xray && (own || faint)) {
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
    if !blurred {
        let drawn = elements.len() - from;
        wallpaper(elements, stage.wallpaper, &shape);
        // Beneath the window.
        elements[from..].rotate_left(drawn);
    } else if xray {
        shape.content = cut(stage.look.blur, stage.size);
        elements.insert(from, shape);
    } else {
        behind(elements, from, one.rect, shape, stage);
    }
}

/// Puts `shape`, blurred of all that lies there, beneath the window drawn from
/// `from` on at `rect`.
fn behind(
    elements: &mut Vec<Element>,
    from: usize,
    rect: Rect,
    mut shape: Element,
    stage: Stage<'_>,
) {
    // The picture goes by the name of what the window shows lowest.
    let key = elements[from..].iter().find_map(|e| match e.content {
        Content::Surface(shown) => Some(shown.key),
        _ => None,
    });
    let Some(key) = key else {
        return;
    };
    // What that asked for is part of it, and one name has one picture.
    let asked = |e: &Element| matches!(e.content, Content::Backdrop(of) if of.key == key);
    let mut at = 0;
    elements.retain(|e| {
        at += 1;
        at <= from || !asked(e)
    });
    let blur = stage.look.blur;
    shape.content = Content::Backdrop(Backdrop {
        key,
        area: rect,
        blur,
    });
    elements.insert(from, shape);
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
