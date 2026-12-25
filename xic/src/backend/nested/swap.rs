//! Which of the window's shared images to draw next: two are enough, a third
//! is made only when the host still holds both. Pure.

use crate::render::scene::Scene;

pub const MOST: usize = 3;

#[derive(Debug, Default)]
struct Slot {
    serial: u32,
    /// The host may still be reading it.
    busy: bool,
    /// What it was last drawn with; nothing before that.
    holds: Scene,
    drawn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Use(usize),
    /// Make another image first.
    Make,
    /// Wait for the host to release one.
    Wait,
}

#[derive(Debug, Default)]
pub struct Swap {
    slots: Vec<Slot>,
}

impl Swap {
    pub fn next(&self) -> Next {
        match self.slots.iter().position(|s| !s.busy) {
            Some(free) => Next::Use(free),
            None if self.slots.len() < MOST => Next::Make,
            None => Next::Wait,
        }
    }

    /// A new image, whose buffer the host knows as `serial`.
    pub fn add(&mut self, serial: u32) -> usize {
        self.slots.push(Slot {
            serial,
            ..Slot::default()
        });
        self.slots.len() - 1
    }

    /// What an image holds, if it was ever drawn.
    pub fn holds(&self, index: usize) -> Option<&Scene> {
        let slot = self.slots.get(index)?;
        slot.drawn.then_some(&slot.holds)
    }

    /// The image was drawn with `scene` and handed to the host.
    pub fn committed(&mut self, index: usize, scene: &Scene) {
        if let Some(slot) = self.slots.get_mut(index) {
            slot.holds.copy_from(scene);
            slot.drawn = true;
            slot.busy = true;
        }
    }

    /// The host is done with a buffer. A forgotten one is ignored.
    pub fn release(&mut self, serial: u32) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.serial == serial) {
            slot.busy = false;
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

#[cfg(test)]
mod tests {
    use layout::Size;

    use super::*;

    fn scene(width: i32) -> Scene {
        Scene {
            fullscreen: false,
            wallpaper: 0,
            size: Size { w: width, h: 1 },
            elements: Vec::new(),
        }
    }

    fn draw(swap: &mut Swap, serial: u32) -> usize {
        let index = match swap.next() {
            Next::Use(index) => index,
            Next::Make => swap.add(serial),
            Next::Wait => panic!("nothing free"),
        };
        swap.committed(index, &scene(serial as i32));
        index
    }

    #[test]
    fn accepts_two_images_while_the_host_returns_one_in_time() {
        let mut swap = Swap::default();
        assert_eq!(draw(&mut swap, 1), 0);
        assert_eq!(draw(&mut swap, 2), 1);
        for _ in 0..4 {
            swap.release(1);
            assert_eq!(draw(&mut swap, 9), 0);
            swap.release(2);
            assert_eq!(draw(&mut swap, 9), 1);
        }
    }

    #[test]
    fn makes_a_third_only_when_both_are_held_and_never_a_fourth() {
        let mut swap = Swap::default();
        draw(&mut swap, 1);
        draw(&mut swap, 2);
        assert_eq!(swap.next(), Next::Make);
        draw(&mut swap, 3);
        assert_eq!(swap.next(), Next::Wait);
        swap.release(2);
        assert_eq!(swap.next(), Next::Use(1));
        assert_eq!(swap.holds(1).map(|s| s.size.w), Some(2));
    }

    #[test]
    fn rejects_releases_of_buffers_it_forgot() {
        let mut swap = Swap::default();
        draw(&mut swap, 1);
        swap.clear();
        swap.release(1);
        assert_eq!(swap.next(), Next::Make);
        assert_eq!(swap.add(2), 0);
        assert_eq!(swap.holds(0), None);
    }
}
