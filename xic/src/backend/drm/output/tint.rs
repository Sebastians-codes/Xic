//! The colours of the displays: how warm each one's white is.

use std::io;

use super::Drm;
use crate::log::Level;

impl Drm {
    /// Monitor `number`'s white is to be that of `kelvin`.
    pub fn warm(&mut self, number: u32, kelvin: u32) {
        let screen = self.screens.iter_mut().find(|s| s.number == number);
        if let Some(screen) = screen
            && screen.tint.want(kelvin)
        {
            crate::log!(
                Level::Warn,
                "{}: no colour hardware (GAMMA_LUT) for the night light",
                screen.plan.name
            );
        }
    }

    /// Whether a game is shown on monitor `number`.
    pub fn shows_game(&mut self, number: u32, game: bool) {
        let screen = self.screens.iter_mut().find(|s| s.number == number);
        if let Some(screen) = screen {
            screen.tint.rides(game);
        }
    }

    /// The machine may have slept, and the displays lost their colours.
    pub fn doubt_colours(&mut self) {
        self.screens.iter_mut().for_each(|s| s.tint.doubt());
    }

    /// Tells the displays whose time has come and that no picture told.
    pub fn move_colours(&mut self) -> io::Result<()> {
        let now = self.clock.now();
        for screen in &mut self.screens {
            screen.move_tint(&mut self.gpu, &self.card, now)?;
        }
        self.heed()
    }
}
