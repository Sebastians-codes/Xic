//! Layer surfaces on the monitor: arranging them, drawing and hitting them,
//! and which of them has the keyboard.

use layout::{Point, Rect, Size};

use super::arrange::{self, Item};
use crate::render::scene::{Element, Plane};
use crate::server::{ClientId, Hit, Server};
use crate::shell::Parent;
use crate::surface::SurfaceId;

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub client: ClientId,
    pub object: u32,
    pub surface: SurfaceId,
    wl_surface: u32,
    made: u64,
}

fn name(item: &Item<Key>) -> (ClientId, u32) {
    (item.key.client, item.key.wl_surface)
}

/// All clients' layer surfaces as they are arranged.
#[derive(Debug, Default)]
pub struct Layers {
    pub(super) made: u64,
    /// Something changed since they were arranged.
    pub dirty: bool,
    /// Bottom layer first, and within a layer the oldest. Reused.
    list: Vec<Item<Key>>,
    arranged_for: Size,
    /// A fullscreen window covers the top layer.
    covered: bool,
    /// The one the user clicked to type into.
    chosen: Option<(ClientId, u32)>,
}

impl Layers {
    pub fn placed(&self) -> impl DoubleEndedIterator<Item = &Item<Key>> {
        self.list.iter()
    }

    /// A client is gone.
    pub fn gone(&mut self, client: ClientId) {
        if self.list.iter().any(|i| i.key.client == client) {
            self.list.retain(|i| i.key.client != client);
            self.dirty = true;
        }
    }

    fn on(&self, plane: Plane) -> impl DoubleEndedIterator<Item = &Item<Key>> {
        let of = move |layer| match plane {
            Plane::Beneath => layer < 2,
            Plane::Top => layer == 2,
            Plane::Overlay => layer == 3,
            // Their popups lie over every plane.
            Plane::Popups => true,
            Plane::Drag => false,
        };
        // Nothing of a covered one is drawn or hit, its popups neither.
        let all = self.list.iter();
        all.filter(move |i| self.in_sight(i) && of(i.wanted.layer))
    }

    /// Whether it is where the user could see it.
    fn in_sight(&self, item: &Item<Key>) -> bool {
        item.mapped && !(self.covered && item.wanted.layer == 2)
    }
}

impl Server {
    /// Arranges the layer surfaces on a monitor of `size` again if anything
    /// changed, tells them their sizes, and returns what is left for the
    /// windows.
    pub fn arrange_layers(&mut self, size: Size, covered: bool) -> Option<Rect> {
        let layers = &mut self.shared.layers;
        let stale = layers.dirty || layers.arranged_for != size || layers.covered != covered;
        if !stale || size.w <= 0 {
            return None;
        }
        (layers.dirty, layers.arranged_for, layers.covered) = (false, size, covered);
        self.gather_layers();
        let whole = Rect::new(0, 0, size.w, size.h);
        let usable = arrange::arrange(whole, &mut self.shared.layers.list);
        for index in 0..self.shared.layers.list.len() {
            self.tell_layer(index);
        }
        self.shared.changed = true;
        Some(usable)
    }

    /// Lists those that have asked to be arranged.
    fn gather_layers(&mut self) {
        let list = &mut self.shared.layers.list;
        list.clear();
        for (client, found) in self.clients.iter() {
            let asked = found
                .resources
                .layers
                .iter()
                .filter(|l| l.asked || l.mapped);
            list.extend(asked.map(|l| Item {
                key: Key {
                    client,
                    object: l.object,
                    surface: l.surface,
                    wl_surface: l.wl_surface,
                    made: l.made,
                },
                wanted: l.current,
                mapped: l.mapped,
                at: Rect::default(),
            }));
        }
        list.sort_unstable_by_key(|i| (i.wanted.layer, i.key.made));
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
    fn layer_origin(&self, item: &Item<Key>) -> Option<(i32, i32)> {
        let client = self.client(item.key.client)?;
        let surface = client.resources.surfaces.get(item.key.surface)?;
        let actual = surface.current.size()?;
        Some(arrange::settle(item.at, actual, item.wanted.anchor))
    }

    /// Appends what the layer surfaces of a plane show.
    pub fn compose_layers(&self, plane: Plane, out: &mut Vec<Element>) {
        if plane == Plane::Drag {
            return self.compose_drag_icon(out);
        }
        for item in self.shared.layers.on(plane) {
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

    /// The user clicked: a layer surface that takes keys gets them, and a
    /// click anywhere else takes them away again. A click in a menu that has
    /// the grab changes nothing.
    pub(in crate::server) fn choose_layer(&mut self, hit: Option<Hit>) {
        if hit.is_some_and(|h| h.popup && self.shared.grabs.holder() == Some(h.client)) {
            return;
        }
        let Some(hit) = hit else {
            self.shared.layers.chosen = None;
            return;
        };
        let client = self.client(hit.client);
        let root = client.and_then(|c| {
            let surface = c.resources.surface(hit.surface)?;
            Some(c.resources.surfaces.root(surface))
        });
        let mut all = self.shared.layers.list.iter();
        let found = all.find(|i| i.key.client == hit.client && Some(i.key.surface) == root);
        self.shared.layers.chosen = found
            .filter(|i| i.wanted.keyboard != 0)
            .map(|i| (i.key.client, i.key.wl_surface));
    }
}
