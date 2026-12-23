//! The picture of a monitor: its scene, built from the layout with what
//! clients show.

use layout::Rect;

use super::{Desktop, OWN};
use crate::render::scale;
use crate::render::scene::{self, Element, Plane, Scene};
use crate::server::WindowRef;

impl Desktop {
    /// Writes the current picture of monitor `number` into `scene` and counts
    /// it as seen. `contents` appends what a client's window, or the popups on
    /// it, show, at a place among the monitors.
    pub fn compose(
        &mut self,
        scene: &mut Scene,
        contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) {
        self.compose_with(OWN, scene, contents, |_, _| {}, |_| None, |_, _, _| {});
    }

    /// The same with `layers` appending what lies on each plane, among the
    /// monitors too, `opacity` giving the windows that have their own strength,
    /// and `kept` appending what a closed client window last showed. A monitor
    /// that is not there has an empty scene.
    pub fn compose_with(
        &mut self,
        number: u32,
        scene: &mut Scene,
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        layers: impl FnMut(Plane, &mut Vec<Element>),
        opacity: impl Fn(WindowRef) -> Option<f32>,
        kept: impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    ) {
        let clients = &self.clients;
        let Some(monitor) = self.monitors.get(number) else {
            scene.size = Default::default();
            scene.elements.clear();
            scene.fullscreen = false;
            return;
        };
        let stage = self.stage(monitor);
        let sources = scene::Sources {
            paint: |window| self.paint(window, &opacity),
            contents: |window, rect, popups, out: &mut Vec<Element>| {
                if let Some(client) = clients.of(window) {
                    contents(client, rect, popups, out);
                }
            },
            layers,
            kept,
            opacity: &opacity,
        };
        scene::build(scene, stage, sources);
        self.frame_hold = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }

    /// Runs `compose` for a picture no monitor is shown, which therefore
    /// shows nothing of what changed.
    pub fn aside(&mut self, compose: impl FnOnce(&mut Self)) {
        let kept = (self.dirty, self.frame_hold, self.swipes.drawn);
        compose(self);
        (self.dirty, self.frame_hold, self.swipes.drawn) = kept;
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
}
