//! The edge to the system: backends feed events in and show frames, and know
//! nothing about protocols. Also the other system calls of the loop.

pub mod board;
#[allow(unsafe_code)]
pub mod child;
pub mod clip;
pub mod clock;
pub mod control;
pub mod copies;
#[allow(unsafe_code)]
pub mod cpu_time;
#[allow(unsafe_code)]
pub mod dbus;
pub mod desktop_entries;
pub mod drm;
pub mod drm_node;
#[allow(unsafe_code)]
pub mod fence;
pub mod gpu_choice;
pub mod gpu_heard;
pub mod headless;
#[allow(unsafe_code)]
pub mod helper;
#[allow(unsafe_code)]
pub mod inotify;
#[allow(unsafe_code)]
pub mod limits;
pub mod listener;
pub mod log_writer;
#[allow(unsafe_code)]
pub mod mapping;
pub mod nested;
pub mod pipewire;
#[allow(unsafe_code)]
pub mod poll;
pub mod portal;
#[allow(unsafe_code)]
pub mod priority;
pub mod random;
#[allow(unsafe_code)]
pub mod satellite;
pub mod screencast;
pub mod session;
#[allow(unsafe_code)]
pub mod shm;
pub mod shot;
#[allow(unsafe_code)]
pub mod signals;
pub mod spawn;
pub mod state_file;
#[allow(unsafe_code)]
pub mod syncobj;
#[allow(unsafe_code)]
pub mod trusted;
pub mod tty;
#[allow(unsafe_code)]
pub mod udev;
#[allow(unsafe_code)]
pub mod waiter;
#[allow(unsafe_code)]
pub mod wall;
#[allow(unsafe_code)]
pub mod x_display;
pub mod xcursor;
pub mod xkbcli;

use std::time::Duration;

use crate::input::touchpad::Gesture;
use crate::server::Motion;
use layout::Size;

/// Keeps what would let a program talk to the host out of its environment.
fn forget_host(command: &mut std::process::Command) {
    for variable in crate::config::HOST_VARIABLES {
        command.env_remove(variable);
    }
}

/// What a backend reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The monitor's size, when first known and when it changes.
    Resized(Size),
    /// The held modifiers, as an xkb mask.
    Modifiers(u32),
    /// Keys are no longer ours: nothing is held.
    FocusLost,
    /// How held keys repeat: times per second (0: not at all) after a delay.
    RepeatInfo {
        rate: u32,
        delay: Duration,
    },
    /// Where the pointer is on the monitor.
    Pointer {
        x: i32,
        y: i32,
    },
    PointerLeft,
    /// An evdev key code.
    Key {
        code: u32,
        pressed: bool,
    },
    Wheel {
        down: bool,
    },
    /// All of the keyboard's modifier state, for clients; comes with
    /// `Modifiers`.
    ModifierState {
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    },
    /// A pointer button, by its evdev code.
    Button {
        code: u32,
        pressed: bool,
    },
    /// How far the pointer moved, wherever that leaves it.
    Relative(Motion),
    /// Scrolling, in 24.8 fixed point surface units; `v120` is how far a
    /// wheel turned for it, in 120ths of a click, and 0 for what is no wheel.
    /// What `finger`s scroll ends with an `AxisStop`.
    Axis {
        horizontal: bool,
        value: i32,
        v120: i32,
        finger: bool,
    },
    /// The fingers that scrolled were lifted, or do something else now.
    AxisStop,
    /// When what the user did next happened, by the device's own word on
    /// `CLOCK_MONOTONIC`: it is heard of later. A `Relative` says so itself.
    At(Duration),
    /// A swipe or pinch of the touchpad.
    Gesture(Gesture),
    /// A flip was done at this time on `CLOCK_MONOTONIC`: what follows of it
    /// may be heard later than that.
    Flipped {
        at: Duration,
    },
    /// The last frame was shown and the next one is wanted.
    Frame,
    /// The GPU is drawing a frame that reads clients' dmabufs, and nothing
    /// carries its fence to them.
    Reading,
    /// That frame is drawn.
    Drawn,
    /// A picture of this number was made for the display, which will say when
    /// it showed it.
    Composed {
        picture: u32,
    },
    /// A picture of the locked screen was drawn.
    Covered,
    /// The monitor is another's now: what it showed is on it no longer.
    Darkened,
    /// It is switched off: it shows nothing at all.
    Dark,
    /// It showed that picture.
    Presented {
        picture: u32,
        /// On `CLOCK_MONOTONIC`.
        at: Duration,
        /// Nanoseconds to the next refresh; 0 if that varies.
        refresh: u32,
        /// The display's count of refreshes.
        sequence: u64,
        /// As `wp_presentation_feedback.kind`.
        flags: u32,
    },
    /// It never showed that picture.
    Discarded {
        picture: u32,
    },
    /// The window or the session is gone.
    Closed,
}

impl Event {
    /// Something the user did, which ends their being idle.
    pub fn from_the_user(&self) -> bool {
        matches!(
            self,
            Event::Key { .. }
                | Event::Pointer { .. }
                | Event::Button { .. }
                | Event::Wheel { .. }
                | Event::Axis { .. }
                | Event::Relative(_)
                | Event::Gesture(_)
        )
    }
}
