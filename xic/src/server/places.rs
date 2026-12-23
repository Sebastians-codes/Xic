//! Which monitor each surface is on: its client is told when it comes onto
//! another, with that one's scale, and a monitor's refresh is only its
//! surfaces'.

use wire::proto::{wl_surface, wp_fractional_scale_v1};

use layout::Rect;

use super::{Cx, Data, Fault, Server, WindowRef};
use crate::shell::Kind;
use crate::surface::SurfaceId;

impl Cx<'_> {
    /// The monitor of a surface tree rooted at `id`, as things are arranged;
    /// 0 for one on no monitor in particular.
    fn place_of(&self, id: SurfaceId) -> u32 {
        let outputs = &self.shared.outputs;
        let mut shell = self.resources.shell.iter();
        if let Some((xdg, _)) = shell.find(|(_, x)| x.surface == id) {
            let screen = self.corner(xdg).map(|(_, screen)| screen);
            let found = screen.and_then(|s| outputs.iter().find(|o| o.info.bounds() == s));
            return found.map_or(0, |o| o.global);
        }
        let mut layers = self.resources.layers.iter();
        if let Some(layer) = layers.find(|l| l.surface == id) {
            return layer.output.filter(|_| !layer.closed).unwrap_or(0);
        }
        let mut locks = self.resources.lock_surfaces.iter();
        let lock = locks.find(|l| l.surface == id);
        lock.map_or(0, |l| l.output)
    }

    /// Notes where each surface tree is now.
    fn locate(&mut self) {
        for index in 0..self.resources.surfaces.capacity() {
            let Some(id) = self.resources.surfaces.at(index) else {
                continue;
            };
            if self.resources.surfaces.root(id) != id {
                continue;
            }
            let place = self.place_of(id);
            if let Some(s) = self.resources.surfaces.get_mut(id)
                && place != 0
            {
                s.output = place;
            }
        }
    }

    /// Tells the client of its surfaces that came onto another monitor, or
    /// whose monitor's scale changed.
    pub(super) fn settle_places(&mut self) -> Result<(), Fault> {
        self.locate();
        for index in 0..self.resources.surfaces.capacity() {
            let surfaces = &self.resources.surfaces;
            let Some(id) = surfaces.at(index).filter(|&id| surfaces.mapped(id)) else {
                continue;
            };
            let place = surfaces.get(surfaces.root(id)).map_or(0, |r| r.output);
            let Some(surface) = surfaces.get(id) else {
                continue;
            };
            let (object, entered, told) = (surface.object, surface.entered, surface.told_scale);
            let Some(scale) = self.shared.outputs.get(place).map(|o| o.info.scale) else {
                continue;
            };
            if let Some(s) = self.resources.surfaces.get_mut(id) {
                (s.entered, s.told_scale) = (place, scale);
            }
            if entered != place {
                self.crossed(object, entered, false)?;
                self.crossed(object, place, true)?;
            }
            if told != scale {
                self.prefer(id, scale)?;
            }
        }
        Ok(())
    }

    /// Says that a surface entered or left a monitor, for each object the
    /// client has of it.
    fn crossed(&mut self, surface: u32, output: u32, entered: bool) -> Result<(), Fault> {
        if output == 0 {
            return Ok(());
        }
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if matches!(self.resources.data(object), Data::Output(g) if *g == output) {
                self.send(surface, |out| match entered {
                    true => wl_surface::ev::enter(out, surface, object),
                    false => wl_surface::ev::leave(out, surface, object),
                })?;
            }
        }
        Ok(())
    }

    /// A monitor was bound: the surfaces already on it are on it for this
    /// object too.
    pub fn enter_output(&mut self, object: u32, output: u32) -> Result<(), Fault> {
        for index in 0..self.resources.surfaces.capacity() {
            let surfaces = &self.resources.surfaces;
            let found = surfaces.at(index).and_then(|id| surfaces.get(id));
            if let Some(surface) = found.filter(|s| s.entered == output).map(|s| s.object) {
                self.send(surface, |out| wl_surface::ev::enter(out, surface, object))?;
            }
        }
        Ok(())
    }

    fn prefer(&mut self, surface: SurfaceId, scale: u32) -> Result<(), Fault> {
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if matches!(self.resources.data(object), Data::Fraction(s) if *s == surface) {
                self.send(object, |out| {
                    wp_fractional_scale_v1::ev::preferred_scale(out, object, scale)
                })?;
            }
        }
        Ok(())
    }

    /// The scale a surface is to draw at: its monitor's, once it is on one.
    pub fn scale_for(&self, surface: SurfaceId) -> u32 {
        let surfaces = &self.resources.surfaces;
        let place = surfaces.get(surfaces.root(surface)).map_or(0, |r| r.output);
        let on = self.shared.outputs.get(place).map(|o| o.info.scale);
        on.unwrap_or_else(|| self.shared.outputs.scale())
    }
}

impl Server {
    /// Tells clients where their surfaces are now: `all` of them after a
    /// window or a monitor may have changed, else only those that sent
    /// requests since they were last told.
    pub fn settle_places(&mut self, all: bool) {
        self.every_client(|cx| {
            let asked = std::mem::take(&mut cx.resources.asked);
            match all || asked {
                true => cx.settle_places(),
                false => Ok(()),
            }
        });
    }

    /// Panics unless `windows` and every surface are where they were last
    /// told to be: what leaving that out relies on. For debug builds.
    pub fn check_places(&mut self, windows: impl Iterator<Item = (WindowRef, Rect, Rect)>) {
        for (window, rect, screen) in windows {
            let client = self.clients.get(window.client);
            let xdg = client.and_then(|c| c.resources.shell.get(window.xdg));
            if let Some(Kind::Toplevel(t)) = xdg.map(|x| &x.kind) {
                assert_eq!(t.at, Some((rect.loc.x, rect.loc.y)), "{window:?} moved");
                let on = (screen.loc.x, screen.loc.y, screen.size.w, screen.size.h);
                assert_eq!(t.screen, on, "{window:?} is on another monitor");
            }
        }
        self.every_client(|cx| {
            let surfaces = &cx.resources.surfaces;
            for id in (0..surfaces.capacity()).filter_map(|at| surfaces.at(at)) {
                let place = cx.place_of(surfaces.root(id));
                let known = surfaces.get(surfaces.root(id)).map_or(0, |r| r.output);
                assert!(place == 0 || place == known, "{id:?} is on another monitor");
                let entered = surfaces.get(id).map_or(0, |s| s.entered);
                let told = !surfaces.mapped(id) || entered == known;
                assert!(told, "{id:?} was not told of its monitor");
            }
            Ok(())
        });
    }
}
