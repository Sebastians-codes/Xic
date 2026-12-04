//! What a client's objects stand for: its surfaces, regions, pools and
//! buffers, found by object id.

use std::time::Duration;

use crate::backend::mapping::Mapping;
use crate::shell::{Positioner, Shell, XdgId};
use crate::surface::shm::{PoolId, Shm};
use crate::surface::{BufferId, Effect, Region, SurfaceId, Surfaces};

#[derive(Debug, Default)]
pub enum Data {
    #[default]
    None,
    Surface(SurfaceId),
    Region(Region),
    Pool(PoolId),
    Buffer(BufferId),
    /// The `wl_subsurface` object of this surface.
    Subsurface(SurfaceId),
    /// An `xdg_surface` object.
    XdgSurface(XdgId),
    Toplevel(XdgId),
    Popup(XdgId),
    Positioner(Positioner),
    /// A toplevel's decoration object.
    Decoration(XdgId),
    Keyboard,
    /// A bound `wl_output`, by its registry name.
    Output(u32),
}

#[derive(Debug, Default)]
pub struct Resources {
    /// Indexed by object id, which is dense.
    data: Vec<Data>,
    pub surfaces: Surfaces,
    pub shm: Shm<Mapping>,
    pub shell: Shell,
    /// An unanswered ping: its serial and when it went.
    pub ping: Option<(u32, Duration)>,
    /// Reused: what surface changes ask to be done.
    pub effects: Vec<Effect>,
    /// Reused: the frame callbacks being fired.
    pub(super) due: Vec<u32>,
}

impl Resources {
    pub fn set(&mut self, id: u32, data: Data) {
        let index = id as usize;
        if index >= self.data.len() {
            self.data.resize_with(index + 1, Data::default);
        }
        self.data[index] = data;
    }

    pub fn clear(&mut self, id: u32) {
        if let Some(data) = self.data.get_mut(id as usize) {
            *data = Data::None;
        }
    }

    pub fn data(&self, id: u32) -> &Data {
        self.data.get(id as usize).unwrap_or(&Data::None)
    }

    pub fn data_mut(&mut self, id: u32) -> Option<&mut Data> {
        self.data.get_mut(id as usize)
    }

    /// One past the highest object id that may stand for something.
    pub fn objects(&self) -> u32 {
        self.data.len() as u32
    }

    pub fn surface(&self, id: u32) -> Option<SurfaceId> {
        match self.data(id) {
            Data::Surface(surface) => Some(*surface),
            _ => None,
        }
    }

    pub fn buffer(&self, id: u32) -> Option<BufferId> {
        match self.data(id) {
            Data::Buffer(buffer) => Some(*buffer),
            _ => None,
        }
    }

    /// Copies a region object into a surface's pending state.
    pub fn copy_region(&mut self, surface: SurfaceId, region: u32, opaque: bool) -> bool {
        let Some(Data::Region(region)) = self.data.get(region as usize) else {
            return false;
        };
        if let Some(s) = self.surfaces.get_mut(surface) {
            let (to, set) = match opaque {
                true => (&mut s.pending.opaque, &mut s.pending.opaque_set),
                false => (&mut s.pending.input, &mut s.pending.input_set),
            };
            to.clone_from(region);
            *set = true;
        }
        true
    }
}
