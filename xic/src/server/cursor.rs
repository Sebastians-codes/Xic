//! What the pointer looks like: the surface under it decides, as a shape or
//! as a surface of its own.

use super::{ClientId, Cx, Server};
use crate::render::scene::Element;
use crate::surface::SurfaceId;
use crate::surface::shm::{Memory, XRGB8888};

/// What themes call each `wp_cursor_shape_device_v1.shape`, from 1.
const SHAPES: [&str; 36] = [
    "default",
    "context-menu",
    "help",
    "pointer",
    "progress",
    "wait",
    "cell",
    "crosshair",
    "text",
    "vertical-text",
    "alias",
    "copy",
    "move",
    "no-drop",
    "not-allowed",
    "grab",
    "grabbing",
    "e-resize",
    "n-resize",
    "ne-resize",
    "nw-resize",
    "s-resize",
    "se-resize",
    "sw-resize",
    "w-resize",
    "ew-resize",
    "ns-resize",
    "nesw-resize",
    "nwse-resize",
    "col-resize",
    "row-resize",
    "all-scroll",
    "zoom-in",
    "zoom-out",
    "dnd-ask",
    "all-resize",
];

pub fn shape_name(shape: u32) -> &'static str {
    let at = (shape as usize).checked_sub(1);
    at.and_then(|at| SHAPES.get(at))
        .copied()
        .unwrap_or(SHAPES[0])
}

/// The widest or highest cursor or drag icon passed on.
const MOST: i32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Hidden,
    /// A `wp_cursor_shape_device_v1.shape`.
    Shape(u32),
    Surface {
        client: ClientId,
        surface: SurfaceId,
        hotspot: (i32, i32),
    },
}

impl Cx<'_> {
    /// Whether this client may say what the pointer looks like: it is over
    /// one of its surfaces, and it names the pointer's enter, which stays
    /// good however much input follows, or other input it was sent lately.
    pub fn may_point(&self, serial: u32) -> bool {
        let over = self.shared.seat.pointer.map(|u| u.hit.client) == Some(self.client);
        let named = self.resources.entered == Some(serial) || self.resources.input.holds(serial);
        over && named
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.cursor_in_sight(self.shared.cursor, false);
        self.cursor_in_sight(cursor, true);
        self.shared.cursor = cursor;
        self.shared.cursor_changed = true;
    }

    /// A cursor surface of ours is in sight while it is the cursor, so it
    /// gets its frame callbacks.
    fn cursor_in_sight(&mut self, cursor: Cursor, shown: bool) {
        match cursor {
            Cursor::Surface {
                client, surface, ..
            } if client == self.client => {
                if let Some(s) = self.resources.surfaces.get_mut(surface) {
                    s.shown = shown;
                }
            }
            _ => {}
        }
    }

    /// A commit to the surface that is the cursor changes it.
    pub fn cursor_committed(&mut self, committed: SurfaceId) {
        if matches!(self.shared.cursor, Cursor::Surface { client, surface, .. }
            if client == self.client && surface == committed)
        {
            self.shared.cursor_changed = true;
        }
    }

    /// A surface's own pixels as premultiplied ARGB, and their size.
    pub(super) fn surface_pixels(
        &mut self,
        surface: SurfaceId,
        into: &mut Vec<u32>,
    ) -> Option<(i32, i32)> {
        let current = &self.resources.surfaces.get(surface)?.current;
        let buffer = self.resources.shm.buffer(current.buffer?.buffer)?;
        let pool = match buffer.memory {
            Memory::Pool(pool) => pool,
            Memory::Pixel(pixel) => {
                into.clear();
                into.push(pixel.argb());
                return Some((1, 1));
            }
            // It can't be read: the host shows its own.
            Memory::Dmabuf(_) => return None,
        };
        let (layout, turn) = (buffer.layout, current.turn());
        let upright = turn.turned((layout.width, layout.height));
        let (width, height) = (upright.0.min(MOST), upright.1.min(MOST));
        into.clear();
        into.resize((width * height) as usize, 0);
        let mapping = &self.resources.shm.pool_mut(pool)?.mapping;
        for (y, row) in into.chunks_mut(width as usize).enumerate() {
            // A turned cursor's row is no row of its buffer.
            let run = if turn.is_normal() { row.len() } else { 1 };
            for (x, pixels) in row.chunks_mut(run).enumerate() {
                let (x, y) = turn.texel(((x * run) as i32, y as i32), upright);
                let at = layout.offset as usize + y as usize * layout.stride as usize;
                mapping.read_words(at + x as usize * 4, pixels).ok()?;
            }
        }
        if layout.format == XRGB8888 {
            into.iter_mut().for_each(|p| *p |= 0xff00_0000);
        }
        Some((width, height))
    }
}

impl Server {
    /// Whether the cursor is a surface showing nothing, which is how some
    /// programs, GTK's among them, ask for none.
    pub fn cursor_blank(&self) -> bool {
        let Cursor::Surface {
            client, surface, ..
        } = self.shared.cursor
        else {
            return false;
        };
        let owner = self.client(client);
        let surface = owner.and_then(|c| c.resources.surfaces.get(surface));
        surface.is_some_and(|s| s.current.buffer.is_none())
    }

    /// Appends the cursor surface with the pointer at `at`, in logical
    /// pixels: its hotspot, which its commits' offsets move, lies there.
    pub fn compose_cursor(&self, at: (i32, i32), out: &mut Vec<Element>) {
        let Cursor::Surface {
            client,
            surface,
            hotspot,
        } = self.shared.cursor
        else {
            return;
        };
        let found = self.client(client);
        let Some((owner, shown)) =
            found.and_then(|c| Some((c, c.resources.surfaces.get(surface)?)))
        else {
            return;
        };
        let (dx, dy) = shown.current.offset;
        let origin = (
            at.0.saturating_sub(hotspot.0).saturating_add(dx),
            at.1.saturating_sub(hotspot.1).saturating_add(dy),
        );
        self.compose_tree(client, owner, surface, origin, out);
    }

    /// Reads the current cursor surface; `None` if there's nothing to show.
    pub fn cursor_image(&mut self, into: &mut Vec<u32>) -> Option<(i32, i32)> {
        let Cursor::Surface {
            client, surface, ..
        } = self.shared.cursor
        else {
            return None;
        };
        let mut size = None;
        self.on_client(client, |cx| {
            size = cx.surface_pixels(surface, into);
            Ok(())
        });
        size
    }

    /// Our own cursor of the shape given, while the pointer drags a window,
    /// and the usual one again after. Configures are paced for as long.
    pub fn drag_cursor(&mut self, shape: Option<u32>) {
        let dragged = shape.is_some();
        match shape.map(Cursor::Shape) {
            Some(cursor) if self.shared.cursor != cursor => {
                self.reset_cursor();
                self.shared.cursor = cursor;
                self.shared.cursor_changed = true;
            }
            None if self.shared.paced => self.reset_cursor(),
            _ => {}
        }
        self.shared.paced = dragged;
    }

    /// Our own cursor of the shape given while the pointer is on a window's
    /// border, and the usual one again beside it. Not while a client's press
    /// or a drag has the pointer.
    pub fn border_cursor(&mut self, shape: Option<u32>) {
        let free = !self.shared.paced && self.shared.seat.buttons.is_empty();
        let cursor = shape.filter(|_| free).map(Cursor::Shape);
        let had = std::mem::replace(&mut self.shared.on_border, cursor.is_some());
        match cursor {
            Some(cursor) if self.shared.cursor != cursor => {
                self.reset_cursor();
                self.shared.cursor = cursor;
                self.shared.cursor_changed = true;
            }
            None if had && !self.shared.paced => self.reset_cursor(),
            _ => {}
        }
    }

    /// The pointer moved to another client's surface or none: until that one
    /// says otherwise, it looks as usual.
    pub(super) fn reset_cursor(&mut self) {
        if let Cursor::Surface { client, .. } = self.shared.cursor {
            self.on_client(client, |cx| {
                cx.set_cursor(Cursor::Default);
                Ok(())
            });
        }
        if self.shared.cursor != Cursor::Default {
            self.shared.cursor = Cursor::Default;
            self.shared.cursor_changed = true;
        }
    }
}
