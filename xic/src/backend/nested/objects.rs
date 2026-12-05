//! The objects we have with the host: what each of our ids is for.

use std::io;

use wire::ids::Ids;

use super::broken;
use crate::server::Board;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Display,
    Registry,
    /// The sync after asking for the globals.
    Announced,
    Compositor,
    Shm,
    Pool,
    /// A buffer, by its serial number across all pools.
    Buffer(u32),
    WmBase,
    Seat,
    Keyboard,
    Pointer,
    Surface,
    XdgSurface,
    Toplevel,
    DecorationManager,
    Decoration,
    CursorManager,
    CursorDevice,
    CursorBuffer,
    DataManager(Board),
    Device(Board),
    /// An offer, named by the host.
    Offer(Board),
    Source(Board),
    /// Our source of a drag the host runs.
    DragSource,
    FrameCallback,
    Presentation,
    /// The host's word on when our picture of this number was shown.
    Timing(u32),
    Constraints,
    RelativeManager,
    RelativePointer,
    Locked,
    Confined,
    Dmabuf,
    Feedback,
    BufferParams,
    /// The sync after asking for the dmabuf feedback.
    FeedbackAsked,
}

/// The first id the host names its own objects with.
const HOST_ID: u32 = 0xff00_0000;
/// The most objects of the host's naming we keep.
const MOST_ADOPTED: usize = 64;

pub struct Objects {
    ids: Ids,
    roles: Vec<Option<Role>>,
    /// Those the host created.
    adopted: Vec<(u32, Role)>,
}

impl Default for Objects {
    fn default() -> Self {
        Objects {
            ids: Ids::client(),
            roles: vec![None, Some(Role::Display)],
            adopted: Vec::new(),
        }
    }
}

impl Objects {
    pub fn add(&mut self, role: Role) -> io::Result<u32> {
        let id = self.ids.allocate().ok_or_else(|| broken("out of ids"))?;
        let index = id as usize;
        if index >= self.roles.len() {
            self.roles.resize(index + 1, None);
        }
        self.roles[index] = Some(role);
        Ok(id)
    }

    pub fn role(&self, id: u32) -> Option<Role> {
        match id < HOST_ID {
            true => *self.roles.get(id as usize)?,
            false => self.adopted.iter().find(|a| a.0 == id).map(|a| a.1),
        }
    }

    /// Takes on an object the host created.
    pub fn adopt(&mut self, id: u32, role: Role) -> io::Result<()> {
        if id < HOST_ID || self.adopted.len() >= MOST_ADOPTED {
            return Err(broken("an object out of range"));
        }
        self.forget(id);
        self.adopted.push((id, role));
        Ok(())
    }

    pub fn forget(&mut self, id: u32) {
        self.adopted.retain(|a| a.0 != id);
    }

    /// The host says the id is free. Until then it may still send events for
    /// an object we destroyed.
    pub fn release(&mut self, id: u32) -> io::Result<()> {
        self.ids
            .release(id)
            .map_err(|_| broken("freed an id we do not use"))?;
        self.roles[id as usize] = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_id_is_given_out_again_with_its_new_role() {
        let mut objects = Objects::default();
        let registry = objects.add(Role::Registry).unwrap();
        let surface = objects.add(Role::Surface).unwrap();
        objects.release(registry).unwrap();
        assert_eq!(objects.role(registry), None);
        assert_eq!(objects.add(Role::Pool).unwrap(), registry);
        assert_eq!(objects.role(registry), Some(Role::Pool));
        assert_eq!(objects.role(surface), Some(Role::Surface));
    }

    #[test]
    fn rejects_releasing_the_display_or_a_free_id() {
        let mut objects = Objects::default();
        assert!(objects.release(1).is_err());
        assert!(objects.release(40).is_err());
    }
}
