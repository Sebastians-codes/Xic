//! The debug overlay: outlines around what a frame redrew and a panel with the
//! last frame's CPU time in microseconds. A pass over a finished scene, pure.
//! Planes join it with the hardware backend (M7).

use std::time::Duration;

use layout::Rect;

use super::cpu;
use super::scene::{Content, Element, Scene};
use crate::config;

const PANEL: Rect = Rect::new(8, 8, 200, 60);

#[derive(Debug, Default)]
pub struct Overlay {
    /// What the previous frame spent; measured by whoever draws.
    pub cost: Duration,
    /// The previous scene without the overlay, so that its own outlines are
    /// never counted as damage.
    previous: Option<Scene>,
    /// Reused for every frame.
    damage: Vec<Rect>,
}

impl Overlay {
    /// Adds the overlay on top of `scene`.
    pub fn decorate(&mut self, scene: &mut Scene) {
        cpu::damage(self.previous.as_ref(), scene, &mut self.damage);
        self.previous.get_or_insert_default().copy_from(scene);
        let outline = Content::Border(config::OVERLAY_OUTLINE);
        let outlines = self.damage.iter();
        scene
            .elements
            .extend(outlines.map(|&rect| Element::new(outline, rect, config::OVERLAY_DAMAGE)));
        let panel = Element::new(Content::Fill, PANEL, config::OVERLAY_PANEL);
        let micros = u32::try_from(self.cost.as_micros()).unwrap_or(u32::MAX);
        let number = Element::new(Content::Number(micros), PANEL, config::OVERLAY_TEXT);
        scene.elements.extend([panel, number]);
    }
}
