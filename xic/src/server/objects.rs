//! A client's object table: a `Vec` indexed by the dense client id.

use wire::proto::{Iface, wl_display};

/// The id of the `wl_display`, which every client has from the start.
pub const DISPLAY: u32 = 1;

/// The most ids one client may have in use, so it cannot grow our memory
/// without end.
pub const MAX_OBJECTS: usize = 1 << 16;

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

#[derive(Debug)]
pub struct Objects {
    slots: Vec<Option<Object>>,
}

impl Default for Objects {
    fn default() -> Self {
        let display = Object {
            iface: Iface::WlDisplay,
            version: wl_display::VERSION,
        };
        Objects {
            slots: vec![None, Some(display)],
        }
    }
}

impl Objects {
    pub fn get(&self, id: u32) -> Option<Object> {
        *self.slots.get(id as usize)?
    }

    /// Adds the object a client named `id`. As libwayland requires, that is
    /// a freed id or the next unused one.
    pub fn insert(&mut self, id: u32, object: Object) -> Result<(), NewIdError> {
        let index = id as usize;
        if index == 0 || index > self.slots.len() {
            return Err(NewIdError::Invalid);
        }
        if index == self.slots.len() {
            if index >= MAX_OBJECTS {
                return Err(NewIdError::TooMany);
            }
            self.slots.push(None);
        }
        match &mut self.slots[index] {
            slot @ None => {
                *slot = Some(object);
                Ok(())
            }
            Some(_) => Err(NewIdError::Invalid),
        }
    }

    pub fn remove(&mut self, id: u32) -> Option<Object> {
        self.slots.get_mut(id as usize)?.take()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, Object)> {
        let numbered = self.slots.iter().enumerate();
        numbered.filter_map(|(id, slot)| Some((id as u32, (*slot)?)))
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
    fn rejects_more_than_the_most_objects() {
        let mut objects = Objects::default();
        for id in 2..MAX_OBJECTS as u32 {
            assert_eq!(objects.insert(id, CALLBACK), Ok(()));
        }
        let over = objects.insert(MAX_OBJECTS as u32, CALLBACK);
        assert_eq!(over, Err(NewIdError::TooMany));
    }
}
