//! A monitor's picture drawn once more, for a program that captures it.

use super::Drm;
use crate::render::capture::Picture;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;

impl Drm {
    /// Draws `scene` of monitor `number` aside from what its display shows.
    pub fn capture(
        &mut self,
        number: u32,
        scene: &Scene,
        picture: Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), String> {
        self.gpu.renderer.on(number);
        let drawn = self.gpu.renderer.capture(scene, picture, pixels);
        drawn.map_err(|e| e.to_string())
    }
}
