//! The pointer over our window looks as the client under it wants; and the
//! buffers of small pictures such as it.

use std::io;

use wire::proto::{
    wl_buffer, wl_compositor, wl_pointer, wl_shm, wl_shm_pool, wl_surface,
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};

use super::Nested;
use super::objects::Role;
use crate::backend::shm::Mapping;

/// What to look like.
#[derive(Debug, Clone, Copy)]
pub enum HostCursor<'a> {
    Shape(u32),
    Hidden,
    /// Premultiplied ARGB rows.
    Image {
        size: (i32, i32),
        hotspot: (i32, i32),
        pixels: &'a [u32],
    },
}

/// What was asked for last, to put it back when the pointer returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Shape(u32),
    Hidden,
    Image((i32, i32)),
}

impl Default for Kept {
    fn default() -> Self {
        Kept::Shape(wp_cursor_shape_device_v1::shape::DEFAULT)
    }
}

/// A buffer holding a small picture, its pool and the pixels' memory.
pub struct Picture {
    pool: u32,
    buffer: u32,
    _mapping: Mapping,
}

impl Picture {
    pub(super) fn buffer(&self) -> u32 {
        self.buffer
    }
}

#[derive(Default)]
pub struct Cursors {
    kept: Kept,
    /// The pointer's latest enter serial, while it is on our window.
    pub entered: Option<u32>,
    surface: u32,
    /// What the cursor surface shows.
    image: Option<Picture>,
}

impl Nested {
    pub fn set_cursor(&mut self, cursor: HostCursor<'_>) -> io::Result<()> {
        self.cursors.kept = match cursor {
            HostCursor::Shape(shape) => Kept::Shape(shape),
            HostCursor::Hidden => Kept::Hidden,
            HostCursor::Image {
                size,
                hotspot,
                pixels,
            } => {
                self.draw_cursor(size, pixels)?;
                Kept::Image(hotspot)
            }
        };
        self.apply_cursor()
    }

    /// Shows the kept cursor, if the pointer is on our window.
    pub(super) fn apply_cursor(&mut self) -> io::Result<()> {
        let Some(serial) = self.cursors.entered else {
            return Ok(());
        };
        let pointer = self.setup.pointer;
        match self.cursors.kept {
            Kept::Shape(shape) => self.shape_cursor(serial, shape),
            Kept::Hidden => {
                self.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0))
            }
            Kept::Image((x, y)) => {
                let surface = Some(self.cursors.surface);
                self.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, surface, x, y))
            }
        }
    }

    /// Asks the host for one of its own cursors.
    fn shape_cursor(&mut self, serial: u32, shape: u32) -> io::Result<()> {
        let (manager, pointer) = (self.setup.cursor_manager, self.setup.pointer);
        if manager == 0 {
            return Ok(());
        }
        if self.setup.cursor_device == 0 {
            let device = self.objects.add(Role::CursorDevice)?;
            self.setup.cursor_device = device;
            self.send(|out| {
                wp_cursor_shape_manager_v1::req::get_pointer(out, manager, device, pointer)
            })?;
        }
        let device = self.setup.cursor_device;
        self.send(|out| wp_cursor_shape_device_v1::req::set_shape(out, device, serial, shape))
    }

    /// Puts the pixels on our cursor surface.
    fn draw_cursor(&mut self, size: (i32, i32), pixels: &[u32]) -> io::Result<()> {
        if self.cursors.surface == 0 {
            let surface = self.objects.add(Role::Surface)?;
            let compositor = self.setup.compositor;
            self.send(|out| wl_compositor::req::create_surface(out, compositor, surface))?;
            self.cursors.surface = surface;
        }
        let picture = self.picture_buffer(size, pixels)?;
        let (buffer, surface) = (picture.buffer, self.cursors.surface);
        let (w, h) = size;
        self.send(|out| {
            wl_surface::req::attach(out, surface, Some(buffer), 0, 0)?;
            wl_surface::req::damage_buffer(out, surface, 0, 0, w, h)?;
            wl_surface::req::commit(out, surface)
        })?;
        match self.cursors.image.replace(picture) {
            // The new buffer replaced it on the surface already.
            Some(old) => self.drop_picture(old),
            None => Ok(()),
        }
    }

    /// A buffer of premultiplied ARGB rows to attach to a surface.
    pub(super) fn picture_buffer(
        &mut self,
        (w, h): (i32, i32),
        pixels: &[u32],
    ) -> io::Result<Picture> {
        let mut mapping = Mapping::new(pixels.len())?;
        mapping.pixels().copy_from_slice(pixels);
        let (pool, buffer) = (
            self.objects.add(Role::Pool)?,
            self.objects.add(Role::CursorBuffer)?,
        );
        let shm = self.setup.shm;
        let (fd, bytes) = (mapping.share()?, mapping.bytes() as i32);
        self.send(|out| {
            wl_shm::req::create_pool(out, shm, pool, fd, bytes)?;
            let format = wl_shm::format::ARGB8888;
            wl_shm_pool::req::create_buffer(out, pool, buffer, 0, w, h, w * 4, format)
        })?;
        Ok(Picture {
            pool,
            buffer,
            _mapping: mapping,
        })
    }

    pub(super) fn drop_picture(&mut self, picture: Picture) -> io::Result<()> {
        self.send(|out| {
            wl_buffer::req::destroy(out, picture.buffer)?;
            wl_shm_pool::req::destroy(out, picture.pool)
        })
    }
}
