//! The windows of a workspace as they are drawn: where the layout has them
//! now, growing in if they are opening, with their corners and opacity.

use layout::{Rect, WindowId, Workspace, WorkspaceId, Zoom};

use super::fading::fade;
use super::{
    Content, Element, Paint, Scene, Stage, append_window, effects, focus_ring, intersection, local,
    ring_content, shadow, shift,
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

/// How far the focus has come to a window that is on its way to or from it.
fn lit(stage: Stage<'_>, window: WindowId) -> f32 {
    let focused = stage.layout.focus() == Some(window);
    stage.fades.lit(window, focused, stage.now)
}

/// Where a window of the stage's monitor is drawn, if `reach` of it shows:
/// its rectangle, or all its shadow covers.
fn seen(stage: Stage<'_>, window: WindowId, reach: impl Fn(Rect) -> Rect) -> Option<Rect> {
    let all = Rect::new(0, 0, stage.size.w, stage.size.h);
    let whole = stage.sight.unwrap_or(all);
    let rect = local(stage.layout.drawn(window)?, stage.origin);
    let seen = intersection(reach(rect), whole).size;
    (seen.w > 0 && seen.h > 0).then_some(rect)
}

/// The shadows of a workspace's tiles, which belong under all windows: a
/// tile's shadow never darkens a neighbour.
pub(super) fn shadows(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: &Workspace,
    paint: &impl Fn(WindowId) -> Paint,
) {
    if covering(stage, workspace, paint) {
        return;
    }
    for &window in workspace.columns().iter().flat_map(|c| c.windows()) {
        let strength = stage.look.shadow.at(lit(stage, window));
        cast(elements, stage, window, strength);
    }
}

/// Appends a window's shadow of `strength`, if any of it shows.
pub(super) fn cast(elements: &mut Vec<Element>, stage: Stage<'_>, window: WindowId, strength: f32) {
    let look = &stage.look;
    let placement = stage.layout.placement(window);
    if !look.shadow.on || placement.is_none_or(|p| p.fullscreen) {
        return;
    }
    let reach = |rect| shadow(look, rect, strength).map_or(rect, |s| s.bounds());
    let Some(rect) = seen(stage, window, reach) else {
        return;
    };
    let from = elements.len();
    elements.extend(shadow(look, rect, strength));
    if let Some(shown) = stage.fades.opening(window, stage.now) {
        fade(&mut elements[from..], rect, fades::look(shown));
    }
    apart(elements, from, stage, window, rect);
}

/// Draws what was appended for a tile a little inside its place, where the
/// overview draws it so small that its gaps would not show.
fn apart(elements: &mut [Element], from: usize, stage: Stage<'_>, window: WindowId, rect: Rect) {
    let by = stage.layout.overview_inset(window);
    if by <= 0 || rect.size.w <= 4 * by || rect.size.h <= 4 * by {
        return;
    }
    let (x, y) = (rect.loc.x + by, rect.loc.y + by);
    let inside = Rect::new(x, y, rect.size.w - 2 * by, rect.size.h - 2 * by);
    let to = Zoom::fit(rect, inside);
    for element in &mut elements[from..] {
        element.rect = to.rect(element.rect);
        element.clip = element.clip.map(|c| to.rect(c));
        if matches!(element.content, Content::Surface(_)) {
            element.smooth = true;
        }
    }
}

/// The floating windows of a workspace that are in sight, bottom to top.
fn floating<'a>(
    stage: Stage<'a>,
    (id, workspace): (WorkspaceId, &'a Workspace),
) -> impl Iterator<Item = WindowId> + 'a {
    let floats = workspace.floating().iter().copied();
    floats.filter(move |&w| !stage.layout.float_hidden(id, w))
}

/// Appends the tiled windows of a workspace where they are drawn.
pub(super) fn tiles(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: &Workspace,
    paint: &impl Fn(WindowId) -> Paint,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
) {
    for &window in workspace.columns().iter().flat_map(|c| c.windows()) {
        append(elements, stage, window, paint, contents);
    }
}

/// Appends the floating windows of a workspace where they are drawn, each over
/// its own shadow, which falls on all beneath it, and under its focus ring if
/// `ringed`; `hint` goes beneath the one the pointer carries.
pub(super) fn floats(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: (WorkspaceId, &Workspace),
    paint: &impl Fn(WindowId) -> Paint,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    ringed: bool,
    hint: &mut Option<[Element; 2]>,
) {
    let small = stage.layout.carried_small().map(|c| c.0);
    for window in floating(stage, workspace) {
        // Carried across the overview it goes over all the rows.
        if small == Some(window) {
            continue;
        }
        let strength = stage.look.shadow.floating_at(lit(stage, window));
        if stage.layout.carried() == Some(window) {
            elements.extend(hint.take().into_iter().flatten());
        }
        cast(elements, stage, window, strength);
        append(elements, stage, window, paint, contents);
        if ringed {
            ring(elements, stage, window, paint);
        }
    }
}

/// Appends one window where it is drawn.
pub(super) fn append(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    window: WindowId,
    paint: &impl Fn(WindowId) -> Paint,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
) {
    let (layout, look) = (stage.layout, &stage.look);
    // Whatever reaches into the monitor now, also what a scroll only
    // passes over.
    let (Some(placement), Some(drawn)) = (layout.placement(window), layout.drawn(window)) else {
        return;
    };
    let Some(rect) = seen(stage, window, |rect| rect) else {
        return;
    };
    let painted = paint(window);
    let focused = layout.focus() == Some(window);
    let mut how = effects(look, focused, placement.fullscreen);
    if let Paint::Client { opacity: Some(own) } = painted {
        how.1 = own;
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
    if let Some(shown) = stage.fades.opening(window, stage.now) {
        fade(&mut elements[from..], rect, fades::look(shown));
    }
    apart(elements, from, stage, window, rect);
}

/// Appends the focus ring of the tiled window that has the focus, and of those
/// it is still leaving.
pub(super) fn rings(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: &Workspace,
    paint: &impl Fn(WindowId) -> Paint,
) {
    for &window in workspace.columns().iter().flat_map(|c| c.windows()) {
        ring(elements, stage, window, paint);
    }
}

/// Appends a window's focus ring, as far as the focus is at it.
fn ring(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    window: WindowId,
    paint: &impl Fn(WindowId) -> Paint,
) {
    let placement = stage.layout.placement(window);
    let lit = lit(stage, window);
    if lit <= 0.0 || placement.is_none_or(|p| p.fullscreen) {
        return;
    }
    let Some(rect) = seen(stage, window, |rect| rect) else {
        return;
    };
    let around = matches!(paint(window), Paint::Client { .. });
    let from = elements.len();
    elements.extend(focus_ring(&stage.look, rect, around, lit));
    if let Some(shown) = stage.fades.opening(window, stage.now) {
        fade(&mut elements[from..], rect, fades::look(shown));
    }
    apart(elements, from, stage, window, rect);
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
pub(super) fn drop_hint(stage: Stage<'_>) -> Option<[Element; 2]> {
    let rect = local(stage.layout.drop_hint()?, stage.origin);
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let seen = intersection(rect, whole).size;
    if seen.w == 0 || seen.h == 0 {
        return None;
    }
    // A faint tint with a line around it.
    let look = &stage.look;
    let part = |content, opacity| {
        let mut part = Element::new(content, rect, look.focus_ring);
        part.opacity = opacity;
        part.corner_radius = look.corner_radius;
        part
    };
    Some([
        part(Content::Fill, config::DROP_HINT_OPACITY),
        part(ring_content(look, config::DROP_HINT_LINE), 1.0),
    ])
}
