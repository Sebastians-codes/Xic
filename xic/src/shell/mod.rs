//! One client's `xdg_shell` surfaces: what role each has taken, the
//! configure/ack exchange and when it is mapped. Pure: handlers send what it
//! says. It knows no wire protocol and nothing of the layout.

pub mod positioner;
mod serials;
mod shape;

#[cfg(test)]
mod tests;

use std::time::Duration;

use crate::handles::{Handle, Slots};
use crate::surface::{Rect, SurfaceId};

pub use positioner::Positioner;
pub use serials::Serials;
pub use shape::Shape;

/// The most `xdg_surface`s one client may have: each may be a window.
pub const MAX_SURFACES: usize = 128;

pub type XdgId = Handle<XSurface>;

/// How small and how large a window may be; `(0, 0)`: no limit.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub min: (i32, i32),
    pub max: (i32, i32),
}

impl Limits {
    /// Whether they contradict each other.
    pub fn clash(&self) -> bool {
        let clash = |min: i32, max: i32| min > 0 && max > 0 && min > max;
        clash(self.min.0, self.max.0) || clash(self.min.1, self.max.1)
    }
}

#[derive(Debug, Default)]
pub struct Toplevel {
    pub object: u32,
    pub title: String,
    pub app_id: String,
    pub limits: Limits,
    /// The decoration object, if the client made one.
    pub decoration: Option<u32>,
    /// Its titlebar is left to us: a client that made such an object and did
    /// not ask to draw its own. One that never did draws what it wants.
    pub leaves_bar: bool,
    /// Its `xdg_dialog_v1`, and whether that says it is modal.
    pub dialog: Option<u32>,
    pub modal: bool,
    /// What it asked for itself.
    pub wants_fullscreen: bool,
    /// The window it named as its parent.
    pub parent: Option<Above>,
    /// The size of what it committed last.
    pub committed: (i32, i32),
    /// The sizes a frame drawn before the last new size may still have: what
    /// it showed then and what it was told before. Nothing once it has
    /// committed any other.
    pub late: Option<[(i32, i32); 2]>,
    /// Where it is among the monitors, once arranged.
    pub at: Option<(i32, i32)>,
    /// And the monitor it is on, `(x, y, width, height)`.
    pub screen: (i32, i32, i32, i32),
    /// What it should be told.
    pub shape: Shape,
    /// What it was told last.
    pub told: Option<Shape>,
    /// The window rules that matched it, once mapped.
    pub ruled: crate::rules::Matched,
    /// The names it mapped without, the app id and the title: rules are
    /// looked up again as each comes.
    pub missing: (bool, bool),
}

impl Toplevel {
    /// A window that floats by itself: a dialog of another, or one of a fixed
    /// size. Never one asking for the screen.
    pub fn is_dialog(&self) -> bool {
        let Limits { min, max } = self.limits;
        let fixed = min == max && min.0 > 0 && min.1 > 0;
        (self.parent.is_some() || fixed) && !self.wants_fullscreen
    }
}

/// The parent of a toplevel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Above {
    /// Another of its client's.
    Own(XdgId),
    /// Another client's, by the number of its import.
    Foreign(u64),
}

/// What a popup is placed against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Parent {
    Xdg(XdgId),
    /// A `zwlr_layer_surface_v1`, by its object.
    Layer(u32),
    /// Another protocol has yet to name it: the positioner waits for it.
    Awaited(Positioner),
}

#[derive(Debug)]
pub struct Popup {
    pub object: u32,
    pub parent: Parent,
    /// Relative to the parent's window geometry.
    pub place: Rect,
    /// The point in it that it grows out of as it opens.
    pub out_of: (i32, i32),
    /// When it mapped, if it grows.
    pub since: Option<Duration>,
    pub grab: Grab,
}

/// Where a popup stands with `xdg_popup.grab`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Grab {
    #[default]
    Never,
    /// It is in the grab chain.
    Held,
    /// The compositor dismissed it: nothing may grab on top of it.
    Dismissed,
}

#[derive(Debug, Default)]
pub enum Kind {
    #[default]
    Bare,
    Toplevel(Toplevel),
    Popup(Popup),
}

/// What a client asked for since its last commit: it counts from the next on.
#[derive(Debug, Default, Clone, Copy)]
pub struct Asked {
    pub geometry: Option<Rect>,
    /// A toplevel's, those committed too.
    pub limits: Limits,
}

impl Asked {
    /// For a commit that is made but has to wait.
    pub fn take(&mut self) -> Asked {
        let taken = *self;
        self.geometry = None;
        taken
    }
}

#[derive(Debug)]
pub struct XSurface {
    pub surface: SurfaceId,
    /// The `wl_surface`, `xdg_surface` and `xdg_wm_base` objects.
    pub wl_surface: u32,
    pub object: u32,
    pub base: u32,
    pub kind: Kind,
    pub serials: Serials,
    /// The first configure after (re)construction has gone out.
    pub configured: bool,
    pub mapped: bool,
    pub geometry: Option<Rect>,
    pub asked: Asked,
}

/// What a commit means for the shell.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Commit {
    Nothing,
    /// The initial commit: answer with a configure.
    Configure,
    Map,
    Unmap,
    /// A mapped window has other size limits now.
    Limited,
}

/// A buffer was committed before the first configure was acknowledged.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Unconfigured;

#[derive(Debug, Default)]
pub struct Shell {
    all: Slots<XSurface>,
    count: usize,
}

impl Shell {
    /// `None` when the client already has [`MAX_SURFACES`].
    pub fn create(
        &mut self,
        surface: SurfaceId,
        wl_surface: u32,
        object: u32,
        base: u32,
    ) -> Option<XdgId> {
        if self.count >= MAX_SURFACES {
            return None;
        }
        self.count += 1;
        Some(self.all.insert(XSurface {
            surface,
            wl_surface,
            object,
            base,
            kind: Kind::Bare,
            serials: Serials::default(),
            configured: false,
            mapped: false,
            geometry: None,
            asked: Asked::default(),
        }))
    }

    pub fn remove(&mut self, id: XdgId) -> Option<XSurface> {
        let removed = self.all.remove(id)?;
        self.count -= 1;
        Some(removed)
    }

    /// What its windows say they are of.
    pub fn app_ids(&self) -> impl Iterator<Item = &str> {
        self.all
            .iter()
            .filter_map(|(_, surface)| match &surface.kind {
                Kind::Toplevel(t) => Some(&*t.app_id),
                _ => None,
            })
    }

    pub fn get(&self, id: XdgId) -> Option<&XSurface> {
        self.all.get(id)
    }

    pub fn get_mut(&mut self, id: XdgId) -> Option<&mut XSurface> {
        self.all.get_mut(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (XdgId, &XSurface)> {
        self.all.iter()
    }

    pub fn capacity(&self) -> usize {
        self.all.capacity()
    }

    pub fn at(&self, index: usize) -> Option<XdgId> {
        self.all.handle_at(index)
    }

    pub fn of_surface(&self, surface: SurfaceId) -> Option<XdgId> {
        let found = self.iter().find(|(_, x)| x.surface == surface);
        found.map(|(id, _)| id)
    }

    pub fn has_popup_on(&self, parent: Parent) -> bool {
        self.iter()
            .any(|(_, x)| matches!(&x.kind, Kind::Popup(p) if p.parent == parent))
    }

    /// A commit of its surface, which will then have content or not, made
    /// after `acks` acknowledgements.
    pub fn commit(&mut self, id: XdgId, content: bool, acks: u64) -> Result<Commit, Unconfigured> {
        let Some(x) = self.all.get_mut(id) else {
            return Ok(Commit::Nothing);
        };
        let constructed = !matches!(x.kind, Kind::Bare);
        x.serials.committed(acks);
        let limited = x.take_asked();
        if x.mapped {
            if content {
                return Ok(match limited {
                    true => Commit::Limited,
                    false => Commit::Nothing,
                });
            }
            x.reset();
            return Ok(Commit::Unmap);
        }
        match content {
            true if constructed && acks > 0 => {
                x.mapped = true;
                Ok(Commit::Map)
            }
            true => Err(Unconfigured),
            false if constructed && !x.configured => {
                x.configured = true;
                Ok(Commit::Configure)
            }
            false => Ok(Commit::Nothing),
        }
    }
}

impl XSurface {
    /// What was asked since the last commit counts from this one on. Whether
    /// that changed its size limits.
    fn take_asked(&mut self) -> bool {
        let asked = &mut self.asked;
        self.geometry = asked.geometry.take().or(self.geometry);
        match &mut self.kind {
            Kind::Toplevel(t) => std::mem::replace(&mut t.limits, asked.limits) != asked.limits,
            _ => false,
        }
    }

    /// Back to before the initial commit.
    pub fn reset(&mut self) {
        self.mapped = false;
        self.configured = false;
        self.serials = Serials::default();
        match &mut self.kind {
            Kind::Toplevel(t) => t.told = None,
            Kind::Popup(p) => (p.grab, p.since) = (Grab::Never, None),
            Kind::Bare => {}
        }
    }
}
