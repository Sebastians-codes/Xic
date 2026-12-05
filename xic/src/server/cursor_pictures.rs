//! The pictures of xic's own cursors, once read: drawn like a surface's
//! pixels, under names no client's surface has.

use super::ClientId;
use crate::render::scene::{Shown, SurfaceKey};
use crate::render::xcursor::Picture;
use crate::surface::{HISTORY, SurfaceId, Transform};
use layout::Rect;

/// The client of the keys: no client ever gets this one.
const OWN: u32 = u32::MAX;

#[derive(Debug)]
struct Loaded {
    /// A `wp_cursor_shape_device_v1.shape`.
    shape: u32,
    /// The nominal size it was read for.
    size: u32,
    picture: Picture,
}

#[derive(Debug, Default)]
pub struct CursorPictures(Vec<Loaded>);

fn key(index: usize) -> SurfaceKey {
    SurfaceKey {
        client: ClientId::made(OWN),
        surface: SurfaceId::made(index as u32),
    }
}

impl CursorPictures {
    /// The picture of `shape` at `size`, if it has been read: how a scene
    /// shows all of it.
    pub fn shown(&self, shape: u32, size: u32) -> Option<(Shown, &Picture)> {
        let index = self
            .0
            .iter()
            .position(|l| (l.shape, l.size) == (shape, size))?;
        let picture = &self.0[index].picture;
        let shown = Shown {
            key: key(index),
            source: [0, 0, picture.width << 8, picture.height << 8],
            transform: Transform::default(),
            version: 0,
            recent: [Rect::default(); HISTORY],
        };
        Some((shown, picture))
    }

    pub fn keep(&mut self, shape: u32, size: u32, picture: Picture) {
        self.0.push(Loaded {
            shape,
            size,
            picture,
        });
    }

    /// The picture a key names, if it names one of these.
    pub fn of(&self, named: SurfaceKey) -> Option<&Picture> {
        let ours = named.client == ClientId::made(OWN);
        let index = ours.then(|| named.surface.index())?;
        self.0.get(index as usize).map(|l| &l.picture)
    }
}
