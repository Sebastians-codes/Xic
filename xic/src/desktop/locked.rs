//! While the session is locked: no bind moves anything, and the monitor
//! shows a blank with only what the locker puts on it.

use layout::Rect;

use super::Desktop;
use crate::config;
use crate::render::scale;
use crate::render::scene::{self, Content, Element, Scene};

impl Desktop {
    pub fn set_locked(&mut self, locked: bool) {
        if locked != self.locked {
            self.end_gesture();
            self.locked = locked;
            self.repeat.stop();
            self.end_switch(false);
            self.cancel_drag();
            self.apply(layout::Action::Overview(false));
            self.hovered = None;
            self.dirty = true;
        }
        self.check_picking();
    }

    /// Writes the covered picture of monitor `number` into `scene`; `cover`
    /// appends what the locker shows over it: given its connector and where it
    /// lies among the monitors, at places among them.
    pub fn compose_locked(
        &mut self,
        number: u32,
        scene: &mut Scene,
        cover: impl FnOnce(&str, Rect, &mut Vec<Element>),
    ) {
        scene.elements.clear();
        scene.fullscreen = false;
        let Some(monitor) = self.monitors.get(number) else {
            scene.size = Default::default();
            return;
        };
        let size = monitor.size();
        let whole = Rect::new(0, 0, size.w, size.h);
        scene.size = size;
        let blank = Element::new(Content::Fill, whole, config::LOCK_BLANK);
        scene.elements.push(blank);
        cover(monitor.connector(), monitor.bounds(), &mut scene.elements);
        scene::shift(&mut scene.elements[1..], monitor.origin());
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }
}
