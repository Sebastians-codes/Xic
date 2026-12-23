//! The windows of a monitor's workspaces as they are drawn: of the one shown,
//! with the one sliding away, or, in the overview, of all of them, each drawn
//! small in its row.

use layout::{Rect, WindowId, Workspace, WorkspaceId, Zoom};

use super::fading::{closing, closing_shadows};
use super::windows::{append as append_window, cast, drop_hint, floats, rings, shadows, tiles};
use super::{
    Content, Element, Paint, Plane, Sources, Stage, local, ring_content, shift, windows, zoomed,
};
use crate::config;
use crate::desktop::fades::Closing;
use crate::server::WindowRef;

type Row<'a> = (WorkspaceId, &'a Workspace);

/// Appends the windows of the stage's monitor; whether a fullscreen one is
/// all there is to see of it.
pub(super) fn append<P, C, L, K, O>(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    sources: &mut Sources<P, C, L, K, O>,
) -> bool
where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    L: FnMut(Plane, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> Option<f32>,
{
    let layout = stage.layout;
    let found = |id| Some((id, layout.workspace(id)?));
    let shown = layout.shown_on(stage.monitor).and_then(found);
    if let Some(progress) = layout.overview_progress(stage.monitor) {
        overview(elements, stage, progress, shown.map(|s| s.0), sources);
        let from = elements.len();
        (sources.layers)(Plane::Titles, elements);
        shift(&mut elements[from..], stage.origin);
        lifted(elements, stage, sources);
        return false;
    }
    // The workspace sliding away, while another takes its place.
    let leaving = layout.leaving(stage.monitor).and_then(found);
    let fullscreen = shown.is_some_and(|(id, _)| windows::covering(stage, id, &sources.paint));
    for (any, _) in [leaving, shown].into_iter().flatten() {
        shadows(elements, stage, any, &sources.paint);
    }
    if !fullscreen {
        closing_shadows(elements, stage);
    }
    if let Some(leaving) = leaving {
        let (paint, contents) = (&sources.paint, &mut sources.contents);
        tiles(elements, stage, leaving.0, paint, contents);
        floats(elements, stage, leaving, paint, contents, false, &mut None);
    }
    current(elements, stage, shown, sources);
    lifted(elements, stage, sources);
    fullscreen
}

/// Appends the workspace that is shown, with what is closing on the monitor
/// and where a carried window would land.
fn current<P, C, L, K, O>(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    workspace: Option<Row<'_>>,
    sources: &mut Sources<P, C, L, K, O>,
) where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> Option<f32>,
{
    let Sources {
        paint,
        contents,
        kept,
        opacity,
        ..
    } = sources;
    if let Some((id, _)) = workspace {
        tiles(elements, stage, id, paint, contents);
    }
    // Closing tiles and the tiles' rings lie beneath the floats; what closes
    // of the floats, and of a fullscreen window over them, lies above.
    let under = |c: &Closing| !c.floating && !c.fullscreen;
    closing(elements, stage, kept, opacity, under);
    // The hint of what is carried across the overview goes with it, on top.
    let in_row = stage.layout.carried_small().is_none();
    let mut hint = in_row.then(|| drop_hint(stage)).flatten();
    if let Some(workspace) = workspace {
        rings(elements, stage, workspace.0, paint);
        floats(elements, stage, workspace, paint, contents, true, &mut hint);
    }
    closing(elements, stage, kept, opacity, |c| !under(c));
    // A hint on a monitor the carried window is not of goes here.
    elements.extend(hint.into_iter().flatten());
}

/// Appends all the monitor's workspaces over the dimmed wallpaper, each drawn
/// as the layout's zoom has it.
fn overview<P, C, L, K, O>(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    progress: f64,
    shown: Option<WorkspaceId>,
    sources: &mut Sources<P, C, L, K, O>,
) where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> Option<f32>,
{
    let layout = stage.layout;
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let mut dim = Element::new(Content::Fill, whole, config::OVERVIEW_DIM.0);
    dim.opacity = config::OVERVIEW_DIM.1 * progress as f32;
    elements.push(dim);
    for id in layout.overview_rows(stage.monitor) {
        let (Some(workspace), Some(zoom)) = (layout.workspace(id), layout.zoom(id)) else {
            continue;
        };
        let zoom = zoom.local(stage.origin);
        // What of the monitor at full size is in sight drawn so.
        let from = zoom.back(whole.loc);
        let to = zoom.back(layout::Point {
            x: whole.right(),
            y: whole.bottom(),
        });
        let sight = Rect::new(from.x, from.y, to.x - from.x, to.y - from.y);
        let row = Stage {
            sight: Some(sight),
            ..stage
        };
        backdrop(elements, stage, id, progress as f32, shown == Some(id));
        let first = elements.len();
        shadows(elements, row, id, &sources.paint);
        if shown == Some(id) {
            closing_shadows(elements, row);
            current(elements, row, Some((id, workspace)), sources);
        } else {
            let (paint, contents) = (&sources.paint, &mut sources.contents);
            tiles(elements, row, id, paint, contents);
            floats(
                elements,
                row,
                (id, workspace),
                paint,
                contents,
                false,
                &mut None,
            );
        }
        zoomed(elements, first, zoom);
    }
}

/// Appends the panel a workspace lies on in the overview, there to drop on
/// when empty too; the `current` one with a line around it.
fn backdrop(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    id: WorkspaceId,
    progress: f32,
    current: bool,
) {
    let Some(rect) = stage.layout.overview_backdrop(id) else {
        return;
    };
    let rect = local(rect, stage.origin);
    let (colour, opacity) = config::OVERVIEW_BACKDROP;
    let part = |content, colour, opacity| {
        let mut part = Element::new(content, rect, colour);
        part.opacity = opacity * progress;
        part.corner_radius = config::OVERVIEW_BACKDROP_RADIUS;
        part
    };
    elements.push(part(Content::Fill, colour, opacity));
    let look = &stage.look;
    let (others, marked) = config::OVERVIEW_BACKDROP_LINE;
    let (width, (colour, opacity)) = match current {
        true => (marked, (look.focus_ring, 1.0)),
        false => (others, config::OVERVIEW_BACKDROP_EDGE),
    };
    elements.push(part(ring_content(look, width), colour, opacity));
}

/// Fades the applets among `elements[from..]`, what lies beneath the windows,
/// as the overview opens: all but what covers the monitor, the wallpaper.
pub(super) fn fade_applets(elements: &mut Vec<Element>, stage: Stage<'_>, from: usize) {
    let Some(progress) = stage.layout.overview_progress(stage.monitor) else {
        return;
    };
    let strength = 1.0 - progress as f32;
    let whole = Rect::new(0, 0, stage.size.w, stage.size.h);
    let mut kept = from;
    for at in from..elements.len() {
        let rect = elements[at].rect;
        let covers = rect.loc.x <= 0
            && rect.loc.y <= 0
            && rect.right() >= whole.right()
            && rect.bottom() >= whole.bottom();
        if !covers {
            elements[at].opacity *= strength;
        }
        if covers || strength > 0.0 {
            elements.swap(kept, at);
            kept += 1;
        }
    }
    elements.truncate(kept);
}

/// Appends the window the pointer carries across the overview, above all,
/// with where it would land. On each monitor it reaches into.
pub(super) fn lifted<P, C, L, K, O>(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    sources: &mut Sources<P, C, L, K, O>,
) where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> Option<f32>,
{
    let Some((window, full, drawn)) = stage.layout.carried_small() else {
        return;
    };
    elements.extend(drop_hint(stage).into_iter().flatten());
    // Built at full size where the layout has it, then drawn under the
    // pointer. All of it, wherever that is.
    let (full, drawn) = (local(full, stage.origin), local(drawn, stage.origin));
    let stage = Stage {
        sight: Some(full),
        ..stage
    };
    let (Some(placement), Some(at)) = (stage.layout.placement(window), stage.layout.drawn(window))
    else {
        return;
    };
    let first = elements.len();
    // It comes up off the others as it is taken.
    let strength = stage.look.shadow.floating_at(1.0);
    let one = (window, at, placement.fullscreen);
    cast(elements, stage, one, strength);
    append_window(elements, stage, one, &sources.paint, &mut sources.contents);
    let more = (drawn.size.w / 40, drawn.size.h / 40);
    let up = Rect::new(
        drawn.loc.x - more.0 / 2,
        drawn.loc.y - more.1 / 2,
        drawn.size.w + more.0,
        drawn.size.h + more.1,
    );
    zoomed(elements, first, Zoom::fit(full, up));
}
