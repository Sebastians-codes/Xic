//! Pictures drawn for programs that capture the screen, beside the frames the
//! monitors are shown: into an image of our own, read back, or into the
//! program's dmabuf. Each is done before the call returns.

use layout::Rect;

use super::super::Error;
use super::super::image::Image;
use super::{At, Renderer};
use crate::render::capture::Picture;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;
use crate::surface::dmabuf::Dmabuf;

/// The most images kept to draw captures into.
const KEPT: usize = 4;

pub(super) struct Capture {
    /// The dmabuf it is, by its serial; ours otherwise.
    of: Option<u64>,
    pub image: Image,
}

impl Renderer {
    /// Draws `scene` for a program that captures it.
    pub fn capture(
        &mut self,
        scene: &Scene,
        picture: Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        self.finish()?;
        let at = match &picture {
            Picture::Memory { .. } => self.own_capture(scene)?,
            Picture::Dmabuf(dmabuf) => self.imported_capture(scene, dmabuf)?,
        };
        let whole = [Rect::new(0, 0, scene.size.w, scene.size.h)];
        self.draw_at(at, scene, &whole, pixels)?;
        // The fence of such a frame is nobody's: it is waited for here.
        self.finish()?;
        let _ = self.take_fence();
        pixels.unpin();
        match picture {
            Picture::Memory { into, .. } => self.copy_out(at, into),
            Picture::Dmabuf(_) => Ok(()),
        }
    }

    fn own_capture(&mut self, scene: &Scene) -> Result<At, Error> {
        let fits = |c: &Capture| c.of.is_none() && c.image.size == scene.size;
        if let Some(index) = self.captures.iter().position(fits) {
            return Ok(At::Capture(index));
        }
        self.captures.retain(|c| c.of.is_some());
        let image = Image::offscreen(&self.device, self.commands.pool, scene.size)?;
        self.keep(Capture { of: None, image })
    }

    fn imported_capture(&mut self, scene: &Scene, dmabuf: &Dmabuf) -> Result<At, Error> {
        if (dmabuf.width, dmabuf.height) != (scene.size.w, scene.size.h) {
            return Err(Error::NoFrame);
        }
        let of = Some(dmabuf.serial);
        if let Some(index) = self.captures.iter().position(|c| c.of == of) {
            return Ok(At::Capture(index));
        }
        let image = Image::target(&self.device, self.commands.pool, dmabuf)?;
        self.keep(Capture { of, image })
    }

    /// Keeps another image, letting the oldest go if there are too many.
    fn keep(&mut self, capture: Capture) -> Result<At, Error> {
        if self.captures.len() == KEPT {
            self.captures.remove(0);
        }
        let set = self.textures.set;
        let prepared = self
            .commands
            .prepare(&capture.image, &self.frame, &self.pipeline, set);
        self.captures.push(capture);
        self.checked(prepared)?;
        Ok(At::Capture(self.captures.len() - 1))
    }
}
