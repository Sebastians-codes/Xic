//! The one `Action` enum and its dispatch. Each submodule holds one family of
//! actions; afterwards views are refitted and changes reported.

mod carry;
mod centre;
mod drag;
mod floating;
mod focus;
mod frame;
mod minimize;
mod movement;
mod open;
mod reopen;
mod scratch;
mod sizing;
mod snap;
mod turn;
mod windows;
mod workspaces;

pub(crate) use carry::Carried;
pub(crate) use minimize::Minimized;
pub(crate) use snap::Dragged;

use std::time::Duration;

use crate::config::Tune;
use crate::effects::Effect;
use crate::geom::{Logical, Point, Rect, Size};
use crate::gesture::Swipe;
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::{MonitorInfo, MonitorName};
use crate::seat::Seat;

pub use open::{Change, Dest, Opening, Place};
pub use snap::Fill;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizontal {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vertical {
    Up,
    Down,
}

/// Whether what fingers hold stays theirs after this.
fn leaves_hold(action: &Action) -> bool {
    matches!(
        action,
        Action::Tick
            | Action::Grab(_)
            | Action::Drag(_)
            | Action::LetGo { .. }
            | Action::ClientResized { .. }
            | Action::SetLimits { .. }
            | Action::PointerFocus(_)
            | Action::FocusMonitor(_)
            | Action::Tune(_)
    )
}

/// Whether the pointer still moves a float after this.
fn leaves_dragged(action: &Action) -> bool {
    let drags = |a: &Action| {
        matches!(
            a,
            Action::DragFloating { .. } | Action::DropFloating { .. } | Action::Raise(_)
        )
    };
    leaves_hold(action) || drags(action)
}

/// Everything that changes the layout. Keybinds, IPC and the shell's events all
/// arrive as one of these.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A new window, on the current workspace.
    OpenWindow,
    /// A new floating window of its own size, centred over `parent` on its
    /// workspace, else over the current one.
    OpenFloating {
        parent: Option<WindowId>,
        size: Size,
    },
    /// A window opens as a rule says.
    Open(Opening),
    /// A window opens where it was before; the focus stays unless the seat
    /// has it.
    Reopen(Seat),
    /// An open window is put as a rule that came late says.
    Change {
        window: WindowId,
        to: Change,
    },
    /// The focused window leaves the strip to float, or goes back.
    ToggleFloating,
    SetFloating {
        window: WindowId,
        on: bool,
    },
    /// Every window of a workspace comes to float where it lies, or goes back
    /// into the strip; but for these.
    Turn {
        workspace: WorkspaceId,
        float: bool,
        but: Vec<WindowId>,
    },
    /// Floats it, if it isn't, at this place among the monitors: on the one
    /// its middle is over, kept in reach and within the client's limits.
    PlaceFloating {
        window: WindowId,
        rect: Rect,
    },
    /// The same for a float the pointer, at `at`, drags: it goes to the
    /// monitor the pointer is on, whichever its middle is over.
    DragFloating {
        window: WindowId,
        rect: Rect,
        at: Point,
    },
    /// The pointer lets go of a float at `at`: by an edge of the screen it
    /// takes that part of it.
    DropFloating {
        window: WindowId,
        rect: Rect,
        at: Point,
    },
    /// The pointer, at `at`, carries a tile: it floats as `rect`.
    Carry {
        window: WindowId,
        rect: Rect,
        at: Point,
    },
    /// Docks the carried window where the pointer is: by an edge of the
    /// screen as wide as that, or half as wide, says.
    Drop {
        window: WindowId,
        at: Point,
    },
    /// Docks the carried window where it came from.
    PutBack(WindowId),
    /// The carried window stays floating. A float that is moved stays where
    /// it is.
    KeepFloating(WindowId),
    /// The strip under a carried window shows one column more at the side the
    /// pointer is at.
    ScrollCarried,
    /// A float goes above the others; the focus stays.
    Raise(WindowId),
    /// The focus goes from the strip to the floats, or back.
    ToggleFloatingFocus,
    /// A floating window's client has made it this size.
    ClientResized {
        window: WindowId,
        size: Size,
        /// It answers a size it was asked: the edges a drag held stay.
        answer: bool,
    },
    /// A float's client drew a picture this large, whatever it was asked.
    ClientDrew {
        window: WindowId,
        size: Size,
    },
    /// The least and most a client's window will take; 0 is no limit.
    SetLimits {
        window: WindowId,
        min: Size,
        max: Size,
    },
    /// What is around a window's own picture is this much higher than it was,
    /// or lower: its limits go with that, and a float grows by it. It is told
    /// its size again.
    Reframe {
        window: WindowId,
        by: Logical,
    },
    /// The window goes out of sight until it is activated.
    Minimize(WindowId),
    /// The focused window leaves for the scratchpad.
    SendToScratchpad,
    /// Brings a window of the scratchpad as a centred float, or sends it off
    /// again; several take turns.
    ToggleScratchpad,
    /// The window is gone.
    CloseWindow(WindowId),
    /// Ask the focused window to close.
    CloseFocused,
    FocusColumn(Horizontal),
    FocusWindow(Vertical),
    /// Swap the column with its neighbour; at the strip's end, with `cross`,
    /// move it to the next monitor.
    MoveColumn {
        to: Horizontal,
        cross: bool,
    },
    MoveWindow(Vertical),
    /// The focused window goes that way and leaves the others of its stack
    /// behind; alone in its column it goes as with `MoveColumn` and `cross`.
    MoveAside(Horizontal),
    /// A lone window joins the neighbouring column; a stacked one leaves for a
    /// column of its own on that side.
    ConsumeOrExpel(Horizontal),
    CyclePresetWidth,
    GrowWidth,
    ShrinkWidth,
    TogglePinFull,
    ToggleFullscreen,
    /// A window takes that of the work area as a float, or lies where it did
    /// before; a tile floats for it from then on.
    FillFloating {
        window: WindowId,
        to: Option<Fill>,
    },
    /// The pointer drags the edges of a tiled window: its column becomes
    /// `width` wide, the other side of `edge` staying where it is, and in a
    /// stack it becomes `height` high at the cost of its neighbour that way.
    /// The strip does not scroll for it and nothing glides.
    ResizeTiled {
        window: WindowId,
        width: Option<(Horizontal, Logical)>,
        height: Option<(Vertical, Logical)>,
    },
    /// The window's column goes back to the default width and even heights.
    ResetSize(WindowId),
    /// A float takes the size of `rect`, as far as its client's limits go.
    /// The sides in `from` are those being dragged: the ones across from
    /// them stay where `rect` has them.
    SizeFloating {
        window: WindowId,
        rect: Rect,
        from: (Option<Horizontal>, Option<Vertical>),
    },
    /// A window asked to cover its monitor, or to stop.
    SetFullscreen {
        window: WindowId,
        on: bool,
    },
    FocusWorkspace(WorkspaceId),
    MoveColumnToWorkspace(WorkspaceId),
    MoveWorkspaceToMonitor {
        workspace: WorkspaceId,
        monitor: MonitorName,
    },
    /// The next or previous workspace on this monitor, rate limited.
    WheelWorkspace(Vertical),
    /// Bring a window to the user: its workspace, its monitor, and focus.
    Activate(WindowId),
    /// The pointer moved onto a window: focus it, and scroll only to one
    /// that is fullscreen or pinned to full width.
    PointerFocus(WindowId),
    /// Keyboard focus goes to a monitor, as when the pointer moves onto it.
    /// Nothing for one that shows no workspace.
    FocusMonitor(MonitorName),
    /// With free workspaces, in a session nothing was opened in yet: the
    /// monitors show the first ones, whichever they had before.
    StartFree,
    /// Fingers take hold of the focused strip, or of the focused monitor's
    /// workspaces, to move them as they go.
    Grab(Swipe),
    /// What is held moves by this many pixels: right, or down.
    Drag(f64),
    /// What is held goes on at `velocity` pixels a second, settling where
    /// that would carry it in `throw`.
    LetGo {
        velocity: f64,
        throw: Duration,
    },
    /// Opens or closes the overview of the focused monitor.
    Overview(bool),
    /// Opens it, or closes the one that is open or opening.
    ToggleOverview,
    /// Holds the overview this far open, 0 to 1, as a finger drags it.
    OverviewAt(f64),
    /// Another workspace comes to the middle of the overview.
    OverviewScroll(Vertical),
    /// Up or down in the column, and past its end to the workspace drawn
    /// above or below.
    OverviewFocus(Vertical),
    /// A frame is due: move whatever is animating.
    Tick,
    /// A monitor appeared, or its geometry changed.
    ConnectMonitor(MonitorInfo),
    DisconnectMonitor(MonitorName),
    /// A setting changed; everything is fitted anew.
    Tune(Tune),
}

impl Layout {
    /// Changes the layout and appends what the shell must now do to `out`.
    /// An action that doesn't apply (a stale handle, a strip's end) does
    /// nothing.
    pub fn apply(&mut self, action: Action, now: Duration, out: &mut Vec<Effect>) {
        if !leaves_hold(&action) {
            self.release_hold();
        }
        if !leaves_dragged(&action) {
            self.dragged = None;
        }
        if !self.act_on_float(&action) {
            self.dispatch(action, now, out);
        }
        self.workspaces.iter_mut().for_each(|w| w.settle_focus());
        self.settle_monitors();
        self.update_views(now);
        self.report(out);
    }

    fn dispatch(&mut self, action: Action, now: Duration, out: &mut Vec<Effect>) {
        match action {
            Action::OpenWindow => self.open_window(out),
            Action::CloseWindow(window) => self.close_window(window, out),
            Action::CloseFocused => self.close_focused(out),
            Action::FocusColumn(to) => self.focus_column(to),
            Action::FocusWindow(to) => self.focus_window(to),
            Action::MoveColumn { to, cross } => self.move_column(to, cross),
            Action::MoveWindow(to) => self.move_window(to),
            Action::MoveAside(to) => self.move_aside(to),
            Action::ConsumeOrExpel(to) => self.consume_or_expel(to),
            Action::CyclePresetWidth => self.cycle_preset_width(),
            Action::GrowWidth => self.step_width(self.config.width_step),
            Action::ShrinkWidth => self.step_width(-self.config.width_step),
            Action::TogglePinFull => self.toggle_pin_full(),
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::SetFullscreen { window, on } => self.set_fullscreen(window, on),
            Action::FillFloating { window, to } => self.fill_floating(window, to),
            Action::ResizeTiled {
                window,
                width,
                height,
            } => self.resize_tiled(window, width, height),
            Action::ResetSize(window) => self.reset_size(window),
            Action::SizeFloating { window, rect, from } => self.size_floating(window, rect, from),
            Action::FocusWorkspace(ws) => self.focus_workspace(ws),
            Action::MoveColumnToWorkspace(ws) => self.move_column_to_workspace(ws),
            Action::MoveWorkspaceToMonitor { workspace, monitor } => {
                self.move_workspace(workspace, &monitor);
            }
            Action::WheelWorkspace(to) => self.wheel_workspace(to, now),
            Action::PointerFocus(window) => self.pointer_focus(window),
            Action::FocusMonitor(monitor) => {
                if let Some(at) = self.monitor_named(&monitor) {
                    self.focus_monitor(at);
                }
            }
            Action::Activate(window) => self.activate(window),
            Action::Grab(what) => self.grab(what),
            Action::Drag(by) => self.drag(by),
            Action::LetGo { velocity, throw } => self.let_go(velocity, throw, now),
            Action::Tick => {}
            Action::Overview(open) => self.set_overview(open, now),
            Action::ToggleOverview => self.set_overview(!self.overview_open(), now),
            Action::OverviewAt(progress) => self.set_overview_progress(progress),
            Action::OverviewScroll(to) => {
                let by = if to == Vertical::Up { -1 } else { 1 };
                self.scroll_overview(by, now);
            }
            Action::OverviewFocus(to) => {
                self.focus_along(to);
            }
            Action::ConnectMonitor(info) => self.connect(info),
            Action::DisconnectMonitor(monitor) => self.disconnect(&monitor),
            Action::StartFree => self.start_free(),
            Action::Tune(Tune::FreeWorkspaces(on)) => self.turn_free(on),
            Action::Tune(tune) => self.config.tune(tune),
            Action::OpenFloating { parent, size } => self.open_floating(parent, size, out),
            Action::Open(how) => self.open_as(&how, out),
            Action::Reopen(seat) => self.reopen(seat, out),
            Action::Change { window, to } => self.change(window, &to),
            Action::ToggleFloating => self.toggle_floating(),
            Action::SetFloating { window, on } => self.set_floating(window, on),
            Action::Turn {
                workspace,
                float,
                but,
            } => self.turn(workspace, float, &but),
            Action::PlaceFloating { window, rect } => self.place_floating(window, rect, None),
            Action::DragFloating { window, rect, at } => self.drag_float(window, rect, at),
            Action::DropFloating { window, rect, at } => self.drop_dragged(window, rect, at),
            Action::Raise(window) => self.raise(window),
            Action::Reframe { window, by } => self.reframe(window, by),
            Action::Minimize(window) => self.minimize(window),
            Action::SendToScratchpad => self.send_to_scratchpad(),
            Action::ToggleScratchpad => self.toggle_scratchpad(),
            Action::Carry { window, rect, at } => self.carry(window, rect, at),
            Action::Drop { window, at } => self.drop_carried(window, at),
            Action::PutBack(window) => self.put_back(window),
            Action::KeepFloating(window) => self.keep_floating(window),
            Action::ScrollCarried => self.scroll_carried(),
            Action::ToggleFloatingFocus => self.toggle_floating_focus(),
            Action::ClientResized {
                window,
                size,
                answer,
            } => self.client_resized(window, size, answer),
            Action::ClientDrew { window, size } => self.client_drew(window, size),
            Action::SetLimits { window, min, max } => self.set_limits(window, min, max),
        }
    }

    /// The strip that actions on "the focused column" work on.
    fn strip_mut(&mut self) -> &mut crate::workspace::Workspace {
        &mut self.workspaces[self.current.0]
    }
}
