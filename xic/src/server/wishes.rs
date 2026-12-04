//! What passes between the clients' windows and whatever arranges them:
//! wishes go out of the server, orders come in.

use crate::shell::XdgId;

use super::ClientId;

/// A client's toplevel window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRef {
    pub client: ClientId,
    pub xdg: XdgId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Mapped { window: WindowRef, fullscreen: bool },
    Unmapped(WindowRef),
    Fullscreen { window: WindowRef, on: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Configure {
        window: WindowRef,
        size: (i32, i32),
        fullscreen: bool,
    },
    /// Keyboard focus is now here, or on no client window.
    Focus(Option<WindowRef>),
    Visible {
        window: WindowRef,
        visible: bool,
    },
    Close(WindowRef),
}
