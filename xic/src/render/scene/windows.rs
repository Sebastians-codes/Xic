//! The windows of a workspace as they are drawn: where the layout has them
//! now, growing in if they are opening, with their corners and opacity.

use layout::{Rect, WindowId, Workspace, WorkspaceId};

use super::fading::fade;
use super::{
    Content, Element, Paint, Scene, Stage, append_window, effects, focus_ring, intersection, local,
    shift,
};
use crate::config;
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

/// How much of a monitor's layer surfaces its fullscreen window hides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    #[default]
    Nothing,
    /// The window it focuses is fullscreen: it is over the top layer.
    Top,
    /// And it lies over all of the monitor, as it will stay: nothing of the
    /// layers beneath it is seen either.
    All,
}

/// What the fullscreen window of the stage's monitor hides. The layers
/// beneath count until it covers the monitor: while it grows, fades in or
/// slides there they show around and through it.
pub fn cover(stage: Stage<'_>, paint: impl Fn(WindowId) -> Paint) -> Cover {
    let layout = stage.layout;
    if !super::covers_top(layout, stage.monitor) {
        return Cover::Nothing;
    }
    let shown = layout.shown_on(stage.monitor);
    let workspace = shown.and_then(|ws| layout.workspace(ws));
    let all = workspace.is_some_and(|workspace| {
        let focused = workspace.focused_window();
        let opening = focused.and_then(|w| stage.fades.opening(w, stage.now));
        opening.is_none() && covering(stage, workspace, &paint)
    });
    if all { Cover::All } else { Cover::Top }
}

/// Appends the windows of a workspace where they are drawn; returns the
/// focus ring, if one of them has it.
pub(super) fn windows(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    (id, workspace): (WorkspaceId, &Workspace),
    paint: &impl Fn(WindowId) -> Paint,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
) -> Option<Element> {
    let (layout, look) = (stage.layout, stage.look);
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let mut ring = None;
    let tiled = workspace.columns().iter().flat_map(|c| c.windows());
    let floats = workspace.floating().iter();
    let floats = floats.filter(|&&w| !layout.float_hidden(id, w));
    let above = workspace.floating().first();
    for &window in tiled.chain(floats) {
        // A tile's ring lies beneath the floats.
        if Some(&window) == above {
            elements.extend(ring.take());
        }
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
        // What the pointer carries shows where it may land through it.
        if layout.carried() == Some(window) {
            how.1 *= config::CARRIED_OPACITY;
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

/// Rebuilds `scene` with only a window in it, shown whole and at full
/// strength, on nothing: clear outside its `radius` corners. `rect` is where
/// `contents` appends what it shows.
pub fn alone(
    scene: &mut Scene,
    rect: Rect,
    painted: Paint,
    (radius, fullscreen): (i32, bool),
    contents: impl FnOnce(&mut Vec<Element>),
) {
    scene.elements.clear();
    (scene.size, scene.fullscreen) = (rect.size, false);
    let how = (radius, 1.0);
    append_window(
        &mut scene.elements,
        rect,
        painted,
        how,
        fullscreen,
        contents,
    );
    // There is nothing behind it to blur.
    let blurred = |e: &Element| matches!(e.content, Content::Backdrop(_));
    scene.elements.retain(|e| !blurred(e));
    shift(&mut scene.elements, rect.loc);
}

/// Where the window the pointer carries would land, if that is on the stage's
/// monitor.
pub(super) fn drop_hint(stage: Stage<'_>) -> Option<Element> {
    let rect = local(stage.layout.drop_hint()?, stage.origin);
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let seen = intersection(rect, whole).size;
    if seen.w == 0 || seen.h == 0 {
        return None;
    }
    let mut hint = Element::new(Content::Fill, rect, stage.look.focus_ring);
    hint.opacity = config::DROP_HINT_OPACITY;
    hint.corner_radius = stage.look.corner_radius;
    Some(hint)
}
