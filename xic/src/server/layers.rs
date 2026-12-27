//! Layer surfaces: a shell's bar, wallpaper, launcher and notifications.
//! What their clients ask of them; `screen` has where they go and what that
//! means for the monitor.

pub mod arrange;
mod bars;
pub mod pictures;
mod room;
mod screen;

use wire::proto::xic_shell_v1;
use wire::proto::zwlr_layer_surface_v1::{error, ev};

use super::{Cx, Data, Fault};
use crate::handlers::xdg_toplevel::dismiss_popups;
use crate::shell::{Kind, Parent};
use crate::surface::SurfaceId;
pub use arrange::Wanted;
pub use screen::Layers;

/// Configures a client may leave unanswered before the oldest is forgotten.
const MOST_SENT: usize = 8;
/// More than any shell has.
const MOST_LAYERS: usize = 64;

/// A `zwlr_layer_surface_v1`.
#[derive(Debug)]
pub struct LayerSurface {
    pub object: u32,
    pub surface: SurfaceId,
    pub wl_surface: u32,
    /// Counts those ever made: the order within a layer.
    pub made: u64,
    /// The layer it was made on, which unmapping returns it to.
    first: u32,
    pub pending: Wanted,
    pub current: Wanted,
    /// Serials of configures not yet acknowledged.
    sent: Vec<u32>,
    acked: bool,
    /// Its monitor, by registry name: the one asked for, else the one that
    /// had the focus when it was first arranged.
    pub output: Option<u32>,
    /// Its monitor went away and it was told so: it takes no part any more.
    pub closed: bool,
    /// It committed without a buffer: it wants to be configured.
    pub asked: bool,
    pub mapped: bool,
    /// It has the titles of Alt+Tab's cards: shown over those alone.
    pub titles: bool,
    /// It has what is on windows' titlebars, and is not shown itself.
    bars: Option<bars::Sheet>,
    /// The windows it shows small.
    pictures: pictures::Pictures,
    fence: Fence,
    /// It is the shell's bar or dock: what of it shows is kept clear.
    pub room: bool,
    /// The size it was told last.
    pub told: Option<(i32, i32)>,
}

/// Whether what a surface with titles commits may have been drawn before the
/// shell heard that its cards or pictures lost a hidden window: until it
/// acknowledges a configure sent after that.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fence {
    No,
    /// The next configure is the one: it is unmapped, and gets one to map.
    Next,
    /// The configure of this serial is.
    Sent(u32),
    /// That one was, but its cards lost another since: one more is to come.
    Again(u32),
}

impl LayerSurface {
    /// As it is right after it was made, and again after unmapping.
    fn reset(&mut self) {
        let fresh = Wanted {
            layer: self.first,
            ..Wanted::default()
        };
        (self.pending, self.current) = (fresh, fresh);
        // What was sent stays: a client may read it only after it unmapped.
        (self.acked, self.asked, self.mapped) = (false, false, false);
        self.told = None;
        self.pictures = Default::default();
    }
}

impl Cx<'_> {
    pub fn add_layer_surface(
        &mut self,
        object: u32,
        surface: SurfaceId,
        wl_surface: u32,
        (layer, namespace): (u32, &str),
        output: Option<u32>,
    ) -> Result<(), Fault> {
        if self.resources.layers.len() >= MOST_LAYERS {
            return Err(Fault::implementation(object, "too many layer surfaces"));
        }
        self.shared.layers.made += 1;
        let mut made = LayerSurface {
            object,
            surface,
            wl_surface,
            made: self.shared.layers.made,
            first: layer,
            pending: Wanted::default(),
            current: Wanted::default(),
            sent: Vec::with_capacity(MOST_SENT),
            acked: false,
            output,
            closed: false,
            asked: false,
            mapped: false,
            titles: false,
            bars: None,
            pictures: Default::default(),
            fence: Fence::No,
            room: room::takes_room(namespace),
            told: None,
        };
        made.reset();
        self.resources.layers.push(made);
        Ok(())
    }

    /// Changes what a layer surface asks for, from its next commit.
    pub fn want(&mut self, object: u32, change: impl FnOnce(&mut Wanted)) {
        if let Some(l) = self.resources.layer(object) {
            change(&mut l.pending);
        }
    }

    /// Has the layer surface of `wl_surface` hold the cards' titles, as
    /// `object` of the shell's asked.
    pub fn show_titles_on(&mut self, object: u32, wl_surface: u32) -> Result<(), Fault> {
        let surface = self.resources.surface(wl_surface);
        let layer = surface.and_then(|s| self.resources.layer_of(s));
        let Some(layer) = layer else {
            let code = xic_shell_v1::error::NOT_A_LAYER;
            return Err(Fault::protocol(object, code, "not a layer surface"));
        };
        layer.titles = true;
        self.shared.layers.dirty = true;
        Ok(())
    }

    pub fn configure_layer(&mut self, object: u32, size: (i32, i32)) -> Result<(), Fault> {
        let serial = self.shared.next_serial();
        let Some(l) = self.resources.layer(object) else {
            return Ok(());
        };
        if l.sent.len() == MOST_SENT {
            l.sent.remove(0);
        }
        l.sent.push(serial);
        if l.fence == Fence::Next {
            l.fence = Fence::Sent(serial);
        }
        l.told = Some(size);
        let (width, height) = (size.0.max(0) as u32, size.1.max(0) as u32);
        self.send(object, |out| {
            ev::configure(out, object, serial, width, height)
        })
    }

    /// One sent before an unmap serves as the first to map again: the client
    /// that reads it late cannot tell.
    pub fn ack_layer(&mut self, object: u32, serial: u32) -> Result<(), Fault> {
        let Some(l) = self.resources.layer(object) else {
            return Ok(());
        };
        let Some(at) = l.sent.iter().position(|&s| s == serial) else {
            let code = error::INVALID_SURFACE_STATE;
            return Err(Fault::protocol(object, code, "no such configure"));
        };
        l.sent.drain(..=at);
        l.acked = true;
        match l.fence {
            Fence::Sent(f) if !l.sent.contains(&f) => l.fence = Fence::No,
            Fence::Again(f) if !l.sent.contains(&f) => {
                l.fence = Fence::Next;
                return self.fence_titles(object);
            }
            _ => {}
        }
        Ok(())
    }

    /// Configures the titles' surface as it is, for the acknowledgement: what
    /// it commits after that was drawn knowing all it was told before. One at
    /// a time, so a shell that hangs is not sent more than are remembered.
    fn fence_titles(&mut self, object: u32) -> Result<(), Fault> {
        let Some(l) = self.resources.layer(object).filter(|l| !l.closed) else {
            return Ok(());
        };
        l.fence = match l.fence {
            Fence::No | Fence::Next => Fence::Next,
            Fence::Sent(f) | Fence::Again(f) => Fence::Again(f),
        };
        match l.told.filter(|_| l.fence == Fence::Next) {
            Some(size) => self.configure_layer(object, size),
            None => Ok(()),
        }
    }

    /// Every surface of this client's that `has` them, likewise.
    fn fence_all(&mut self, has: impl Fn(&LayerSurface) -> bool) -> Result<(), Fault> {
        for at in 0..self.resources.layers.len() {
            let found = self.resources.layers.get(at).filter(|l| has(l));
            if let Some(object) = found.map(|l| l.object) {
                self.fence_titles(object)?;
            }
        }
        Ok(())
    }

    /// Whether a commit of `surface` would leave it with a buffer.
    fn shows_after(&self, surface: SurfaceId) -> bool {
        let found = self.resources.surfaces.get(surface);
        found.is_some_and(|s| match s.pending.attach {
            Some(attach) => attach.is_some(),
            None => s.current.buffer.is_some(),
        })
    }

    /// Refuses a commit of a layer surface that may not happen.
    pub fn layer_commit(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        let content = self.shows_after(surface);
        let Some(l) = self.resources.layer_of(surface) else {
            return Ok(());
        };
        if content && !l.acked {
            let code = error::INVALID_SURFACE_STATE;
            return Err(Fault::protocol(
                l.object,
                code,
                "buffer before the first ack",
            ));
        }
        if !l.pending.sized() {
            let why = "a length of 0 needs both its edges";
            return Err(Fault::protocol(l.object, error::INVALID_SIZE, why));
        }
        Ok(())
    }

    /// What the commit changed takes effect.
    pub fn layer_committed(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        let found = self.resources.surfaces.get(surface);
        let content = found.is_some_and(|s| s.current.buffer.is_some());
        let Some(l) = self.resources.layer_of(surface).filter(|l| !l.closed) else {
            return Ok(());
        };
        let anew = l.fence == Fence::No;
        self.shared.layers.titles_changes += u64::from(l.titles && anew);
        if let Some(sheet) = &mut l.bars {
            sheet.committed();
        }
        let had = l.pictures.had;
        let pictured = l.pictures.commit() || (content != l.mapped && had);
        let pictures = &mut self.shared.layers.pictures;
        pictures.note(l.pictures.had, pictured, anew);
        let mut gone = None;
        let before = std::mem::replace(&mut l.current, l.pending);
        let mut news = before != l.pending || had != l.pictures.had;
        match (content, l.mapped) {
            (true, mapped) => {
                l.mapped = true;
                news |= !mapped;
                let was = mapped && screen::beside(&before);
                let panel = (self.client, l.wl_surface);
                match (was, screen::beside(&l.current)) {
                    (false, true) => self.shared.layers.opened(panel),
                    (true, false) => self.shared.layers.went(panel),
                    _ => {}
                }
            }
            (false, true) => {
                l.reset();
                gone = Some(Parent::Layer(l.object));
                self.shared.layers.went((self.client, l.wl_surface));
                news = true;
            }
            (false, false) => news |= !std::mem::replace(&mut l.asked, true),
        }
        self.shared.layers.dirty |= news;
        match gone {
            Some(parent) => dismiss_popups(self, parent),
            None => Ok(()),
        }
    }

    /// The layer surface, or its `wl_surface`, is gone, and its popups with
    /// it.
    pub fn remove_layer(&mut self, gone: impl Fn(&LayerSurface) -> bool) -> Result<(), Fault> {
        let Some(at) = self.resources.layers.iter().position(gone) else {
            return Ok(());
        };
        let removed = self.resources.layers.remove(at);
        if let Some(s) = self.resources.surfaces.get_mut(removed.surface) {
            s.shown = false;
        }
        self.shared.layers.titles_changes += u64::from(removed.titles);
        let had = removed.pictures.had;
        self.shared.layers.pictures.note(had, had, true);
        self.shared.layers.went((self.client, removed.wl_surface));
        self.shared.layers.dirty = true;
        self.shared.changed = true;
        dismiss_popups(self, Parent::Layer(removed.object))
    }

    /// Names a layer surface as the parent of a popup made without one.
    pub fn adopt_popup(&mut self, object: u32, popup: u32) -> Result<(), Fault> {
        let &Data::Popup(xdg) = self.resources.data(popup) else {
            return Err(Fault::invalid_object(object, "not a popup"));
        };
        let awaited = match self.resources.shell.get(xdg).map(|x| &x.kind) {
            Some(Kind::Popup(p)) => match p.parent {
                Parent::Awaited(positioner) => Some(positioner),
                _ => None,
            },
            _ => None,
        };
        let Some(positioner) = awaited else {
            let code = error::INVALID_SURFACE_STATE;
            return Err(Fault::protocol(object, code, "the popup has a parent"));
        };
        let parent = Parent::Layer(object);
        let bounds = self.screen_around(parent);
        let place = positioner.place(bounds);
        if let Some(Kind::Popup(p)) = self.resources.shell.get_mut(xdg).map(|x| &mut x.kind) {
            p.parent = parent;
            p.place = place.unwrap_or(p.place);
        }
        Ok(())
    }

    /// Where the surface of this client's layer surface starts on the
    /// monitor.
    pub(super) fn layer_origin_of(&self, object: u32) -> Option<(i32, i32)> {
        let mut found = self.shared.layers.placed();
        let item = found.find(|p| p.key.client == self.client && p.key.object == object)?;
        let surface = self.resources.surfaces.get(item.key.surface)?;
        let actual = surface
            .current
            .size()
            .unwrap_or((item.at.size.w, item.at.size.h));
        Some(arrange::settle(item.at, actual, item.wanted.anchor))
    }

    /// The monitor a client's layer surface is on, once arranged.
    pub(super) fn layer_output_of(&self, object: u32) -> Option<u32> {
        let mut found = self.shared.layers.placed();
        let item = found.find(|p| p.key.client == self.client && p.key.object == object)?;
        Some(item.key.output)
    }

    /// Tells each layer surface whose monitor is gone that it is closed.
    pub(super) fn close_orphaned_layers(&mut self) -> Result<(), Fault> {
        for index in 0..self.resources.layers.len() {
            let outputs = &self.shared.outputs;
            let found = self.resources.layers.get_mut(index);
            let orphan =
                found.filter(|l| !l.closed && l.output.is_some_and(|o| outputs.get(o).is_none()));
            let Some(layer) = orphan else {
                continue;
            };
            layer.reset();
            layer.closed = true;
            let (object, surface) = (layer.object, layer.surface);
            if let Some(s) = self.resources.surfaces.get_mut(surface) {
                s.shown = false;
            }
            self.send(object, |out| ev::closed(out, object))?;
            dismiss_popups(self, Parent::Layer(object))?;
        }
        Ok(())
    }
}
