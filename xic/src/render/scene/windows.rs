//! The windows of a workspace as they are drawn: where the layout has them
//! now, growing in if they are opening, with their corners and opacity.

use layout::{Rect, WindowId, Workspace};

use super::fading::fade;
use super::{
    Element, Paint, Stage, append_window, effects, focus_ring, intersection, local, shift,
};
use crate::desktop::fades;

/// Whether a client's fullscreen window of the workspace lies over all of the
/// monitor, not on its way in or out of view.
pub(super) fn covering(
    stage: Stage<'_>,
    workspace: &Workspace,
    paint: &impl Fn(WindowId) -> Paint,
) -> bool {
    let layout = stage.layout;
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let mut all = workspace.columns().iter().flat_map(|c| c.windows());
    all.any(|&window| {
        let fullscreen = layout.placement(window).is_some_and(|p| p.fullscreen);
        let drawn = layout.drawn(window);
        fullscreen
            && drawn.is_some_and(|d| local(d, stage.origin) == whole)
            && matches!(paint(window), Paint::Client { .. })
    })
}

/// Appends the windows of a workspace where they are drawn; returns the
/// focus ring, if one of them has it.
pub(super) fn windows(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: &Workspace,
    paint: &impl Fn(WindowId) -> Paint,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
) -> Option<Element> {
    let (layout, look) = (stage.layout, stage.look);
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let mut ring = None;
    for &window in workspace.columns().iter().flat_map(|c| c.windows()) {
        // Whatever reaches into the monitor now, also what a scroll only
        // passes over.
        let (Some(placement), Some(drawn)) = (layout.placement(window), layout.drawn(window))
        else {
            continue;
        };
        let rect = local(drawn, stage.origin);
        let seen = intersection(rect, whole).size;
        if seen.w == 0 || seen.h == 0 {
            continue;
        }
        let painted = paint(window);
        let focused = layout.focus() == Some(window);
        let mut how = effects(look, focused, placement.fullscreen);
        if matches!(painted, Paint::Client { opaque: true }) {
            how.1 = 1.0;
        }
        let from = elements.len();
        append_window(elements, rect, painted, how, placement.fullscreen, |out| {
            let from = out.len();
            contents(window, drawn, false, out);
            shift(&mut out[from..], stage.origin);
        });
        let shown = stage.fades.opening(window, stage.now).map(fades::look);
        if let Some(shown) = shown {
            fade(&mut elements[from..], rect, shown);
        }
        if focused && !placement.fullscreen {
            ring = focus_ring(look, rect, matches!(painted, Paint::Client { .. }));
            if let (Some(ring), Some(shown)) = (&mut ring, shown) {
                fade(std::slice::from_mut(ring), rect, shown);
            }
        }
    }
    ring
}
