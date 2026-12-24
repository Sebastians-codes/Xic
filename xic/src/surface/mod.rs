//! Surface state: what clients' surfaces hold, how requests are buffered
//! until commit, the subsurface tree, and the shared-memory pools and buffers
//! behind them. Pure: changes report what the server must do as [`Effect`]s.
//! It knows no wire protocol and draws nothing.

mod aside;
mod commit;
pub mod dmabuf;
pub mod fifo;
pub mod pixel;
pub mod region;
pub mod shm;
pub mod state;
pub mod sync;
pub mod timing;
pub mod transform;
mod tree;

#[cfg(test)]
mod tests;

use crate::handles::{Handle, Slots};

pub use aside::Aside;
pub use commit::CommitError;
pub use region::{Rect, Region};
pub use state::{Attached, Current, Delta, EVERYTHING, HISTORY, NOTHING};
pub use transform::Transform;
pub use tree::{Link, MAX_DEPTH, MAX_SUBSURFACES, TreeError};

pub type SurfaceId = Handle<Surface>;
pub type BufferId = Handle<shm::Buffer>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// A surface now keeps this buffer's content.
    Hold(BufferId),
    /// It no longer does; with no keeper left the client gets it back. The
    /// number is of the release point its commit set.
    Drop(BufferId, Option<u32>),
    /// This frame callback will never fire.
    Discard(u32),
    /// The content this presentation feedback was for will never be shown.
    Unseen(u32),
}

/// What a surface is used as. Once taken, a role stays.
impl Effect {
    /// The end of keeping what was attached.
    fn dropping(attached: Attached) -> Self {
        Effect::Drop(attached.buffer, attached.release)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    None,
    Subsurface,
    /// An `xdg_toplevel`, or about to be one again.
    Toplevel,
    Popup,
    /// Taken by `wl_pointer.set_cursor` once there is a seat.
    Cursor,
    /// Given to `wl_data_device.start_drag`.
    DragIcon,
    /// An `ext_session_lock_surface_v1`, or one again.
    Lock,
    /// A `zwlr_layer_surface_v1`, or one again.
    Layer,
}

/// What kind of picture a surface shows, as its client says.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Unsaid,
    Photo,
    Video,
    Game,
}

#[derive(Debug, Default)]
pub struct Surface {
    /// Its `wl_surface` object.
    pub object: u32,
    pub role: Role,
    /// A `wl_subsurface` object for it exists.
    pub sub_object: bool,
    /// So does a `wp_fifo_v1`.
    pub fifo: bool,
    /// And a `wp_commit_timer_v1`, and a `wp_tearing_control_v1`.
    pub timer: bool,
    pub tearing: bool,
    /// A `wp_viewport` and a `wp_fractional_scale_v1` exist for it.
    pub viewport: bool,
    pub fraction: bool,
    /// And an `ext_background_effect_surface_v1`.
    pub effect: bool,
    /// And a `wp_alpha_modifier_surface_v1`.
    pub alpha: bool,
    /// And a `wp_content_type_v1`.
    pub typed: bool,
    /// Its place under a parent surface.
    pub link: Option<Link>,
    /// Itself and its children, bottom first.
    pub stack: Vec<SurfaceId>,
    /// The order that takes effect with its next state.
    pub(crate) next_stack: Vec<SurfaceId>,
    /// Whatever displays it says it is in sight. Only asked of tree roots.
    pub shown: bool,
    /// The last refresh told it to draw, and it has not committed since.
    pub told: bool,
    /// A small picture of it is in sight, whether or not it is itself.
    pub peeked: bool,
    /// A pinned preview shows it, or captures of it alone. If nothing else
    /// does, it draws at a pace of its own, not at any monitor's refresh.
    pub pinned: bool,
    pub captured: bool,
    /// The monitor it is on, by the name whatever displays it gives; 0 if on
    /// none in particular. Only asked of tree roots.
    pub output: u32,
    /// The monitor its client was last told it is on, and the scale; 0 for
    /// none yet.
    pub entered: u32,
    pub told_scale: u32,
    pub pending: Delta,
    /// Committed by a synchronized subsurface, waiting for the parent.
    pub(crate) cached: Delta,
    pub(crate) has_cache: bool,
    pub current: Current,
}

/// One client's surfaces.
#[derive(Debug, Default)]
pub struct Surfaces {
    pub(crate) all: Slots<Surface>,
    /// How many have a parent.
    pub(crate) linked: usize,
    /// The screen is locked: only what a locker or the pointer shows is in
    /// sight.
    pub curtain: bool,
    /// While one monitor's refresh is dealt with, that monitor: what is on
    /// others has no part in it.
    pub beat: Option<u32>,
    /// What is dealt with is the pinned preview's pace instead: only what
    /// draws for it alone has a part.
    pub pin_beat: bool,
}

impl Surfaces {
    pub fn create(&mut self) -> SurfaceId {
        let id = self.all.insert(Surface::default());
        if let Some(surface) = self.all.get_mut(id) {
            surface.stack.push(id);
            surface.next_stack.push(id);
        }
        id
    }

    pub fn get(&self, id: SurfaceId) -> Option<&Surface> {
        self.all.get(id)
    }

    /// The number of slots, in use or not: the bound for `at`.
    pub fn capacity(&self) -> usize {
        self.all.capacity()
    }

    /// The surface in a slot, to walk them while changing them.
    pub fn at(&self, index: usize) -> Option<SurfaceId> {
        self.all.handle_at(index)
    }

    pub fn get_mut(&mut self, id: SurfaceId) -> Option<&mut Surface> {
        self.all.get_mut(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (SurfaceId, &Surface)> {
        self.all.iter()
    }

    /// Removes a surface; its children stay, unmapped, without a parent.
    pub fn destroy(&mut self, id: SurfaceId, out: &mut Vec<Effect>) {
        self.unlink(id, out);
        self.orphan_children(id, out);
        let Some(mut surface) = self.all.remove(id) else {
            return;
        };
        surface.pending.discard(out);
        surface.cached.drop_held(out);
        surface.current.drop_all(out);
    }

    /// Whether it has content and, for a subsurface, so do its ancestors.
    pub fn mapped(&self, id: SurfaceId) -> bool {
        let mut at = id;
        for _ in 0..=MAX_DEPTH {
            let Some(surface) = self.all.get(at) else {
                return false;
            };
            if surface.current.buffer.is_none() {
                return false;
            }
            match surface.link {
                Some(link) => at = link.parent,
                None => return surface.role != Role::Subsurface,
            }
        }
        false
    }

    /// Mapped, and the root of its tree is in sight.
    pub fn visible(&self, id: SurfaceId) -> bool {
        let root = self.all.get(self.root(id));
        let behind = |r: &Surface| self.curtain && !matches!(r.role, Role::Lock | Role::Cursor);
        let seen = |r: &Surface| r.shown || r.peeked || r.pinned || r.captured;
        root.is_some_and(|r| seen(r) && !behind(r)) && self.mapped(id)
    }

    /// Whether no monitor shows the surface's tree, but the pinned preview or
    /// captures of it alone.
    pub fn apart(&self, id: SurfaceId) -> bool {
        let root = self.all.get(self.root(id));
        root.is_some_and(|r| (r.pinned || r.captured) && !r.shown && !r.peeked)
    }

    /// The monitor the surface's tree is on; 0 if none in particular.
    pub fn output_of(&self, id: SurfaceId) -> u32 {
        self.all.get(self.root(id)).map_or(0, |r| r.output)
    }

    /// Whether the refresh being dealt with is also this surface's.
    pub fn on_beat(&self, id: SurfaceId) -> bool {
        match self.pin_beat {
            true => self.apart(id),
            false => !self.apart(id) && self.answered_by(id, self.beat),
        }
    }

    /// Whether a refresh of the monitor `beat`, or with `None` of all, is
    /// also this surface's.
    pub fn answered_by(&self, id: SurfaceId, beat: Option<u32>) -> bool {
        beat.is_none_or(|beat| {
            let root = self.all.get(self.root(id));
            root.is_none_or(|r| r.output == 0 || r.output == beat)
        })
    }

    /// Whether a surface in sight that a refresh of monitor `beat`, or with
    /// `None` of all, told to draw has yet to commit.
    pub fn awaited(&self, beat: Option<u32>) -> bool {
        let mut all = self.iter();
        let monitors = |id| !self.apart(id) && self.answered_by(id, beat);
        all.any(|(id, s)| s.told && self.visible(id) && monitors(id))
    }

    /// The presentation feedbacks of what visible surfaces show now, which a
    /// picture just made holds.
    pub fn take_feedback(&mut self, mut each: impl FnMut(u32)) {
        for index in 0..self.all.capacity() {
            let Some(id) = self.all.handle_at(index) else {
                continue;
            };
            if !self.visible(id) || !self.on_beat(id) {
                continue;
            }
            if let Some(surface) = self.all.get_mut(id) {
                surface.current.feedback.drain(..).for_each(&mut each);
            }
        }
    }

    /// Each visible surface of the refresh being dealt with that shows a
    /// buffer: its version and size, for the frame trace.
    pub fn each_shown(&self, mut each: impl FnMut(SurfaceId, u64, (i32, i32))) {
        for index in 0..self.all.capacity() {
            let Some(id) = self.all.handle_at(index) else {
                continue;
            };
            if !self.visible(id) || !self.on_beat(id) {
                continue;
            }
            let Some(surface) = self.all.get(id) else {
                continue;
            };
            if let Some(size) = surface.current.size() {
                each(id, surface.current.version, size);
            }
        }
    }

    /// Collects the frame callbacks that are due now, and into `shown`, if
    /// given, the presentation feedbacks of what was shown: those of visible
    /// surfaces. Their damage counts as drawn.
    pub fn take_frames(&mut self, due: &mut Vec<u32>, mut shown: Option<&mut Vec<u32>>) {
        for index in 0..self.all.capacity() {
            let Some(id) = self.all.handle_at(index) else {
                continue;
            };
            if !self.visible(id) || !self.on_beat(id) {
                continue;
            }
            if let Some(surface) = self.all.get_mut(id) {
                surface.told = !surface.current.frames.is_empty();
                due.append(&mut surface.current.frames);
                if let Some(shown) = shown.as_deref_mut() {
                    shown.append(&mut surface.current.feedback);
                }
                surface.current.damage.clear();
                surface.current.buffer_damage.clear();
            }
        }
    }
}
