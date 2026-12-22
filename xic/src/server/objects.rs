//! A client's object table: a `Vec` indexed by the dense client id.

use wire::proto::{Iface, wl_display};

/// The id of the `wl_display`, which every client has from the start.
pub const DISPLAY: u32 = 1;

/// The most ids one client may have in use, so it cannot grow our memory
/// without end; its registries aside.
pub const MAX_OBJECTS: usize = 1 << 16;

/// The most ids in all, registries included. A registry cannot be destroyed
/// but through `wl_fixes`, which drivers do not use: a game under Wine's
/// Wayland driver on NVIDIA leaves about 300 a second behind while it is not
/// in front, and must not end for it. They cost 8 bytes each, 64 MiB in all,
/// and that rate takes 7 hours to get there.
const MAX_IDS: usize = 1 << 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object {
    pub iface: Iface,
    /// The version the client uses it at.
    pub version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewIdError {
    /// Zero, in use, or past the next unused id.
    Invalid,
    TooMany,
}

/// The first id the server names its own objects with.
pub const SERVER_ID: u32 = 0xff00_0000;
/// The most objects of the server's naming one client may be left holding.
pub const MAX_SERVER_OBJECTS: usize = 64;

#[derive(Debug)]
pub struct Objects {
    slots: Vec<Option<Object>>,
    /// Those the server created, from [`SERVER_ID`] up.
    own: Vec<Option<Object>>,
    /// How many of `slots` are registries.
    registries: usize,
}

impl Default for Objects {
    fn default() -> Self {
        let display = Object {
            iface: Iface::WlDisplay,
            version: wl_display::VERSION,
        };
        Objects {
            slots: vec![None, Some(display)],
            own: Vec::new(),
            registries: 0,
        }
    }
}

impl Objects {
    pub fn get(&self, id: u32) -> Option<Object> {
        match id.checked_sub(SERVER_ID) {
            Some(own) => *self.own.get(own as usize)?,
            None => *self.slots.get(id as usize)?,
        }
    }

    /// Names an object of the server's own; `None` when the client holds too
    /// many already.
    pub fn create(&mut self, object: Object) -> Option<u32> {
        let free = self.own.iter().position(Option::is_none);
        let at = match free {
            Some(at) => at,
            None if self.own.len() < MAX_SERVER_OBJECTS => {
                self.own.push(None);
                self.own.len() - 1
            }
            None => return None,
        };
        self.own[at] = Some(object);
        Some(SERVER_ID + at as u32)
    }

    /// Adds the object a client named `id`. As libwayland requires, that is
    /// a freed id or the next unused one.
    pub fn insert(&mut self, id: u32, object: Object) -> Result<(), NewIdError> {
        let index = id as usize;
        if index == 0 || index > self.slots.len() {
            return Err(NewIdError::Invalid);
        }
        if index == self.slots.len() {
            if index - self.registries >= MAX_OBJECTS || index >= MAX_IDS {
                return Err(NewIdError::TooMany);
            }
            self.slots.push(None);
        }
        match &mut self.slots[index] {
            slot @ None => {
                *slot = Some(object);
                self.registries += usize::from(object.iface == Iface::WlRegistry);
                Ok(())
            }
            Some(_) => Err(NewIdError::Invalid),
        }
    }

    pub fn remove(&mut self, id: u32) -> Option<Object> {
        match id.checked_sub(SERVER_ID) {
            Some(own) => self.own.get_mut(own as usize)?.take(),
            None => {
                let object = self.slots.get_mut(id as usize)?.take()?;
                self.registries -= usize::from(object.iface == Iface::WlRegistry);
                Some(object)
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, Object)> {
        let theirs = (0..).zip(&self.slots);
        let ours = (SERVER_ID..).zip(&self.own);
        theirs
            .chain(ours)
            .filter_map(|(id, slot)| Some((id, (*slot)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALLBACK: Object = Object {
        iface: Iface::WlCallback,
        version: 1,
    };

    #[test]
    fn starts_with_the_display_only() {
        let objects = Objects::default();
        let all: Vec<_> = objects.iter().map(|(id, o)| (id, o.iface)).collect();
        assert_eq!(all, [(DISPLAY, Iface::WlDisplay)]);
        assert_eq!(objects.get(0), None);
        assert_eq!(objects.get(u32::MAX), None);
    }

    #[test]
    fn accepts_the_next_id_and_a_freed_one() {
        let mut objects = Objects::default();
        assert_eq!(objects.insert(2, CALLBACK), Ok(()));
        assert_eq!(objects.insert(3, CALLBACK), Ok(()));
        assert_eq!(objects.remove(2), Some(CALLBACK));
        assert_eq!(objects.insert(2, CALLBACK), Ok(()));
    }

    #[test]
    fn rejects_zero_used_skipped_and_server_ids() {
        let mut objects = Objects::default();
        for id in [0, DISPLAY, 3, 0xff00_0000, u32::MAX] {
            assert_eq!(
                objects.insert(id, CALLBACK),
                Err(NewIdError::Invalid),
                "{id}"
            );
        }
    }

    #[test]
    fn server_objects_have_their_own_range_and_limit() {
        let mut objects = Objects::default();
        let first = objects.create(CALLBACK).unwrap();
        assert_eq!(first, SERVER_ID);
        assert_eq!(objects.get(first), Some(CALLBACK));
        for _ in 1..MAX_SERVER_OBJECTS {
            assert!(objects.create(CALLBACK).is_some());
        }
        assert_eq!(objects.create(CALLBACK), None);
        assert_eq!(objects.remove(first), Some(CALLBACK));
        assert_eq!(objects.create(CALLBACK), Some(first));
    }

    #[test]
    fn rejects_more_than_the_most_objects() {
        let mut objects = Objects::default();
        for id in 2..MAX_OBJECTS as u32 {
            assert_eq!(objects.insert(id, CALLBACK), Ok(()));
        }
        let over = objects.insert(MAX_OBJECTS as u32, CALLBACK);
        assert_eq!(over, Err(NewIdError::TooMany));
    }

    const REGISTRY: Object = Object {
        iface: Iface::WlRegistry,
        version: 1,
    };

    #[test]
    fn accepts_registries_past_the_most_of_other_objects() {
        let mut objects = Objects::default();
        for id in 2..2 * MAX_OBJECTS as u32 {
            assert_eq!(objects.insert(id, REGISTRY), Ok(()), "{id}");
        }
        let id = 2 * MAX_OBJECTS as u32;
        assert_eq!(objects.insert(id, CALLBACK), Ok(()));
    }

    #[test]
    fn rejects_more_than_the_most_objects_among_registries() {
        let mut objects = Objects::default();
        let mut next = 2u32..;
        for id in next.by_ref().take(1000) {
            objects.insert(id, REGISTRY).unwrap();
        }
        let took = next.take_while(|&id| objects.insert(id, CALLBACK).is_ok());
        assert_eq!(took.count(), MAX_OBJECTS - 2);
    }
}
