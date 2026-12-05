//! A monitor's picture drawn once more, for a program that captures it.

use super::Drm;
use crate::render::capture::Picture;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;
use crate::render::vulkan::Renderer;

impl Drm {
    pub fn renderer(&mut self) -> &mut Renderer {
        &mut self.gpu.renderer
    }

    /// A drawing that is under way is to be heard of when done.
    pub fn await_gpu(&mut self) {
        self.blocked = true;
    }

    /// Starts drawing `scene` of monitor `number` aside from what its display
    /// shows.
    pub fn capture(
        &mut self,
        number: u32,
        scene: &Scene,
        picture: Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), String> {
        self.gpu.renderer.on(number);
        let drawn = self
            .gpu
            .renderer
            .capture_start(scene, picture.dmabuf(), pixels);
        drawn.map_err(|e| e.to_string())
    }
}
