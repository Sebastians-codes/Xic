//! While the session is locked: no bind moves anything, and the monitor
//! shows a blank with only what the locker puts on it.

use std::time::Duration;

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
            self.keys.give_up();
            self.end_switch(false);
            self.cancel_drag();
            self.apply(layout::Action::Overview(false));
            self.hovered = None;
            self.dirty = true;
        }
        self.check_picking();
    }

    /// Writes the covered picture of monitor `number` into `scene`; `cover`
    /// appends what the locker shows over it, `strength` (0 to 1) of which is
    /// seen: given its connector and where it lies among the monitors, at
    /// places among them.
    pub fn compose_locked(
        &mut self,
        number: u32,
        scene: &mut Scene,
        strength: f32,
        cover: impl FnOnce(&str, Rect, &mut Vec<Element>),
    ) {
        scene.elements.clear();
        (scene.fullscreen, scene.wallpaper) = (false, 0);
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
        fainter(&mut scene.elements[1..], strength);
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }

    /// Puts the same over the desktop's picture of monitor `number`, which is
    /// in `scene`: as the screen is being locked, or was.
    pub fn compose_cover(
        &self,
        number: u32,
        scene: &mut Scene,
        strength: f32,
        cover: impl FnOnce(Rect, &mut Vec<Element>),
    ) {
        let Some(monitor) = self.monitors.get(number).filter(|_| strength > 0.0) else {
            return;
        };
        scene.fullscreen = false;
        let from = scene.elements.len();
        cover(monitor.bounds(), &mut scene.elements);
        let over = &mut scene.elements[from..];
        scene::shift(over, monitor.origin());
        fainter(over, strength);
        scale::elements(over, monitor.scale());
    }

    /// How long what covers a locked screen takes to come and go; nothing if
    /// it does so at once.
    pub fn lock_fade(&self) -> Duration {
        match self.animations() {
            true => self.fades.duration.mul_f32(config::LOCK_FADE),
            false => Duration::ZERO,
        }
    }
}

fn fainter(elements: &mut [Element], strength: f32) {
    elements.iter_mut().for_each(|e| e.opacity *= strength);
}
