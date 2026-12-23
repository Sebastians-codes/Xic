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
        mut layers: impl FnMut(Plane, &mut Vec<Element>),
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
        // The overview's titles are asked for among its rows' planes, beneath
        // what is carried and the layers over the windows.
        // Where the preview goes: just under the overlay layer.
        let mut under = None;
        let mut planes = |plane, out: &mut Vec<Element>| match plane {
            Plane::Titles => self.append_overview_titles(number, out, &mut layers),
            _ => {
                if plane == Plane::Overlay {
                    under = Some(out.len());
                }
                layers(plane, out);
            }
        };
        let sources = scene::Sources {
            paint: |window| self.paint(window, &opacity),
            contents: |window, rect, popups, out: &mut Vec<Element>| {
                if let Some(client) = clients.of(window) {
                    contents(client, rect, popups, out);
                }
            },
            layers: &mut planes,
            kept,
            opacity: &opacity,
        };
        scene::build(scene, stage, sources);
        let under = under.unwrap_or(scene.elements.len());
        self.draw_pin(
            number,
            &mut scene.elements,
            under,
            &mut contents,
            &mut layers,
        );
        self.draw_cards(number, scene, &mut contents, &mut layers);
        self.frame_hold = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }
}
