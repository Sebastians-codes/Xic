//! The pointer, where xic draws it itself: on the machine's display there is
//! no host to. It goes on the display's cursor plane where that takes it, and
//! else last into the monitor's scene, so that a motion damages only where it
//! was and where it is. A client's cursor surface is drawn like
//! any surface; a shape comes from the user's cursor theme, read when first
//! shown, or is xic's own arrow where the theme has none.

use layout::{Point, Rect, Size};

use super::{Backend, EventLoop};
use crate::backend::xcursor::Themes;
use crate::render::arrow::arrow;
use crate::render::scale;
use crate::render::scene::{Content, Element, Scene, intersection};
use crate::render::xcursor::{self, Picture};
use crate::server::{ClientPixels, Cursor, shape_name};

/// `wp_cursor_shape_device_v1`'s number of it.
const CROSSHAIR: u32 = 8;
const DEFAULT: u32 = 1;

/// Where cursors are looked for, and their nominal size at scale 1.
pub(super) struct Drawing {
    themes: Themes,
    size: u32,
    /// Where the pointer was when last looked.
    at: Option<Point>,
    /// Whether the monitors show it; else only captures that ask for it.
    shown: bool,
}

/// The picture of the shape called `name` at `size`: the theme's, its
/// default's where it lacks that one, else our own arrow.
fn read(themes: &Themes, name: &str, size: u32) -> Picture {
    let names = [name, "default", "left_ptr"];
    let found = names.iter().find_map(|name| {
        let file = themes.read(name)?;
        xcursor::read(&file, size)
    });
    found.unwrap_or_else(|| arrow(size))
}

impl EventLoop {
    /// Draws the pointer into what the monitors show from now on, with the
    /// cursors of `themes` at `size`.
    pub fn draw_pointer(&mut self, themes: Themes, size: u32) {
        self.use_pointer(themes, size, true);
        self.desktop.redraw();
    }

    /// Has the pointer drawn like that into captures that ask for it, where a
    /// host draws it on the screen.
    pub fn capture_pointer(&mut self, themes: Themes, size: u32) {
        self.use_pointer(themes, size, false);
    }

    fn use_pointer(&mut self, themes: Themes, size: u32, shown: bool) {
        self.drawing = Some(Drawing {
            themes,
            size: size.clamp(1, 256),
            at: None,
            shown,
        });
    }

    /// Where we draw the pointer: whether it moved or a client changed what
    /// it looks like, so that the picture has to be taken again. Where a host
    /// draws it, `tell_host` has heard of the latter.
    pub(super) fn heed_pointer(&mut self) {
        let Some(drawing) = self.drawing.as_mut().filter(|d| d.shown) else {
            return;
        };
        let at = self.desktop.pointer();
        let moved = std::mem::replace(&mut drawing.at, at) != at;
        if std::mem::take(&mut self.server.shared.cursor_changed) || moved {
            self.desktop.redraw();
        }
    }

    /// The pointer on what monitor `number` is shown, where we draw it.
    pub(super) fn show_pointer(&mut self, number: u32, scene: &mut Scene) {
        if self.drawing.as_ref().is_some_and(|d| d.shown) {
            self.add_pointer(number, scene);
        }
    }

    /// Appends the pointer to `scene`, the finished picture of monitor
    /// `number`, if we can draw it and any of it falls there.
    pub(super) fn add_pointer(&mut self, number: u32, scene: &mut Scene) {
        let (Some(_), Some(at)) = (&self.drawing, self.desktop.pointer()) else {
            return;
        };
        let Some(monitor) = self.desktop.monitor(number) else {
            return;
        };
        let (origin, factor) = (monitor.origin(), monitor.scale());
        let local = Point {
            x: at.x.saturating_sub(origin.x),
            y: at.y.saturating_sub(origin.y),
        };
        let from = scene.elements.len();
        match self.cursor() {
            Cursor::Hidden => {}
            Cursor::Default => self.add_shape(1, local, factor, scene),
            Cursor::Shape(shape) => self.add_shape(shape, local, factor, scene),
            Cursor::Surface { .. } => {
                self.server
                    .compose_cursor((local.x, local.y), &mut scene.elements);
                scale::elements(&mut scene.elements[from..], factor);
            }
        }
        keep_those_on(scene, from);
    }

    /// How the pointer looks: a crosshair while the user picks a screenshot,
    /// whatever the program under it wants.
    pub(super) fn cursor(&self) -> Cursor {
        match self.desktop.picking() {
            true if self.desktop.choosing() => Cursor::Shape(DEFAULT),
            true => Cursor::Shape(CROSSHAIR),
            false if self.hid || self.server.cursor_blank() => Cursor::Hidden,
            false => self.server.shared.cursor,
        }
    }

    /// Hides or shows the pointer as typing and resting have it: not where a
    /// client has locked or confined it, as games do.
    pub(super) fn heed_hiding(&mut self) {
        let hid = self.desktop.heed_cursor(self.server.shared.held.is_some());
        if std::mem::replace(&mut self.hid, hid) != hid {
            self.server.shared.cursor_changed = true;
        }
    }

    /// Appends the pointer to `scene` as [`Self::add_pointer`] does, unless
    /// `takes` shows it apart from the picture.
    pub(super) fn add_pointer_apart(
        &mut self,
        number: u32,
        scene: &mut Scene,
        takes: impl FnOnce(&mut Backend, &[Element], &mut ClientPixels<'_>) -> bool,
    ) {
        // A host draws it: only captures have it from us.
        if self.drawing.as_ref().is_some_and(|d| !d.shown) {
            return;
        }
        let from = scene.elements.len();
        self.add_pointer(number, scene);
        let mut pixels = self.server.pixels();
        if takes(&mut self.backend, &scene.elements[from..], &mut pixels) {
            scene.elements.truncate(from);
        }
        pixels.finish();
    }

    /// A shape of ours, in the window's own pixels so that it stays sharp.
    fn add_shape(&mut self, shape: u32, at: Point, factor: u32, scene: &mut Scene) {
        let Some(drawing) = &self.drawing else {
            return;
        };
        let size = scale::physical(drawing.size as i32, factor).max(1) as u32;
        let pictures = &mut self.server.shared.cursor_pictures;
        if pictures.shown(shape, size).is_none() {
            let picture = read(&drawing.themes, shape_name(shape), size);
            pictures.keep(shape, size, picture);
        }
        let Some((shown, picture)) = pictures.shown(shape, size) else {
            return;
        };
        let corner = |v: i32, hot: i32| scale::physical(v, factor).saturating_sub(hot);
        let rect = Rect::new(
            corner(at.x, picture.hot.0),
            corner(at.y, picture.hot.1),
            picture.width,
            picture.height,
        );
        let element = Element::new(Content::Surface(shown), rect, 0);
        scene.elements.push(element);
    }
}

/// Drops the elements from `from` on that miss the scene.
fn keep_those_on(scene: &mut Scene, from: usize) {
    let Size { w, h } = scene.size;
    let whole = Rect::new(0, 0, w, h);
    let mut kept = from;
    for at in from..scene.elements.len() {
        let seen = intersection(scene.elements[at].bounds(), whole).size;
        if seen.w > 0 && seen.h > 0 {
            scene.elements[kept] = scene.elements[at];
            kept += 1;
        }
    }
    scene.elements.truncate(kept);
}
