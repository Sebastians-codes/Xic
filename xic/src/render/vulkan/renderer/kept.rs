//! Pictures the renderer draws once and keeps to show: what a screenshot is
//! picked from. They stay in the GPU's memory, so showing one copies nothing,
//! and only what is picked is ever read back, by capturing a scene of it.

use super::super::Error;
use super::super::cache::{KEPT, OWN};
use super::super::image::Image;
use super::super::instances::Texture;
use super::{At, Renderer};
use crate::render::cpu::Pixels;
use crate::render::scene::{Content, Scene, SurfaceKey};

struct Kept {
    key: SurfaceKey,
    opaque: bool,
    image: Image,
}

#[derive(Default)]
pub(super) struct KeptImages {
    list: Vec<Kept>,
    /// Those in the shader's array while the frame planned is drawn, by place.
    lent: [Option<SurfaceKey>; KEPT as usize],
    /// They are to go once that frame is done.
    leaving: bool,
}

impl KeptImages {
    pub fn images(&self) -> impl Iterator<Item = &Image> {
        self.list.iter().map(|k| &k.image)
    }

    pub fn image(&self, index: usize) -> Option<&Image> {
        self.list.get(index).map(|k| &k.image)
    }

    pub fn image_mut(&mut self, index: usize) -> Option<&mut Image> {
        self.list.get_mut(index).map(|k| &mut k.image)
    }

    pub fn texture(&self, key: SurfaceKey) -> Option<Texture> {
        let place = self.lent.iter().position(|&lent| lent == Some(key))?;
        let kept = self.list.iter().find(|k| k.key == key)?;
        Some(Texture {
            slot: OWN + place as u32,
            opaque: kept.opaque,
        })
    }

    /// Nothing is in flight any more.
    pub fn finished(&mut self) {
        self.lent = Default::default();
        if std::mem::take(&mut self.leaving) {
            self.list = Vec::new();
        }
    }
}

impl Renderer {
    /// Starts drawing `scene` into an image that is kept, to be shown from
    /// then on as the surface `key`; otherwise as a capture is.
    pub fn keep_start(
        &mut self,
        scene: &Scene,
        (key, opaque): (SurfaceKey, bool),
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        self.finish()?;
        let mut image = Image::sampled(&self.device, self.commands.pool, scene.size)?;
        // A window alone doesn't cover all of it.
        image.cleared = true;
        let set = self.textures.set;
        let prepared = self
            .commands
            .prepare(&image, &self.frame, &self.pipeline, set);
        self.checked(prepared)?;
        self.kept.list.push(Kept { key, opaque, image });
        let at = At::Kept(self.kept.list.len() - 1);
        self.take_start(at, false, scene, pixels)
    }

    /// Whether the picture `key` names is kept here.
    pub fn keeps(&self, key: SurfaceKey) -> bool {
        self.kept.list.iter().any(|k| k.key == key)
    }

    /// Lets every kept picture go, at once unless a frame shows one: then
    /// when that frame is done.
    pub fn forget_kept(&mut self) {
        self.kept.leaving = !self.kept.list.is_empty();
        let shown = self.kept.lent[0].is_some() || self.capturing();
        if !(self.drawing && shown) {
            self.kept.finished();
        }
    }

    /// Puts the kept pictures `scene` shows into the shader's array: there are
    /// [`KEPT`] at most. Nothing may be in flight.
    pub(super) fn lend_kept(&mut self, scene: &Scene) {
        let KeptImages { list, lent, .. } = &mut self.kept;
        *lent = Default::default();
        if list.is_empty() {
            return;
        }
        for element in &scene.elements {
            let Content::Surface(shown) = element.content else {
                continue;
            };
            let kept = list.iter().find(|k| k.key == shown.key);
            let Some(kept) = kept.filter(|k| !lent.contains(&Some(k.key))) else {
                continue;
            };
            let Some(place) = lent.iter().position(Option::is_none) else {
                return;
            };
            self.textures.lend(OWN + place as u32, kept.image.view);
            lent[place] = Some(kept.key);
        }
    }
}
