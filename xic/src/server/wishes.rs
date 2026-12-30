//! What passes between the clients' windows and whatever arranges them:
//! wishes go out of the server, orders come in.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::input::touchpad::Gesture;
use crate::rules::Set;
use crate::shell::XdgId;

use super::ClientId;

/// A client's toplevel window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRef {
    pub client: ClientId,
    pub xdg: XdgId,
}

/// What `xic_shell_v1` asks of whatever arranges the windows. Windows are
/// named by their number, actions by the protocol's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellWish {
    FocusWorkspace(u32),
    FocusWindow(u32),
    /// The same, and the pointer goes along.
    GoToWindow(u32),
    CloseWindow(u32),
    ToggleFullscreen(u32),
    Act(u32),
    Quit,
    Lock,
    Record,
    /// The next key is to be told, not done; or not any more.
    CatchKey(bool),
}

/// What a window says of itself as it maps; `(0, 0)` limits are none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct About {
    pub size: (i32, i32),
    pub min: (i32, i32),
    pub max: (i32, i32),
    /// It floats by itself, centred on `parent` if it has one.
    pub dialog: bool,
    pub parent: Option<WindowRef>,
    /// What the window rules set.
    pub set: Set,
    /// It draws its own titlebar, if any.
    pub own_bar: bool,
    /// A hash of its app id; 0 with none.
    pub app: u64,
    /// The start its program came by, after a restart of xic.
    pub start: Option<u32>,
    /// One of the X11 programs, whose starts are not known.
    pub x11: bool,
}

/// An app id as a number that takes no allocation to pass on; 0 with none.
pub fn app_hash(app_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    app_id.hash(&mut hasher);
    match app_id.is_empty() {
        true => 0,
        false => hasher.finish().max(1),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Mapped {
        window: WindowRef,
        fullscreen: bool,
        /// An X11 one, taken in only once it has stayed a moment.
        settle: bool,
        about: About,
    },
    /// A floating window's client drew a picture this large, having heard
    /// all it was told.
    Drawn {
        window: WindowRef,
        size: (i32, i32),
    },
    /// A floating window has made itself this size.
    Resized {
        window: WindowRef,
        size: (i32, i32),
        /// It may still be answering a size it was asked, not resizing of
        /// its own accord.
        answer: bool,
    },
    /// A mapped window has said anew what sizes it takes.
    Limits {
        window: WindowRef,
        min: (i32, i32),
        max: (i32, i32),
    },
    /// A mapped window has said anew which app it is of.
    App {
        window: WindowRef,
        app: u64,
    },
    Unmapped(WindowRef),
    /// A mapped window draws its own titlebar from now on, or leaves it to us.
    OwnBar {
        window: WindowRef,
        own: bool,
    },
    /// Rules match a mapped window that did not before.
    Ruled {
        window: WindowRef,
        set: Set,
    },
    /// A monitor, by its backend's number, is to be scaled, in 120ths.
    Scale {
        monitor: u32,
        scale: u32,
    },
    /// Something xic's shell asks.
    Shell(ShellWish),
    /// A valid activation: bring the window to the user.
    Activate(WindowRef),
    Fullscreen {
        window: WindowRef,
        on: bool,
    },
    /// The user took hold of a window's title bar or border: move it, or
    /// with `edges` (`xdg_toplevel.resize_edge`) resize it, while `button`
    /// is down.
    Grab {
        window: WindowRef,
        button: u32,
        edges: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Order {
    Configure {
        window: WindowRef,
        size: (i32, i32),
        fullscreen: bool,
        floating: bool,
    },
    /// Keyboard focus is now here, or on no client window.
    Focus(Option<WindowRef>),
    Visible {
        window: WindowRef,
        visible: bool,
    },
    /// A window is drawn small somewhere, or no longer: while it is, it is
    /// asked for frames though it be hidden, and hears nothing else of it.
    Peek {
        window: WindowRef,
        on: bool,
    },
    /// The pinned preview shows a window, or no longer: while it does, it is
    /// asked for frames at the preview's pace though it be hidden.
    Pin {
        window: WindowRef,
        on: bool,
    },
    Close(WindowRef),
    /// What was kept of a closed window to fade it out can go.
    Forget(WindowRef),
    /// A key for the focused client.
    Key {
        code: u32,
        pressed: bool,
    },
    /// The keyboard went elsewhere: let go of every key.
    ReleaseKeys,
    /// The pointer is taken from the clients: let go of every button, but one
    /// that drags something, which stays theirs.
    ReleaseButtons,
    /// The user reached for Mod: whoever holds the pointer lets go.
    ReleaseHolds,
    Modifiers {
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    },
    /// How held keys are to repeat: per second, after a delay in
    /// milliseconds.
    RepeatInfo {
        rate: i32,
        delay: i32,
    },
    /// A swipe or pinch for the surface under the pointer, in its pixels.
    Gesture(Gesture),
    /// A button of the pointer, for the surface under it.
    Button {
        code: u32,
        pressed: bool,
    },
    /// Scrolling, in 24.8 fixed point, and a wheel's turn in 120ths of a
    /// click or that fingers did it.
    Axis {
        horizontal: bool,
        value: i32,
        v120: i32,
        finger: bool,
    },
    /// The fingers stopped scrolling.
    AxisStop,
}
