//! What a client's objects stand for: its surfaces, regions, pools and
//! buffers, found by object id.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::time::Duration;

use super::management::{Draft, Told};
use super::sync::{Imported, Sync};
use crate::backend::mapping::Mapping;
use crate::shell::{Positioner, Shell, XdgId};
use crate::surface::dmabuf::Counted;

use super::{
    Board, Constraint, Inhibition, Inhibitor, LayerSurface, LockSurface, Notification, Origin,
    SERVER_ID, Visit,
};
use crate::surface::dmabuf::Params;
use crate::surface::shm::{PoolId, Shm};
use crate::surface::{BufferId, Effect, Region, SurfaceId, Surfaces};

#[derive(Debug, Default)]
pub enum Data {
    #[default]
    None,
    Surface(SurfaceId),
    Region(Region),
    Pool(PoolId),
    Buffer(BufferId),
    /// The `wl_subsurface` object of this surface.
    Subsurface(SurfaceId),
    /// An `xdg_surface` object.
    XdgSurface(XdgId),
    Toplevel(XdgId),
    Popup(XdgId),
    Positioner(Positioner),
    /// A toplevel's decoration object.
    Decoration(XdgId),
    /// A window exported to other clients, and one imported, by the numbers
    /// `Foreign` has them under.
    Exported(u64),
    Foreign(u64),
    /// A toplevel's `xdg_dialog_v1`.
    Dialog(XdgId),
    Keyboard,
    /// An activation token being asked for.
    Token(Request),
    /// The `wp_viewport` of a surface.
    Viewport(SurfaceId),
    /// An `ext_background_effect_manager_v1`, told what can be had, and the
    /// effect object of a surface.
    EffectManager,
    Effect(SurfaceId),
    /// The `wp_fractional_scale_v1` of a surface.
    Fraction(SurfaceId),
    Pointer,
    /// A pointer's `wp_cursor_shape_device_v1`.
    CursorShape,
    /// A `zwp_locked_pointer_v1` or `zwp_confined_pointer_v1`.
    Constraint,
    RelativePointer,
    SwipeGesture,
    PinchGesture,
    /// A `zwp_keyboard_shortcuts_inhibitor_v1`.
    Inhibitor,
    /// A data or primary selection device.
    Device(Board),
    /// A data or primary source and the types it offers.
    Source(Board, Vec<String>),
    /// An `ext_data_control_device_v1`, and whether it was told of the
    /// selections; a source of one, the selection it was used for and the
    /// types it offers.
    ControlDevice(bool),
    ControlSource(Option<Board>, Vec<String>),
    /// An offer made to this client.
    Offer(Board, Origin),
    /// A `zwp_linux_buffer_params_v1` and the planes it has.
    Params(Box<Params>),
    /// A `wp_linux_drm_syncobj_timeline_v1`.
    Timeline(Rc<Imported>),
    /// A `wp_linux_drm_syncobj_surface_v1` of this surface.
    Synced(SurfaceId),
    /// A `wp_fifo_v1` of this surface.
    Fifo(SurfaceId),
    /// A `wp_commit_timer_v1` of this surface.
    Timer(SurfaceId),
    /// A `wp_tearing_control_v1` of this surface.
    Tearing(SurfaceId),
    /// A `wp_alpha_modifier_surface_v1` of this surface.
    Alpha(SurfaceId),
    /// A `wp_content_type_v1` of this surface.
    ContentType(SurfaceId),
    /// A bound `wl_output`, by its registry name.
    Output(u32),
    /// A `zxdg_output_v1` of the output of this registry name.
    XdgOutput(u32),
    /// An `ext_session_lock_v1`.
    SessionLock,
    /// An `ext_session_lock_surface_v1`.
    LockSurface,
    /// A `zwlr_layer_surface_v1`.
    LayerSurface,
    /// An `ext_idle_notification_v1`.
    IdleNotification,
    /// A `zwp_idle_inhibitor_v1`.
    IdleInhibitor,
    /// An `xic_shell_v1`.
    XicShell,
    /// A `zwlr_output_manager_v1` and what it has been told.
    OutputManager(Box<Told>),
    /// A `zwlr_output_head_v1` of ours, of the output of this registry name,
    /// and a `zwlr_output_mode_v1` of one.
    OutputHead(u32),
    OutputMode(u32),
    /// A `zwlr_output_configuration_v1`.
    OutputConfig(Box<Draft>),
    /// What a configuration, by its id, asks of the head of the output of
    /// this registry name.
    ConfigHead(u32, u32),
    /// An `ext_image_capture_source_v1` of the output of this registry name.
    CaptureSource(Option<u32>),
    /// An `ext_image_copy_capture_session_v1`, by its key.
    CaptureSession(u64),
    /// An `ext_image_copy_capture_frame_v1`.
    CaptureFrame(Box<crate::server::capture::Frame>),
    /// An `ext_image_copy_capture_cursor_session_v1`; whether its capture
    /// session was asked for.
    CursorCapture(bool),
}

/// The latest input serials, oldest overwritten.
#[derive(Debug, Default)]
pub struct Serials {
    sent: [u32; 32],
    next: usize,
}

impl Serials {
    pub fn note(&mut self, serial: u32) {
        self.sent[self.next % self.sent.len()] = serial;
        self.next = (self.next + 1) % self.sent.len();
    }

    /// Whether this was one of them. Serials start at 1.
    pub fn holds(&self, serial: u32) -> bool {
        serial != 0 && self.sent.contains(&serial)
    }
}

/// What an activation token request has said so far.
#[derive(Debug, Default, Clone, Copy)]
pub struct Request {
    pub serial: Option<u32>,
    pub used: bool,
}

/// What a held commit waits for.
#[derive(Debug)]
pub enum Waits {
    /// Readable once the buffer is ready.
    Fence(OwnedFd),
    /// The surface's `fifo-v1` barrier to clear.
    Barrier,
    /// The time its commit names, which the display's refreshes turn into
    /// the time it may take effect.
    Time,
}

/// A commit that has to wait. The client's requests after it wait too.
#[derive(Debug)]
pub struct Hold {
    /// The `wl_surface` that committed.
    pub object: u32,
    pub surface: SurfaceId,
    pub wait: Waits,
}

#[derive(Debug, Default)]
pub struct Resources {
    /// The start that brought this client back after a restart, if it said.
    pub start: Option<u32>,
    pub hold: Option<Hold>,
    /// Requests ran since it was last told where its surfaces are, which
    /// they may have changed.
    pub(super) asked: bool,
    /// Buffers let go while a frame still read them, with their release
    /// points.
    pub(super) deferred: Vec<(BufferId, Option<u32>)>,
    /// Buffers displays read directly, once for each loan.
    pub(super) lent: Vec<BufferId>,
    /// What would have let go of one meanwhile.
    pub(super) withheld: Vec<(BufferId, Option<u32>)>,
    /// Presentation feedbacks of pictures the display has not answered for,
    /// each with the picture's number.
    pub(super) awaiting: VecDeque<(u32, u32, u32)>,
    /// Explicit synchronization.
    pub sync: Sync,
    /// Every dmabuf plane it has us hold keeps a clone.
    pub planes: Counted,
    /// The same for every import made ahead.
    pub early: Counted,
    /// Serials of the input this client was sent lately.
    pub input: Serials,
    /// The serial of the last pointer `enter` it was sent: what it names to
    /// set the cursor, however much input came since.
    pub entered: Option<u32>,
    /// What it was sent since the keyboard came, while it has the keyboard.
    pub visit: Visit,
    /// By object id, only those that stand for something: whoever looks for
    /// the client's pointers, say, goes over these, and a client may have
    /// very many objects that stand for nothing (registries).
    data: BTreeMap<u32, Data>,
    /// The same for the ids of the server's naming, from [`SERVER_ID`].
    own: Vec<Data>,
    pub surfaces: Surfaces,
    pub shm: Shm<Mapping>,
    pub shell: Shell,
    pub constraints: Vec<Constraint>,
    pub inhibitors: Vec<Inhibitor>,
    pub lock_surfaces: Vec<LockSurface>,
    pub layers: Vec<LayerSurface>,
    pub idle_notifications: Vec<Notification>,
    pub idle_inhibitors: Vec<Inhibition>,
    pub power_controls: Vec<super::power::Control>,
    /// An unanswered ping: its serial and when it went.
    pub ping: Option<(u32, Duration)>,
    /// That ping has waited too long.
    pub hung: bool,
    /// Reused: what surface changes ask to be done.
    pub effects: Vec<Effect>,
    /// Reused: the frame callbacks being fired.
    pub(super) due: Vec<u32>,
    /// The same for presentation feedbacks.
    pub(super) shown: Vec<u32>,
}

impl Resources {
    /// `id` names an object that exists.
    pub fn set(&mut self, id: u32, data: Data) {
        let Some(own) = id.checked_sub(SERVER_ID) else {
            self.data.insert(id, data);
            return;
        };
        let index = own as usize;
        if index >= self.own.len() {
            self.own.resize_with(index + 1, Data::default);
        }
        self.own[index] = data;
    }

    pub fn clear(&mut self, id: u32) {
        if id < SERVER_ID {
            self.data.remove(&id);
        } else if let Some(data) = self.data_mut(id) {
            *data = Data::None;
        }
    }

    pub fn data(&self, id: u32) -> &Data {
        let found = match id.checked_sub(SERVER_ID) {
            Some(own) => self.own.get(own as usize),
            None => self.data.get(&id),
        };
        found.unwrap_or(&Data::None)
    }

    pub fn data_mut(&mut self, id: u32) -> Option<&mut Data> {
        match id.checked_sub(SERVER_ID) {
            Some(own) => self.own.get_mut(own as usize),
            None => self.data.get_mut(&id),
        }
    }

    /// The first of the client's own objects after `id` that stands for
    /// something; from 0 on, one after another, all of them, whatever is
    /// done to them meanwhile.
    pub fn after(&self, id: u32) -> Option<u32> {
        let later = (Bound::Excluded(id), Bound::Unbounded);
        self.data.range(later).next().map(|(&id, _)| id)
    }

    /// The client's own objects that stand for something.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &Data)> {
        self.data.iter().map(|(&id, data)| (id, data))
    }

    pub fn surface(&self, id: u32) -> Option<SurfaceId> {
        match self.data(id) {
            Data::Surface(surface) => Some(*surface),
            _ => None,
        }
    }

    pub fn lock_surface(&mut self, object: u32) -> Option<&mut LockSurface> {
        self.lock_surfaces.iter_mut().find(|l| l.object == object)
    }

    pub fn lock_surface_of(&mut self, surface: SurfaceId) -> Option<&mut LockSurface> {
        self.lock_surfaces.iter_mut().find(|l| l.surface == surface)
    }

    pub fn lock_surface_of_any(&self, surface: SurfaceId) -> bool {
        self.lock_surfaces.iter().any(|l| l.surface == surface)
    }

    pub fn layer(&mut self, object: u32) -> Option<&mut LayerSurface> {
        self.layers.iter_mut().find(|l| l.object == object)
    }

    pub fn layer_of(&mut self, surface: SurfaceId) -> Option<&mut LayerSurface> {
        self.layers.iter_mut().find(|l| l.surface == surface)
    }

    pub fn buffer(&self, id: u32) -> Option<BufferId> {
        match self.data(id) {
            Data::Buffer(buffer) => Some(*buffer),
            _ => None,
        }
    }

    /// Copies a region object into a surface's pending state.
    pub fn copy_region(&mut self, surface: SurfaceId, region: u32, opaque: bool) -> bool {
        let Some(Data::Region(region)) = self.data.get(&region) else {
            return false;
        };
        if let Some(s) = self.surfaces.get_mut(surface) {
            let (to, set) = match opaque {
                true => (&mut s.pending.opaque, &mut s.pending.opaque_set),
                false => (&mut s.pending.input, &mut s.pending.input_set),
            };
            to.clone_from(region);
            *set = true;
        }
        true
    }
}
