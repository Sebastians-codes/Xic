//! Layer surfaces on the monitor: arranging them, drawing and hitting them,
//! and which of them has the keyboard.

use layout::{Point, Rect};

use super::arrange::{self, Item, Wanted};
use super::pictures;
use crate::render::scene::{Cover, Element, Plane};
use crate::server::{ClientId, Hit, Server};
use crate::shell::Parent;
use crate::surface::SurfaceId;

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub client: ClientId,
    pub object: u32,
    pub surface: SurfaceId,
    /// Its monitor, by registry name.
    pub output: u32,
    wl_surface: u32,
    made: u64,
    /// It is shown over Alt+Tab's cards alone.
    titles: bool,
    /// It has what is on the titlebars, and is not shown itself.
    bars: bool,
    /// Windows are or were shown small on it.
    pictured: bool,
    /// The shell's bar or dock.
    pub(super) room: bool,
}

fn name(item: &Item<Key>) -> (ClientId, u32) {
    (item.key.client, item.key.wl_surface)
}

/// All clients' layer surfaces as they are arranged.
#[derive(Debug, Default)]
pub struct Layers {
    pub(super) made: u64,
    /// Counts the commits of the surfaces that have the titles of Alt+Tab's
    /// cards, and those that went.
    pub titles_changes: u64,
    pub pictures: pictures::News,
    /// Something changed since they were arranged.
    pub dirty: bool,
    /// Bottom layer first, and within a layer the oldest. Reused.
    pub(super) list: Vec<Item<Key>>,
    /// The monitors as they were when last arranged.
    arranged_for: Option<u32>,
    /// The monitors a fullscreen window hides layers of, and how much.
    covered: Vec<(u32, Cover)>,
    /// Reused for finding those now.
    covering: Vec<(u32, Cover)>,
    /// What each monitor leaves for its windows, as last arranged.
    pub(super) usable: Vec<(u32, Rect)>,
    /// The one the user turned to, to type into.
    pub(super) chosen: Option<(ClientId, u32)>,
    /// The one that was as a panel opened: it is again once that closes.
    earlier: Option<(ClientId, u32)>,
    /// What the user last moved the mouse over; `None` until they do.
    pub(super) under: Option<Under>,
}

/// What the mouse is over, as far as the keyboard goes with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Under {
    /// A panel one works beside.
    Panel((ClientId, u32)),
    Window,
    Neither,
}

/// Over everything and with the keyboard on demand: a panel to work beside,
/// which is turned to as a window is. The other surfaces that take keys on
/// demand, as a widget on the desktop, get them of a click alone.
pub(super) fn beside(wanted: &Wanted) -> bool {
    wanted.layer == 3 && wanted.keyboard == 2
}

impl Layers {
    pub fn placed(&self) -> impl DoubleEndedIterator<Item = &Item<Key>> {
        self.list.iter()
    }

    /// A client is gone.
    pub fn gone(&mut self, client: ClientId) {
        for panel in [self.earlier, self.chosen].into_iter().flatten() {
            if panel.0 == client {
                self.went(panel);
            }
        }
        if self.list.iter().any(|i| i.key.client == client) {
            self.titles_changes += 1;
            self.pictures.went();
            self.list.retain(|i| i.key.client != client);
            self.dirty = true;
        }
    }

    /// The user asked for a panel to work beside: it has the keyboard as it
    /// opens, or as it is pinned.
    pub(super) fn opened(&mut self, panel: (ClientId, u32)) {
        let before = self.chosen.replace(panel);
        self.earlier = before.filter(|b| *b != panel);
        self.under = None;
    }

    /// A surface is shown no more, or is no panel any longer: the panel that
    /// had the keyboard as it opened has it again.
    pub(super) fn went(&mut self, gone: (ClientId, u32)) {
        self.earlier = self.earlier.filter(|e| *e != gone);
        if self.chosen == Some(gone) {
            self.chosen = self.earlier.take();
        }
    }

    /// The user turned to that one, or to none.
    fn turn_to(&mut self, chosen: Option<(ClientId, u32)>) {
        (self.chosen, self.earlier) = (chosen, None);
    }

    fn on(&self, plane: Plane) -> impl DoubleEndedIterator<Item = &Item<Key>> {
        let of = move |layer| match plane {
            Plane::Wallpaper => layer == 0,
            Plane::Beneath => layer == 1,
            Plane::Top => layer == 2,
            Plane::Overlay => layer == 3,
            // Their popups lie over every plane.
            Plane::Popups => true,
            Plane::Drag | Plane::Titles | Plane::Piece(_) => false,
        };
        let of = move |i: &Item<Key>| match i.key.titles {
            true => plane == Plane::Titles,
            false => of(i.wanted.layer),
        };
        // Nothing of a covered one is drawn or hit, its popups neither.
        let all = self.list.iter();
        all.filter(move |i| !i.key.bars && self.in_sight(i) && of(i))
    }

    /// Those with what is on the titlebars.
    pub(super) fn bars(&self) -> impl Iterator<Item = &Item<Key>> {
        self.list.iter().filter(|i| i.key.bars && i.mapped)
    }

    /// Whether it is where the user could see it. What is not is neither
    /// drawn, hit nor answered: its frame callbacks would have the monitor
    /// shown again for nothing.
    fn in_sight(&self, item: &Item<Key>) -> bool {
        let mut covered = self.covered.iter();
        let found = covered.find(|c| c.0 == item.key.output);
        let hidden = match (found.map_or(Cover::Nothing, |c| c.1), item.wanted.layer) {
            (Cover::Nothing, _) => false,
            (Cover::Top, layer) => layer == 2,
            // All but the overlay layer.
            (Cover::All, layer) => layer <= 2,
        };
        item.mapped && !hidden
    }
}

impl Server {
    /// Arranges the layer surfaces on their monitors again if anything
    /// changed, and tells them their sizes. `covered` says of a monitor, by
    /// connector, which layers a fullscreen window hides. Whether it did:
    /// then [`Server::work_areas`] has news.
    pub fn arrange_layers(&mut self, covered: impl Fn(&str) -> Cover) -> bool {
        let layers = &mut self.shared.layers;
        let mut covering = std::mem::take(&mut layers.covering);
        covering.clear();
        let outputs = &self.shared.outputs;
        covering.extend(
            outputs
                .iter()
                .map(|o| (o.global, covered(&o.info.name)))
                .filter(|c| c.1 != Cover::Nothing),
        );
        let serial = Some(outputs.serial());
        let stale = layers.dirty || layers.arranged_for != serial || layers.covered != covering;
        if !stale {
            layers.covering = covering;
            return false;
        }
        (layers.dirty, layers.arranged_for) = (false, serial);
        layers.covering = std::mem::replace(&mut layers.covered, covering);
        self.every_client(|cx| cx.close_orphaned_layers());
        self.gather_layers();
        self.place_layers();
        for index in 0..self.shared.layers.list.len() {
            self.tell_layer(index);
        }
        self.shared.changed = true;
        true
    }

    /// The titles drawn so far count as old until the shell, which has just
    /// been told of its cards, has drawn them anew.
    pub fn outdate_titles(&mut self) {
        self.every_client(|cx| cx.fence_all(|l| l.titles));
    }

    /// What each monitor, by connector, leaves for its windows, among all
    /// monitors.
    pub fn work_areas(&self) -> impl Iterator<Item = (&str, Rect)> {
        let usable = self.shared.layers.usable.iter();
        usable.filter_map(|&(output, area)| {
            let output = self.shared.outputs.get(output)?;
            Some((output.info.name.as_str(), area))
        })
    }

    /// Lists those that have asked to be arranged. One that asked for no
    /// monitor gets the focused one now, and keeps it.
    fn gather_layers(&mut self) {
        let focused = self.shared.focused_output;
        let first = self.shared.outputs.iter().next().map(|o| o.global);
        let fallback = focused
            .filter(|&o| self.shared.outputs.get(o).is_some())
            .or(first);
        let list = &mut self.shared.layers.list;
        list.clear();
        for index in 0..self.clients.capacity() {
            let Some(client) = self.clients.handle_at(index) else {
                continue;
            };
            let Some(found) = self.clients.get_mut(client) else {
                continue;
            };
            for l in found.resources.layers.iter_mut() {
                if l.closed || !(l.asked || l.mapped) {
                    continue;
                }
                let Some(output) = l.output.or(fallback) else {
                    continue;
                };
                l.output = Some(output);
                list.push(Item {
                    key: Key {
                        client,
                        object: l.object,
                        surface: l.surface,
                        output,
                        wl_surface: l.wl_surface,
                        made: l.made,
                        titles: l.titles,
                        bars: l.bars.is_some(),
                        pictured: l.pictures.had,
                        room: l.room,
                    },
                    wanted: l.current,
                    mapped: l.mapped,
                    at: Rect::default(),
                });
            }
        }
    }

    /// Places each monitor's, and orders all bottom first.
    fn place_layers(&mut self) {
        let layers = &mut self.shared.layers;
        let order = |i: &Item<Key>| (i.key.output, i.wanted.layer, i.key.made);
        layers.list.sort_unstable_by_key(order);
        layers.usable.clear();
        for output in self.shared.outputs.iter() {
            let from = layers
                .list
                .partition_point(|i| i.key.output < output.global);
            let to = layers
                .list
                .partition_point(|i| i.key.output <= output.global);
            let usable = arrange::arrange(output.info.bounds(), &mut layers.list[from..to]);
            layers.usable.push((output.global, usable));
        }
        layers
            .list
            .sort_unstable_by_key(|i| (i.wanted.layer, i.key.made));
    }

    fn tell_layer(&mut self, index: usize) {
        let Some(item) = self.shared.layers.list.get(index).copied() else {
            return;
        };
        let shown = self.shared.layers.in_sight(&item);
        let size = (item.at.size.w, item.at.size.h);
        self.on_client(item.key.client, |cx| {
            if let Some(s) = cx.resources.surfaces.get_mut(item.key.surface) {
                s.shown = shown;
            }
            cx.show_popups(Parent::Layer(item.key.object), shown);
            match cx.resources.layer(item.key.object) {
                Some(l) if l.told != Some(size) => cx.configure_layer(item.key.object, size),
                _ => Ok(()),
            }
        });
    }

    /// Where a mapped layer surface's own surface starts.
    pub(super) fn layer_origin(&self, item: &Item<Key>) -> Option<(i32, i32)> {
        let client = self.client(item.key.client)?;
        let surface = client.resources.surfaces.get(item.key.surface)?;
        let actual = surface.current.size()?;
        Some(arrange::settle(item.at, actual, item.wanted.anchor))
    }

    /// Appends what the layer surfaces of a plane show on the monitor of
    /// registry name `output`; of popups and what is dragged, all there is,
    /// as they reach across monitors.
    pub fn compose_layers(&self, plane: Plane, output: u32, out: &mut Vec<Element>) {
        self.compose_those(plane, output, |_| true, out);
    }

    /// The same without the surfaces that windows are shown small on.
    pub fn compose_unpictured(&self, plane: Plane, output: u32, out: &mut Vec<Element>) {
        self.compose_those(plane, output, |key| !key.pictured, out);
    }

    fn compose_those(
        &self,
        plane: Plane,
        output: u32,
        those: impl Fn(&Key) -> bool,
        out: &mut Vec<Element>,
    ) {
        match plane {
            Plane::Drag => return self.compose_drag_icon(out),
            Plane::Piece(piece) => return self.compose_piece(piece, output, out),
            _ => {}
        }
        let here = |i: &&Item<Key>| plane == Plane::Popups || i.key.output == output;
        let on = self.shared.layers.on(plane);
        for item in on.filter(here).filter(|i| those(&i.key)) {
            let found = self.client(item.key.client).zip(self.layer_origin(item));
            let Some((client, origin)) = found else {
                continue;
            };
            match plane {
                Plane::Popups => {
                    let parent = Parent::Layer(item.key.object);
                    self.compose_popups(item.key.client, client, parent, origin, out);
                }
                _ => self.compose_tree(item.key.client, client, item.key.surface, origin, out),
            }
        }
    }

    /// The topmost layer surface of a plane that takes input at `point`.
    pub fn hit_layers(&self, plane: Plane, point: Point) -> Option<Hit> {
        self.shared.layers.on(plane).rev().find_map(|item| {
            let client = self.client(item.key.client)?;
            let origin = self.layer_origin(item)?;
            match plane {
                Plane::Popups => {
                    let parent = Parent::Layer(item.key.object);
                    self.hit_popups(item.key.client, client, parent, origin, point)
                }
                _ => self.hit_tree(item.key.client, client, item.key.surface, origin, point),
            }
        })
    }

    /// The topmost layer surface above the windows that keeps the keyboard
    /// to itself.
    pub(in crate::server) fn exclusive_layer(&self) -> Option<(ClientId, u32)> {
        let layers = &self.shared.layers;
        let mut seen = layers.list.iter().rev().filter(|i| layers.in_sight(i));
        let found = seen.find(|i| i.wanted.keyboard == 1 && i.wanted.layer >= 2);
        found.map(name)
    }

    /// The `wl_surface` of a client's layer surface, and whether it is in
    /// sight.
    pub(in crate::server) fn layer_root(
        &self,
        client: ClientId,
        object: u32,
    ) -> Option<(u32, bool)> {
        let layers = &self.shared.layers;
        let mut all = layers.list.iter();
        let found = all.find(|i| i.key.client == client && i.key.object == object)?;
        Some((found.key.wl_surface, layers.in_sight(found)))
    }

    /// The layer surface that has the keyboard: the topmost above the windows
    /// that keeps it to itself, else the one the user chose.
    pub(in crate::server) fn layer_keyboard(&self) -> Option<(ClientId, u32)> {
        let layers = &self.shared.layers;
        self.exclusive_layer().or_else(|| {
            let mut all = layers.list.iter().filter(|i| layers.in_sight(i));
            let chosen = all.find(|i| Some(name(i)) == layers.chosen);
            chosen.filter(|i| i.wanted.keyboard != 0).map(name)
        })
    }

    /// The user moved the mouse onto `hit`: from a panel to a window the
    /// keyboard goes along, and onto a panel. `follows` is whether it is to;
    /// else it is only noted, so that resting there does nothing afterwards.
    pub fn turn_with_mouse(&mut self, hit: Option<Hit>, follows: bool) {
        // Held by a button, the mouse is still where that went down.
        if self.dragging() || !self.shared.seat.buttons.is_empty() {
            return;
        }
        let under = match hit {
            Some(hit) if hit.popup => return,
            Some(hit) => match self.layer_of(hit.client, hit.surface) {
                Some(item) if beside(&item.wanted) => Under::Panel(name(&item)),
                Some(_) => Under::Neither,
                None => Under::Window,
            },
            None => Under::Neither,
        };
        let layers = &mut self.shared.layers;
        let before = layers.under.replace(under);
        if !follows || before.is_none_or(|b| b == under) {
            return;
        }
        match under {
            Under::Panel(panel) => layers.turn_to(Some(panel)),
            Under::Window => self.leave_panel(),
            Under::Neither => {}
        }
    }

    /// The user turned to a window: a panel beside it gives up the keyboard.
    /// Not while something is dragged: the window it is over would be told of
    /// the clipboard, which foot 1.x takes for the end of the drag.
    pub(in crate::server) fn leave_panel(&mut self) {
        if self.dragging() {
            return;
        }
        let layers = &mut self.shared.layers;
        let mut all = layers.list.iter();
        if all.any(|i| Some(name(i)) == layers.chosen && beside(&i.wanted)) {
            layers.turn_to(None);
        }
    }

    /// Something was let go over a surface: over a window, it is there that the
    /// user goes on.
    pub(in crate::server) fn turn_to_drop(&mut self, onto: Option<(ClientId, u32)>) {
        if onto.is_some_and(|(client, surface)| self.layer_of(client, surface).is_none()) {
            self.shared.layers.under = Some(Under::Window);
            self.leave_panel();
        }
    }

    /// Whether there is a panel one works beside.
    pub fn has_panel(&self) -> bool {
        let mut all = self.shared.layers.list.iter();
        all.any(|i| i.mapped && beside(&i.wanted))
    }

    /// The layer surface that a client's surface is, or is part of.
    fn layer_of(&self, client: ClientId, surface: u32) -> Option<Item<Key>> {
        let resources = &self.client(client)?.resources;
        let root = resources.surfaces.root(resources.surface(surface)?);
        let mut all = self.shared.layers.list.iter();
        let found = all.find(|i| i.key.client == client && i.key.surface == root);
        found.copied()
    }

    /// The user clicked: a layer surface that takes keys gets them, and a
    /// click anywhere else takes them away again. A click in a menu that has
    /// the grab changes nothing.
    pub(in crate::server) fn choose_layer(&mut self, hit: Option<Hit>) {
        if hit.is_some_and(|h| h.popup && self.shared.grabs.holder() == Some(h.client)) {
            return;
        }
        let found = hit.and_then(|hit| self.layer_of(hit.client, hit.surface));
        let found = found.filter(|i| i.wanted.keyboard != 0);
        self.shared.layers.turn_to(found.as_ref().map(name));
    }
}
