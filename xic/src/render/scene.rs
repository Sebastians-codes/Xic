//! The scene: what is on a monitor, back to front, in the monitor's own
//! logical coordinates. Pure. Every element carries the effect parameters,
//! neutral while effects are off, so that adding effects changes no caller.

mod decor;
mod element;
mod fading;
mod look;
pub mod picking;
mod rows;
mod sole;
mod windows;
mod xray;
mod zoomed;

use std::fmt::Write;
use std::time::Duration;

use decor::{effects, focus_ring, ring_content};
pub use decor::{ring, shadow};
pub use element::{Backdrop, Content, Element, Frosted, Sampling, Shown, SurfaceKey, intersection};
pub use fading::fade_about;
use layout::{Layout, MonitorName, Point, Rect, Size, WindowId};
pub use look::{Look, ShadowLook};
pub use sole::{Refused, beneath, sole, why_not};
pub use windows::{Cover, alone, cover};
pub use xray::Xray;
pub use zoomed::zoomed;

use crate::config;
use crate::desktop::fades::Fades;
use crate::server::WindowRef;

#[derive(Debug, Default, PartialEq)]
pub struct Scene {
    pub size: Size,
    pub elements: Vec<Element>,
    /// A client's fullscreen window covers all of the monitor.
    pub fullscreen: bool,
    /// How many of the first elements are the wallpaper: the background and
    /// what lies on its layer.
    pub wallpaper: usize,
}

impl Scene {
    /// Copies another scene, reusing the memory.
    pub fn copy_from(&mut self, other: &Scene) {
        self.size = other.size;
        self.fullscreen = other.fullscreen;
        self.wallpaper = other.wallpaper;
        self.elements.clone_from(&other.elements);
    }

    /// One line per element, for snapshots.
    pub fn dump(&self) -> String {
        let mut text = format!("scene {}x{}\n", self.size.w, self.size.h);
        for e in &self.elements {
            let r = e.rect;
            // Writing to a String cannot fail.
            let _ = write!(
                text,
                "{:?} {},{} {}x{} #{:06x}",
                e.content, r.loc.x, r.loc.y, r.size.w, r.size.h, e.colour
            );
            if (e.scale, e.opacity, e.corner_radius, e.blur) != (1.0, 1.0, 0, false) {
                let _ = write!(
                    text,
                    " scale={} opacity={} radius={} blur={}",
                    e.scale, e.opacity, e.corner_radius, e.blur
                );
            }
            if let Some(c) = e.clip {
                let _ = write!(
                    text,
                    " clip={},{} {}x{}",
                    c.loc.x, c.loc.y, c.size.w, c.size.h
                );
            }
            text.push('\n');
        }
        text
    }
}

/// Where layer surfaces lie among the windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// The background layer.
    Wallpaper,
    /// The bottom layer: over the wallpaper, beneath the windows.
    Beneath,
    /// The top layer: above the windows, but not a fullscreen one.
    Top,
    Overlay,
    /// The popups of layer surfaces: over all windows and layers.
    Popups,
    /// What is being dragged: over everything.
    Drag,
    /// The titles of Alt+Tab's cards, which are over even that.
    Titles,
    /// No layer: what the shell has drawn for windows' titlebars, a piece at
    /// a time, from the corner of all.
    Piece(Piece),
}

/// What the shell draws of a titlebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// The icon and title of this window.
    Title(WindowRef),
    Mark(Mark),
}

/// What is on a titlebar's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Minimize,
    Maximize,
    /// Instead of that, on a window that is maximized.
    Restore,
    Close,
}

/// How a window is to be painted.
#[derive(Clone, Copy, Debug)]
pub enum Paint {
    /// A demo window.
    Demo { colour: u32, number: u32 },
    /// A client's: what it shows is asked for.
    Client(Own),
}

/// What a client's window has of its own, whatever windows have.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    pub opacity: Option<f32>,
    /// What lies behind it may show through what it draws.
    pub see_through: bool,
}

/// Whether the window a monitor's workspace has focused is fullscreen, and so
/// over its top layer.
pub fn covers_top(layout: &Layout, monitor: &MonitorName) -> bool {
    let shown = layout.shown_on(monitor).and_then(|ws| layout.workspace(ws));
    // The overview draws it small like the others: nothing is covered.
    layout.overview_progress(monitor).is_none() && shown.is_some_and(|ws| ws.strip_fullscreen())
}

/// What a scene is built of.
#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub layout: &'a Layout,
    pub monitor: &'a MonitorName,
    /// Where the monitor is among all: the layout's coordinates are of all of
    /// them, the scene's the monitor's own.
    pub origin: Point,
    pub size: Size,
    /// What of the monitor is in sight, where not all of it: a row of the
    /// overview shows more than the monitor at full size.
    pub sight: Option<Rect>,
    pub look: Look,
    /// Windows growing in and shrinking out, at this time.
    pub fades: &'a Fades,
    pub now: Duration,
    /// As the scene's; `build` counts it.
    pub wallpaper: usize,
}

/// A rectangle among all monitors as it lies on the one at `origin`.
fn local(rect: Rect, origin: Point) -> Rect {
    let (x, y) = (
        rect.loc.x.saturating_sub(origin.x),
        rect.loc.y.saturating_sub(origin.y),
    );
    Rect::new(x, y, rect.size.w, rect.size.h)
}

/// Brings elements placed among all monitors to the one at `origin`.
pub fn shift(elements: &mut [Element], origin: Point) {
    if origin == Point::default() {
        return;
    }
    for element in elements {
        element.rect = local(element.rect, origin);
        element.clip = element.clip.map(|c| local(c, origin));
        match &mut element.content {
            Content::Backdrop(backdrop) => backdrop.area = local(backdrop.area, origin),
            Content::Frosted(of) => {
                (of.monitor, of.drawn) = (local(of.monitor, origin), local(of.drawn, origin));
            }
            _ => {}
        }
    }
}

/// Appends a window and gives what was appended its corners and opacity.
fn append_window(
    elements: &mut Vec<Element>,
    rect: Rect,
    painted: Paint,
    (radius, opacity): (i32, f32),
    fullscreen: bool,
    contents: impl FnOnce(&mut Vec<Element>),
) {
    let from = elements.len();
    match painted {
        Paint::Demo { colour, number } => {
            elements.push(Element::new(Content::Fill, rect, colour));
            let number = Content::Number(number);
            elements.push(Element::new(number, rect, config::WINDOW_NUMBER));
        }
        Paint::Client(_) => {
            // A fullscreen window hides all there is behind it. Elsewhere
            // that shows wherever the client draws nothing or lets through.
            if fullscreen {
                let fill = Element::new(Content::Fill, rect, config::WINDOW_BACKGROUND);
                elements.push(fill);
            }
            contents(elements);
        }
    }
    for element in &mut elements[from..] {
        // What is cut to a part of the window keeps the corners it has.
        if element.clip.is_none_or(|clip| clip == rect) {
            element.corner_radius = radius;
        }
        // Seen through a faint window, the wallpaper is blurred as strongly.
        if !matches!(element.content, Content::Frosted(_)) {
            element.opacity *= opacity;
        }
    }
}

/// Appends a plane of layer surfaces, each surface with the layers' corners.
fn plane(
    elements: &mut Vec<Element>,
    stage: Stage<'_>,
    which: Plane,
    layers: &mut impl FnMut(Plane, &mut Vec<Element>),
) {
    let from = elements.len();
    layers(which, elements);
    shift(&mut elements[from..], stage.origin);
    if stage.look.xray.panels && which != Plane::Wallpaper {
        xray::frost(&mut elements[from..], stage.size);
    }
    for element in &mut elements[from..] {
        element.corner_radius = stage.look.layer_corner_radius;
    }
}

/// What a scene asks for beyond the layout: what windows show, what lies on
/// each plane, and what was kept of closed windows. Places are asked for and
/// answered among all monitors.
pub struct Sources<P, C, L, K, O> {
    pub paint: P,
    pub contents: C,
    pub layers: L,
    pub kept: K,
    /// What a client window has of its own.
    pub own: O,
}

/// Rebuilds `scene` with what the stage's monitor shows; popups and what is
/// dragged come from every monitor, for those that reach here.
pub fn build<P, C, L, K, O>(scene: &mut Scene, stage: Stage<'_>, sources: Sources<P, C, L, K, O>)
where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    L: FnMut(Plane, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> Own,
{
    let mut sources = sources;
    let Stage {
        layout,
        monitor,
        origin,
        size,
        look,
        ..
    } = stage;
    scene.size = size;
    scene.elements.clear();
    let shown = layout.shown_on(monitor);
    let whole = Rect::new(0, 0, size.w, size.h);
    let elements = &mut scene.elements;
    elements.push(Element::new(Content::Fill, whole, look.background));
    if let Some(shown) = shown {
        let number = Content::Number(shown.0 as u32 + 1);
        elements.push(Element::new(number, whole, config::WORKSPACE_NUMBER));
    }
    let layers = &mut sources.layers;
    for which in [Plane::Wallpaper, Plane::Beneath] {
        let from = elements.len();
        plane(elements, stage, which, layers);
        rows::fade_applets(elements, stage, from);
        if which == Plane::Wallpaper {
            scene.wallpaper = elements.len();
        }
    }
    let wallpaper = scene.wallpaper;
    let stage = Stage { wallpaper, ..stage };
    let covered = covers_top(layout, monitor);
    if covered {
        plane(elements, stage, Plane::Top, layers);
    }
    scene.fullscreen = rows::append(elements, stage, &mut sources);
    let (layers, contents) = (&mut sources.layers, &mut sources.contents);
    if !covered {
        plane(elements, stage, Plane::Top, layers);
    }
    plane(elements, stage, Plane::Overlay, layers);
    let from = elements.len();
    popups(layout, elements, contents);
    layers(Plane::Popups, elements);
    layers(Plane::Drag, elements);
    shift(&mut elements[from..], origin);
    for element in elements {
        match &mut element.content {
            Content::Backdrop(backdrop) => backdrop.blur = look.blur,
            Content::Frosted(of) => of.blur = look.blur,
            _ => {}
        }
    }
}

/// The popups of the windows every monitor shows: they lie over every window.
fn popups(
    layout: &Layout,
    elements: &mut Vec<Element>,
    contents: &mut impl FnMut(WindowId, Rect, bool, &mut Vec<Element>),
) {
    for id in layout.shown() {
        // The overview draws no window's popups: they would lie where the
        // window is at full size.
        let zoomed = layout.zoom(id).is_some();
        let Some(workspace) = layout.workspace(id).filter(|_| !zoomed) else {
            continue;
        };
        layout.each_tile_drawn(id, |window, drawn, _| {
            contents(window, drawn, true, elements);
        });
        for &window in workspace.floating() {
            if !layout.float_hidden(id, window)
                && let Some(drawn) = layout.float_drawn(id, window)
            {
                contents(window, drawn, true, elements);
            }
        }
    }
}

#[cfg(test)]
mod tests;
