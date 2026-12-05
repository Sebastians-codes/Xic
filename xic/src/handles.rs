//! Generational handles: a handle to something removed is recognised as
//! stale, never taken for whatever reused its slot.

use std::fmt;
use std::marker::PhantomData;

pub struct Handle<T> {
    index: u32,
    generation: u32,
    of: PhantomData<fn() -> T>,
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.index, self.generation) == (other.index, other.generation)
    }
}

impl<T> Eq for Handle<T> {}

impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}.{}", self.index, self.generation)
    }
}

#[derive(Debug)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

#[derive(Debug)]
pub struct Slots<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Handle<T> {
    /// A handle to nothing, for tests that only compare names.
    pub fn dangling() -> Self {
        Self::made(0)
    }

    pub fn index(self) -> u32 {
        self.index
    }

    /// Which of the slot's holders this is: handles of one index that differ
    /// here name different things.
    pub fn generation(self) -> u32 {
        self.generation
    }

    /// Another handle to nothing, told apart by `index`.
    pub fn made(index: u32) -> Self {
        Slots::handle(index, u32::MAX)
    }
}

impl<T> Slots<T> {
    fn handle(index: u32, generation: u32) -> Handle<T> {
        Handle {
            index,
            generation,
            of: PhantomData,
        }
    }

    pub fn insert(&mut self, value: T) -> Handle<T> {
        let index = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                value: None,
            });
            (self.slots.len() - 1) as u32
        });
        let slot = &mut self.slots[index as usize];
        slot.value = Some(value);
        Self::handle(index, slot.generation)
    }

    fn slot(&mut self, handle: Handle<T>) -> Option<&mut Slot<T>> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        (slot.generation == handle.generation).then_some(slot)
    }

    pub fn get(&self, handle: Handle<T>) -> Option<&T> {
        let slot = self.slots.get(handle.index as usize)?;
        slot.value
            .as_ref()
            .filter(|_| slot.generation == handle.generation)
    }

    pub fn get_mut(&mut self, handle: Handle<T>) -> Option<&mut T> {
        self.slot(handle)?.value.as_mut()
    }

    pub fn remove(&mut self, handle: Handle<T>) -> Option<T> {
        let slot = self.slot(handle)?;
        let value = slot.value.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(handle.index);
        Some(value)
    }

    /// The number of slots, in use or not: the bound for `handle_at`.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// The handle of what is in slot `index`, to walk the slots while
    /// changing them.
    pub fn handle_at(&self, index: usize) -> Option<Handle<T>> {
        let slot = self.slots.get(index)?;
        slot.value.as_ref()?;
        Some(Self::handle(index as u32, slot.generation))
    }

    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let value = slot.value.as_ref()?;
            Some((Self::handle(index as u32, slot.generation), value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_live_handle() {
        let mut slots = Slots::default();
        let a = slots.insert('a');
        let b = slots.insert('b');
        assert_eq!(slots.get(a), Some(&'a'));
        assert_eq!(slots.get_mut(b), Some(&mut 'b'));
        let all: Vec<_> = slots.iter().collect();
        assert_eq!(all, [(a, &'a'), (b, &'b')]);
        assert_eq!(slots.handle_at(1), Some(b));
    }

    #[test]
    fn rejects_a_stale_handle_after_its_slot_is_reused() {
        let mut slots = Slots::default();
        let old = slots.insert('a');
        assert_eq!(slots.remove(old), Some('a'));
        assert_eq!(slots.handle_at(0), None);
        let new = slots.insert('b');
        assert_eq!(slots.capacity(), 1);
        assert_ne!(old, new);
        assert_eq!(slots.get(old), None);
        assert_eq!(slots.remove(old), None);
        assert_eq!(slots.get(new), Some(&'b'));
    }
}
