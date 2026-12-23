//! The scene: what is on a monitor, back to front, in the monitor's own
//! logical coordinates. Pure. Every element carries the effect parameters,
//! neutral while effects are off, so that adding effects changes no caller.

mod decor;
mod fading;
mod look;
pub mod picking;
mod sole;
mod windows;

use std::fmt::Write;
use std::time::Duration;

pub use decor::shadow;
use decor::{effects, focus_ring};
use fading::{closing, closing_shadows};
use layout::{Layout, MonitorName, Point, Rect, Size, WindowId};
pub use look::{Look, ShadowLook};
pub use sole::{Refused, beneath, sole, why_not};
pub use windows::{Cover, alone, cover};
use windows::{drop_hint, floats, rings, shadows, tiles};

use super::blur::Blur;
use crate::config;
use crate::desktop::fades::{Closing, Fades};
use crate::server::{ClientId, WindowRef};
use crate::surface::{HISTORY, SurfaceId, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Fill,
    /// A frame of this width inside the rectangle.
    Border(i32),
    /// The same in two colours: the element's, running to `end` along `angle`
    /// degrees.
    Gradient {
        width: i32,
        end: u32,
        angle: i32,
    },
    /// The soft shadow of the rectangle with its corners, `blur` wide on either
    /// side of its edge and `offset` below it, drawn only outside the rectangle.
    Shadow {
        blur: i32,
        offset: i32,
    },
    /// A number in blocks, centred in the rectangle.
    Number(u32),
    /// A client's surface, whose pixels are fetched while drawing.
    Surface(Shown),
    /// A piece of what a surface asked to have blurred behind it, over the
    /// element's rectangle. The CPU renderer draws no blur.
    Backdrop(Backdrop),
}

/// The blurred picture a piece is cut from: the surface's, of all of `area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backdrop {
    pub key: SurfaceKey,
    pub area: Rect,
    /// How strong, as the look has it: another strength, another picture.
    pub blur: Blur,
}

/// Names a client's surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceKey {
    pub client: ClientId,
    pub surface: SurfaceId,
}

/// A surface as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub key: SurfaceKey,
    /// The part of the buffer's upright picture shown over the element,
    /// `[x, y, width, height]` in 24.8 pixels of it.
    pub source: [i32; 4],
    /// How the buffer holds that picture.
    pub transform: Transform,
    /// Counts the changes of its content.
    pub version: u64,
    /// What the latest changes damaged, newest first, within the surface.
    pub recent: [Rect; HISTORY],
}

/// Where in its buffer's upright picture a surface's pixels come from, per
/// axis, in 16.16: both renderers sample by exactly this and then apply the
/// transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampling {
    /// Under the surface's first pixel.
    pub origin: [u32; 2],
    /// From one pixel to the next.
    pub step: [u32; 2],
}

impl Sampling {
    /// The position under pixel `at` of one axis.
    pub fn position(&self, axis: usize, at: i32) -> u64 {
        let at = u64::from(at.max(0).cast_unsigned());
        u64::from(self.origin[axis]) + at * u64::from(self.step[axis])
    }
}

impl Shown {
    /// For a surface shown `size` large.
    pub fn sampling(&self, size: (i32, i32)) -> Sampling {
        let [x, y, w, h] = self.source.map(|v| u64::from(v.max(0).cast_unsigned()));
        let narrow = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        let step = |crop: u64, length: i32| narrow((crop << 8) / u64::from(length.max(1) as u32));
        Sampling {
            origin: [narrow(x << 8), narrow(y << 8)],
            step: [step(w, size.0), step(h, size.1)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    pub content: Content,
    pub rect: Rect,
    /// `0xRRGGBB`.
    pub colour: u32,
    /// About the rectangle's centre; 1 is neutral.
    pub scale: f32,
    /// 1 is neutral.
    pub opacity: f32,
    /// Nothing is drawn outside it.
    pub clip: Option<Rect>,
    pub corner_radius: i32,
    /// Blur what is behind.
    pub blur: bool,
}

impl Element {
    pub fn new(content: Content, rect: Rect, colour: u32) -> Self {
        Element {
            content,
            rect,
            colour,
            scale: 1.0,
            opacity: 1.0,
            clip: None,
            corner_radius: 0,
            blur: false,
        }
    }

    /// The rectangle after scaling.
    pub fn scaled(&self) -> Rect {
        if self.scale == 1.0 {
            return self.rect;
        }
        let resize = |length: i32| (length as f32 * self.scale).round() as i32;
        let (w, h) = (resize(self.rect.size.w), resize(self.rect.size.h));
        let x = self.rect.loc.x + (self.rect.size.w - w) / 2;
        let y = self.rect.loc.y + (self.rect.size.h - h) / 2;
        Rect::new(x, y, w, h)
    }

    /// What its corners are rounded of: what it is clipped to, else itself.
    pub fn shape(&self) -> Rect {
        self.clip.unwrap_or_else(|| self.scaled())
    }

    /// The area it can draw on.
    pub fn bounds(&self) -> Rect {
        let mut area = self.scaled();
        if let Content::Shadow { blur, offset } = self.content {
            area = Rect::new(
                area.loc.x - blur,
                area.loc.y + offset - blur,
                area.size.w + 2 * blur,
                area.size.h + 2 * blur,
            );
        }
        match self.clip {
            Some(clip) => intersection(area, clip),
            None => area,
        }
    }
}

/// The common part of two rectangles; empty (zero size) when they miss.
pub fn intersection(a: Rect, b: Rect) -> Rect {
    let x = a.loc.x.max(b.loc.x);
    let y = a.loc.y.max(b.loc.y);
    let w = (a.right().min(b.right()) - x).max(0);
    let h = (a.bottom().min(b.bottom()) - y).max(0);
    Rect::new(x, y, w, h)
}

#[derive(Debug, Default, PartialEq)]
pub struct Scene {
    pub size: Size,
    pub elements: Vec<Element>,
    /// A client's fullscreen window covers all of the monitor.
    pub fullscreen: bool,
}

impl Scene {
    /// Copies another scene, reusing the memory.
    pub fn copy_from(&mut self, other: &Scene) {
        self.size = other.size;
        self.fullscreen = other.fullscreen;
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
    /// The background and bottom layers.
    Beneath,
    /// The top layer: above the windows, but not a fullscreen one.
    Top,
    Overlay,
    /// The popups of layer surfaces: over all windows and layers.
    Popups,
    /// What is being dragged: over everything.
    Drag,
}

/// How a window is to be painted.
#[derive(Clone, Copy, Debug)]
pub enum Paint {
    /// A demo window.
    Demo { colour: u32, number: u32 },
    /// A client's: what it shows is asked for. An `opaque` one is not seen
    /// through, whatever windows' opacity is.
    Client { opaque: bool },
}

/// Whether the window a monitor's workspace has focused is fullscreen, and so
/// over its top layer.
pub fn covers_top(layout: &Layout, monitor: &MonitorName) -> bool {
    let shown = layout.shown_on(monitor).and_then(|ws| layout.workspace(ws));
    shown.is_some_and(|ws| ws.strip_fullscreen())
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
    pub look: &'a Look,
    /// Windows growing in and shrinking out, at this time.
    pub fades: &'a Fades,
    pub now: Duration,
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
        if let Content::Backdrop(backdrop) = &mut element.content {
            backdrop.area = local(backdrop.area, origin);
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
        Paint::Client { .. } => {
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
        element.corner_radius = radius;
        element.opacity *= opacity;
    }
}

/// Appends a plane of layer surfaces, each surface with the layers' corners.
fn plane(
    elements: &mut Vec<Element>,
    look: &Look,
    (which, origin): (Plane, Point),
    layers: &mut impl FnMut(Plane, &mut Vec<Element>),
) {
    let from = elements.len();
    layers(which, elements);
    shift(&mut elements[from..], origin);
    for element in &mut elements[from..] {
        element.corner_radius = look.layer_corner_radius;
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
    /// Whether a client window is never seen through.
    pub opaque: O,
}

/// Rebuilds `scene` with what the stage's monitor shows; popups and what is
/// dragged come from every monitor, for those that reach here.
pub fn build<P, C, L, K, O>(scene: &mut Scene, stage: Stage<'_>, sources: Sources<P, C, L, K, O>)
where
    P: Fn(WindowId) -> Paint,
    C: FnMut(WindowId, Rect, bool, &mut Vec<Element>),
    L: FnMut(Plane, &mut Vec<Element>),
    K: FnMut(WindowRef, Rect, &mut Vec<Element>),
    O: Fn(WindowRef) -> bool,
{
    let Sources {
        paint,
        mut contents,
        mut layers,
        mut kept,
        opaque,
    } = sources;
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
    plane(elements, look, (Plane::Beneath, origin), &mut layers);
    let covered = covers_top(layout, monitor);
    if covered {
        plane(elements, look, (Plane::Top, origin), &mut layers);
    }
    // The workspace sliding away, while another takes its place.
    let found = |id| Some((id, layout.workspace(id)?));
    let leaving = layout.leaving(monitor).and_then(found);
    let workspace = shown.and_then(found);
    scene.fullscreen = workspace.is_some_and(|(_, w)| windows::covering(stage, w, &paint));
    for (_, any) in [leaving, workspace].into_iter().flatten() {
        shadows(elements, stage, any, &paint);
    }
    if !scene.fullscreen {
        closing_shadows(elements, stage);
    }
    if let Some(leaving) = leaving {
        tiles(elements, stage, leaving.1, &paint, &mut contents);
        floats(elements, stage, leaving, &paint, &mut contents, false);
    }
    if let Some((_, w)) = workspace {
        tiles(elements, stage, w, &paint, &mut contents);
    }
    // Closing tiles and the tiles' rings lie beneath the floats; what closes
    // of the floats, and of a fullscreen window over them, lies above.
    let under = |c: &Closing| !c.floating && !c.fullscreen;
    closing(elements, stage, &mut kept, &opaque, under);
    if let Some(workspace) = workspace {
        rings(elements, stage, workspace.1, &paint);
        floats(elements, stage, workspace, &paint, &mut contents, true);
    }
    closing(elements, stage, &mut kept, &opaque, |c| !under(c));
    elements.extend(drop_hint(stage));
    if !covered {
        plane(elements, look, (Plane::Top, origin), &mut layers);
    }
    plane(elements, look, (Plane::Overlay, origin), &mut layers);
    let from = elements.len();
    popups(layout, elements, &mut contents);
    layers(Plane::Popups, elements);
    layers(Plane::Drag, elements);
    shift(&mut elements[from..], origin);
    for element in elements {
        if let Content::Backdrop(backdrop) = &mut element.content {
            backdrop.blur = look.blur;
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
        let Some(workspace) = layout.workspace(id) else {
            continue;
        };
        let tiled = workspace.columns().iter().flat_map(|c| c.windows());
        let floats = workspace.floating().iter();
        let floats = floats.filter(|&&w| !layout.float_hidden(id, w));
        for &window in tiled.chain(floats) {
            if let Some(drawn) = layout.drawn(window) {
                contents(window, drawn, true, elements);
            }
        }
    }
}

#[cfg(test)]
mod tests;
