//! Captures that are copied, not drawn: of a picture that is one client's
//! buffer just as it is, as a fullscreen game's, into a program's dmabuf. The
//! GPU's copy engine does those, so that recording a game takes nothing of
//! what the game draws with.

use std::sync::Arc;

use super::super::Error;
use super::super::ahead::{Found, Import};
use super::super::import;
use super::Renderer;
use crate::render::cpu::Pixels;
use crate::render::scene::{Scene, sole};
use crate::surface::dmabuf::Dmabuf;

impl Renderer {
    /// How many captures were copied since the images were last forgotten.
    pub fn moved(&self) -> u64 {
        self.taking.moved
    }

    /// The import of the buffer that is all of `scene`, if it can be copied
    /// into `into` as it is.
    pub(super) fn movable(
        &self,
        scene: &Scene,
        into: &Dmabuf,
        pixels: &mut impl Pixels,
    ) -> Option<Arc<Import>> {
        if !self.commands.moves() {
            return None;
        }
        let key = sole(scene, |key| pixels.image(key))?;
        let from = pixels.dmabuf(key)?;
        // The same bytes stand for the same colours only in one format.
        let (theirs, ours) = (import::format(from.fourcc)?, import::format(into.fourcc)?);
        let copied = &self.device.memory.copied;
        let can = theirs == ours
            && !copied.read(theirs, from.modifier).is_empty()
            && !copied.written(ours, into.modifier).is_empty();
        // One not imported ahead is drawn: making it here would take longer.
        let import = &from.early.as_ref().filter(|_| can)?.import;
        let made = matches!(import.found(self.device.raw.handle()), Found::Made(_));
        made.then(|| Arc::clone(import))
    }

    /// Starts copying the buffer of `import` into the capture's image at
    /// `index`. Nothing is in flight.
    pub(super) fn move_start(&mut self, index: usize, import: Arc<Import>) -> Result<(), Error> {
        let Found::Made(handles) = import.found(self.device.raw.handle()) else {
            return Err(Error::NoFrame);
        };
        let image = &mut self.captures[index].image;
        let submitted = self.commands.submit_moved(handles.image, image);
        image.fresh &= submitted.is_err();
        self.checked(submitted)?;
        (self.drawing, self.reads_clients) = (true, false);
        self.taking.holding = Some(import);
        self.taking.moved += 1;
        self.taken(false)
    }
}
