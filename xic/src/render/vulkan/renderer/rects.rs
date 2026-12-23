//! The rectangles a frame is drawn from, and room for more of them.

use layout::Rect;

use super::super::Error;
use super::super::blur::{Blurring, Under, plan};
use super::super::buffer::CAPACITY;
use super::super::image::Image;
use super::super::instances;
use super::Renderer;
use crate::render::scene::Scene;

impl Renderer {
    /// Writes the rectangles of the frame, making room first if there are
    /// more than ever before. They lie on `black`, or on an image cleared.
    pub(super) fn write(
        &mut self,
        scene: &Scene,
        areas: &[Rect],
        black: bool,
    ) -> Result<(), Error> {
        let (mut shown, mut count) = self.put(scene, areas, black);
        if count > CAPACITY {
            return Err(Error::TooMuch);
        }
        if count > self.frame.room {
            self.grow(count)?;
            (shown, count) = self.put(scene, areas, black);
        }
        debug_assert!(count >= shown);
        self.frame.count(shown as u32);
        Ok(())
    }

    /// Writes the rectangles there is room for: the frame's, then those of
    /// what lies under each blurred picture to make. Counts the frame's, and
    /// all.
    fn put(&mut self, scene: &Scene, areas: &[Rect], black: bool) -> (usize, usize) {
        let (cache, frame, blur) = (&self.cache, &mut self.frame, &mut self.blur);
        let kept = &self.kept;
        let mut count = 0;
        let mut put = |below: (usize, bool), areas: &[Rect], blur: &Blurring, count: &mut usize| {
            instances::each_below(
                scene,
                below,
                areas,
                |key| cache.texture(key).or_else(|| kept.texture(key)),
                |key| blur.slot(key),
                |instance| {
                    if *count < frame.room {
                        frame.put(*count, instance);
                    }
                    *count += 1;
                },
            );
        };
        put((scene.elements.len(), black), areas, blur, &mut count);
        let shown = count;
        blur.under.clear();
        for index in 0..blur.work.len() {
            let work = blur.work[index];
            let under = [plan::places(work.backdrop, scene.size).under];
            let first = count;
            put((work.at, true), &under, blur, &mut count);
            blur.under.push(Under {
                first: first as u32,
                count: (count - first) as u32,
            });
        }
        (shown, count)
    }

    /// Nothing is in flight: the last frame has been waited for.
    fn grow(&mut self, count: usize) -> Result<(), Error> {
        self.frame.grow(&self.device, count)?;
        let set = self.textures.set;
        let aside = self.captures.iter().map(|c| &c.image);
        let drawn = self.images.iter().filter(|i: &&Image| !i.is_vacant());
        let mut recorded = Ok(());
        for image in drawn.chain(aside).chain(self.kept.images()) {
            recorded = recorded.and_then(|()| {
                self.commands
                    .record_draw(image, &self.frame, &self.pipeline, set)
            });
        }
        self.checked(recorded)
    }
}
