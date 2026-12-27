//! The windows a shell's layer surface shows small, where the shell wants
//! them: listed by its requests, in force from the surface's next commit. The
//! desktop draws them.

use layout::Rect;
use wire::proto::xic_shell_v1;

use crate::render::scene::SurfaceKey;
use crate::server::layers::LayerSurface;
use crate::server::{Cx, Fault, Server};

/// More than fit any monitor.
const MOST: usize = 64;

/// A window by its number for the shell, and its place from the surface's
/// corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub window: u32,
    pub at: Rect,
}

/// A layer surface's list.
#[derive(Debug, Default)]
pub struct Pictures {
    /// What takes effect with the next commit, if another list does.
    next: Option<Vec<Picture>>,
    now: Vec<Picture>,
    /// It has had some since it was mapped: windows' titles may be on it.
    pub(super) had: bool,
}

impl Pictures {
    /// The surface was committed; whether its list is another than before.
    pub(super) fn commit(&mut self) -> bool {
        let Some(next) = self.next.take() else {
            return false;
        };
        self.had |= !next.is_empty();
        std::mem::replace(&mut self.now, next) != self.now
    }
}

/// What the event loop goes by to pass them on.
#[derive(Debug, Default)]
pub struct News {
    /// The lists are others than when last asked for.
    changed: bool,
    /// Counts the commits of the surfaces that have pictures, and those that
    /// went.
    pub changes: u64,
}

impl News {
    /// A surface with pictures showed something new, drawn `anew` since the
    /// shell knew all there was to know; or it went.
    pub(super) fn note(&mut self, had: bool, changed: bool, anew: bool) {
        self.changed |= changed;
        self.changes += u64::from(had && anew);
    }

    /// A client with layer surfaces is gone.
    pub(super) fn went(&mut self) {
        (self.changed, self.changes) = (true, self.changes + 1);
    }
}

impl Cx<'_> {
    /// The list of the layer surface of `wl_surface` that is being made, as
    /// `object` of the shell's asked.
    fn listing(&mut self, object: u32, wl_surface: u32) -> Result<&mut LayerSurface, Fault> {
        let surface = self.resources.surface(wl_surface);
        let layer = surface.and_then(|s| self.resources.layer_of(s));
        layer.ok_or_else(|| {
            let code = xic_shell_v1::error::NOT_A_LAYER;
            Fault::protocol(object, code, "not a layer surface")
        })
    }

    pub fn begin_pictures(&mut self, object: u32, wl_surface: u32) -> Result<(), Fault> {
        let next = &mut self.listing(object, wl_surface)?.pictures.next;
        next.get_or_insert_default().clear();
        Ok(())
    }

    pub fn add_picture(
        &mut self,
        object: u32,
        wl_surface: u32,
        picture: Picture,
    ) -> Result<(), Fault> {
        let pictures = &mut self.listing(object, wl_surface)?.pictures;
        let now = &pictures.now;
        let next = pictures.next.get_or_insert_with(|| now.clone());
        if next.len() == MOST {
            return Err(Fault::implementation(object, "too many pictures"));
        }
        if picture.at.size.w > 0 && picture.at.size.h > 0 {
            next.push(picture);
        }
        Ok(())
    }
}

impl Server {
    /// Whether the lists are others since this was last asked.
    pub fn take_pictured(&mut self) -> bool {
        std::mem::take(&mut self.shared.layers.pictures.changed)
    }

    /// The windows shown on each layer surface that is.
    pub fn pictures(&self) -> impl Iterator<Item = (SurfaceKey, &[Picture])> {
        self.clients().flat_map(|(client, c)| {
            let mapped = c.resources.layers.iter().filter(|l| l.mapped && !l.closed);
            mapped.filter(|l| !l.pictures.now.is_empty()).map(move |l| {
                let surface = l.surface;
                (SurfaceKey { client, surface }, l.pictures.now.as_slice())
            })
        })
    }

    /// The titles beside them count as old until the shell, which has just
    /// been told of its windows, has drawn them anew.
    pub fn outdate_pictures(&mut self) {
        self.every_client(|cx| cx.fence_all(|l| l.pictures.had));
    }
}
