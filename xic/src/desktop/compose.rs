//! The picture of a monitor: its scene, built from the layout with what
//! clients show.

use std::cell::RefCell;

use layout::Rect;

use super::{Desktop, Monitor, OWN};
use crate::render::scale;
use crate::render::scene::{self, Element, Own, Plane, Scene, Stage};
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
        self.compose_with(
            OWN,
            scene,
            contents,
            |_, _| {},
            |_| Own::default(),
            |_, _, _| {},
        );
    }

    /// The same with `layers` appending what lies on each plane, among the
    /// monitors too, `own` giving what windows have of their own, and `kept` appending what a closed client window last showed. A monitor
    /// that is not there has an empty scene.
    pub fn compose_with(
        &mut self,
        number: u32,
        scene: &mut Scene,
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        mut layers: impl FnMut(Plane, &mut Vec<Element>),
        own: impl Fn(WindowRef) -> Own,
        mut kept: impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    ) {
        let clients = &self.clients;
        let Some(monitor) = self.monitors.get(number) else {
            scene.size = Default::default();
            scene.elements.clear();
            (scene.fullscreen, scene.wallpaper) = (false, 0);
            return;
        };
        let stage = self.stage(monitor);
        // The overview's titles are asked for among its rows' planes, beneath
        // what is carried and the layers over the windows.
        // Where the preview goes: just under the overlay layer.
        let mut under = None;
        // The windows' bars are of the shell's drawing as the layers are.
        let shell = RefCell::new(&mut layers);
        let mut planes = |plane, out: &mut Vec<Element>| match plane {
            Plane::Titles => self.append_overview_titles(number, out, &mut *shell.borrow_mut()),
            _ => {
                if plane == Plane::Overlay {
                    under = Some(out.len());
                }
                (shell.borrow_mut())(plane, out);
            }
        };
        let sources = scene::Sources {
            paint: |window| self.paint(window, &own),
            contents: |window, rect, popups, out: &mut Vec<Element>| {
                let Some(client) = clients.of(window) else {
                    return;
                };
                if popups {
                    return contents(client, self.content_in(window, rect), true, out);
                }
                let shows = |rect, out: &mut Vec<Element>| contents(client, rect, false, out);
                let of_shell = &mut *shell.borrow_mut();
                self.frame((window, client), rect, out, shows, of_shell);
            },
            layers: &mut planes,
            kept: |client, rect, out: &mut Vec<Element>| {
                self.frame_kept(client, rect, out, |rect, out| kept(client, rect, out));
            },
            own: &own,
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
        self.draw_previews(&mut scene.elements, &mut contents);
        self.draw_cards(number, scene, &mut contents, &mut layers);
        self.frame_hold = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }

    /// What monitor `monitor`'s scene is built of now.
    pub(super) fn stage<'a>(&'a self, monitor: &'a Monitor) -> Stage<'a> {
        Stage {
            layout: &self.layout,
            monitor: monitor.name(),
            origin: monitor.origin(),
            size: monitor.size(),
            sight: None,
            look: self.look_on(monitor),
            fades: &self.fades,
            now: self.now,
            wallpaper: 0,
        }
    }
}
