//! The pointer on the displays' cursor planes.

use std::io;

use super::Drm;
use crate::render::cpu::Pixels;
use crate::render::scene::Element;

impl Drm {
    /// Takes `elements`, monitor `number`'s pointer, onto its cursor plane;
    /// false if they are to be composed into its picture.
    pub fn point(&mut self, number: u32, elements: &[Element], pixels: &mut impl Pixels) -> bool {
        let now = self.clock.now();
        let screen = self.screens.iter_mut().find(|s| s.number == number);
        screen.is_some_and(|s| s.point(elements, pixels, now))
    }

    /// Moves the cursor planes whose time has come and that no picture took
    /// along.
    pub fn move_pointers(&mut self) -> io::Result<()> {
        let now = self.clock.now();
        for screen in &mut self.screens {
            screen.move_cursor(&mut self.gpu, &self.card, now)?;
        }
        self.heed()
    }
}
