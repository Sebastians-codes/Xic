//! While the session is locked: no bind moves anything, and the monitor
//! shows a blank with only what the locker puts on it.

use layout::Rect;

use super::Desktop;
use crate::config;
use crate::render::scale;
use crate::render::scene::{Content, Element, Scene};

impl Desktop {
    pub fn set_locked(&mut self, locked: bool) {
        if locked != self.locked {
            self.locked = locked;
            self.repeat.stop();
            self.hovered = None;
            self.dirty = true;
        }
    }

    /// Writes the covered picture into `scene`; `cover` appends what the
    /// locker shows over the whole monitor.
    pub fn compose_locked(
        &mut self,
        scene: &mut Scene,
        cover: impl FnOnce(Rect, &mut Vec<Element>),
    ) {
        let whole = Rect::new(0, 0, self.size.w, self.size.h);
        scene.size = self.size;
        scene.elements.clear();
        let blank = Element::new(Content::Fill, whole, config::LOCK_BLANK);
        scene.elements.push(blank);
        cover(whole, &mut scene.elements);
        scale::scene(scene, self.window, self.scale);
        self.dirty = false;
    }
}
