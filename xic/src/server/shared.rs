//! What the requests of every client share: the globals, the seat, the
//! monitor and whatever else is the compositor's rather than one client's.

use std::fs::File;
use std::time::Duration;

use super::*;
use crate::backend::fence::Timelines;
use crate::render::vulkan::ahead::Importer;

/// What a window opened now would be told: its size in the layout, and
/// covering the monitor. `(0, 0)` if unknown.
#[derive(Clone, Copy, Debug, Default)]
pub struct NewSizes {
    pub tiled: (i32, i32),
    pub fullscreen: (i32, i32),
    /// It floats, where no rule says what it is to be.
    pub float: bool,
    /// It has a titlebar of ours over it, unless it draws its own.
    pub titlebars: bool,
}

/// What requests of every client may read and change.
#[derive(Debug)]
pub struct Shared {
    pub globals: &'static [Global],
    /// The client that stands for many programs, X11's satellite: it gets
    /// more of what is shared out, and its new windows wait a moment.
    pub proxy: Option<ClientId>,
    /// What windows are looked up in as they map.
    pub rules: &'static [crate::rules::Rule],
    pub effects: effects::Effects,
    pub(super) serial: u32,
    /// How many input events have had a serial.
    pub(super) inputs: u32,
    /// The time of the last clock input.
    pub now: Duration,
    /// When the user did what is being passed on, if a device said.
    pub happened: Option<Duration>,
    /// The time the last input a client was told of was given.
    pub stamped: Duration,
    /// What clients' windows have asked of whatever arranges them.
    pub wishes: Vec<Wish>,
    /// The monitor with the keyboard's focus, by registry name.
    pub focused_output: Option<u32>,
    /// The sizes a window opened now would get.
    pub new_window: NewSizes,
    /// The window with keyboard focus.
    pub focus: Option<WindowRef>,
    pub outputs: Outputs,
    /// The keymap keyboards are given, and its size.
    pub keymap: Option<(File, u32)>,
    pub seat: Seat,
    /// The drag going on, and the drop being fetched.
    pub dnd: Dnd,
    pub dnd_actions: Actions,
    /// What drag targets said, until their sources are told.
    pub(crate) dnd_replies: Vec<(drag::Giver, Reply)>,
    /// Data sources destroyed since the last look.
    pub gone_sources: Vec<(ClientId, u32)>,
    /// xic's own process id: a client that connected from it, over a pair of
    /// sockets xic made, says nothing of which process it is.
    pub(crate) process: u32,
    /// The session lock.
    pub lock: Lock,
    pub layers: Layers,
    pub idle: Idle,
    pub ipc: Ipc,
    /// A surface that has the keyboard instead of any window.
    pub keyboard: Option<(ClientId, u32)>,
    /// The grabbing popup that has the keyboard in place of its window,
    /// which keeps the focus.
    pub menu: Option<(ClientId, u32)>,
    pub grabs: Grabs,
    /// Who has the selections, and what of them is to be kept.
    pub boards: Boards,
    pub(super) copying: crate::copying::Settings,
    /// Some surface may show something new since the last picture.
    pub changed: bool,
    /// A window there says something else of itself that decides whether, or as
    /// what, it is remembered.
    pub told_anew: bool,
    /// When the frames of games were shown.
    pub(super) paces: crate::game::pace::Paces,
    /// What clients may share as dmabufs; `None` without a renderer for it.
    pub dmabuf: Option<Offer>,
    /// What imports them ahead of being drawn; `None` without a GPU.
    pub importer: Option<Importer>,
    /// What programs capture of the monitors.
    pub captures: super::capture::Captures,
    /// Whether clients' buffers are ready.
    pub fences: Fences,
    /// What recordings keep of what was asked of the system.
    pub answers: Answers,
    /// Clients' synchronization timelines; `None` without a GPU for them.
    pub timelines: Option<Timelines>,
    /// How many dmabufs have been made: their serials.
    pub imports: u64,
    pub tokens: Tokens,
    pub foreign: Foreign,
    /// What the pointer should look like, and whether that changed.
    pub cursor: Cursor,
    pub cursor_changed: bool,
    /// The pointer drags a window: it is no client's, and configures wait
    /// for the last to be answered.
    pub paced: bool,
    /// The pointer is on a window's border and looks like it.
    pub on_border: bool,
    /// The pictures of our own cursors read so far.
    pub cursor_pictures: CursorPictures,
    pub kept_pictures: super::kept_pictures::KeptPictures,
    /// The pointer constraint in force.
    pub held: Option<Held>,
    /// The client the user took the pointer back from: nothing of it takes
    /// hold again until they click on it, or move the pointer away from it.
    pub dismissed: Option<Dismissed>,
    /// Where the pointer is to be moved to: what an unlocked client hinted.
    pub warp: Option<(i32, i32)>,
    pub pin: super::pinned::Pace,
    /// Counts the frames shown.
    pub frames: u64,
    /// A frame is reading clients' dmabufs and nothing carries its fence to
    /// them.
    pub reading: bool,
    /// The number of the latest picture made for a display that says when it
    /// shows them; 0 if none was.
    pub composed: u64,
    /// The refreshes of each monitor's display.
    pub clocks: super::Clocks,
    /// What is kept of closed windows while they fade out.
    pub remains: super::Remains,
    pub popup_fades: super::popups::PopupFades,
}

impl Shared {
    /// It is `now`; what comes next happened now unless a device says when.
    pub fn clock(&mut self, now: Duration) {
        (self.now, self.happened) = (now, None);
    }

    /// The time input passed on to a client now is given, in the protocol's
    /// milliseconds, which wrap: when it happened if a device said, and never
    /// ahead of now or before what was told last.
    pub fn stamp(&mut self) -> u32 {
        let at = self.happened.map_or(self.now, |at| at.min(self.now));
        self.stamped = at.max(self.stamped);
        self.stamped.as_millis() as u32
    }

    /// Whether a global is there to be had.
    pub fn offers(&self, iface: wire::proto::Iface) -> bool {
        use wire::proto::Iface;
        match iface {
            Iface::ZwpLinuxDmabufV1 => self.dmabuf.is_some(),
            // Explicit synchronization covers dmabufs only.
            Iface::WpLinuxDrmSyncobjManagerV1 => self.dmabuf.is_some() && self.timelines.is_some(),
            _ => true,
        }
    }

    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// A serial for an input event; see [`Visit`].
    pub(super) fn next_input_serial(&mut self) -> u32 {
        self.inputs = self.inputs.wrapping_add(1) & (u32::MAX >> 1);
        visit::input_serial(self.inputs)
    }
}
