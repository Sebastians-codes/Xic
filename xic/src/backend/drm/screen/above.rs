//! What lies over a client's buffer that is scanned out, on the screen's
//! overlay plane: notifications over a game. Their picture is made and told
//! as the pointer's is, so that they take no refresh from the game.

use std::time::Duration;

use super::Screen;
use super::pointer::{Pointer, VARYING};
use crate::backend::drm::card::Card;
use crate::backend::drm::choose;
use crate::config;
use crate::render::cpu::Pixels;
use crate::render::scene::{self, Content, Element, Scene, SurfaceKey};

impl Screen {
    /// The surface to scan out where the rest of `scene`, lying over it, goes
    /// on the overlay plane; `base` is then what is left of the scene.
    pub(super) fn aside(
        &mut self,
        card: &Card,
        scene: &Scene,
        base: &mut Scene,
        pixels: &mut impl Pixels,
    ) -> Option<SurfaceKey> {
        self.plan.pipe.above.filter(|_| config::OVERLAY_PLANE)?;
        let (count, key) = scene::beneath(scene, |key| pixels.image(key))?;
        if self.above.is_none() && !self.above_tried {
            // Only now: most runs never need the memory.
            self.above_tried = true;
            self.above = Pointer::new(card, config::OVERLAY_SIZE, &self.plan.name);
        }
        let above = self.above.as_mut().filter(|a| a.cursor.works())?;
        let over = &mut self.over;
        over.clear();
        // The blur would be of the client's picture, which nothing reads.
        let blurs = |e: &Element| matches!(e.content, Content::Backdrop(_) | Content::Frosted(_));
        over.extend(scene.elements[count..].iter().filter(|e| !blurs(e)));
        let placed = above.sprite.draw(over, pixels)?;
        above.cursor.want(Some(placed.at), placed.redrawn);
        base.elements.truncate(count);
        Some(key)
    }

    /// Nothing lies over what is scanned out, or it is composed.
    pub(super) fn nothing_above(&mut self) {
        if let Some(above) = &mut self.above {
            above.cursor.want(None, false);
            self.awaited = false;
        }
    }

    /// The client's picture stays as it is: what the overlay plane is to be
    /// told goes with the client's next one, or by itself where none comes.
    /// `again` asks to be told of a refresh; true if it will be so, without
    /// a flip of the client's buffer now.
    pub(super) fn wait_above(&mut self, again: bool) -> bool {
        let shows = self.above.as_mut();
        let Some(above) = shows.filter(|a| a.cursor.due().is_some() || a.cursor.used()) else {
            return false;
        };
        self.awaited |= again;
        let period = Duration::from_nanos(choose::refresh_ns(&self.plan.mode).into());
        // Whoever waits hears of the first refresh no picture is due on.
        let slow = (self.vrr.on() && !self.awaited).then_some(VARYING);
        let (now, vblank) = (self.now, self.vblank);
        above.cursor.arm(now, vblank, period, slow, self.awaited);
        true
    }
}
