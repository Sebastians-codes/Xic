//! The Wayland protocol on a socket: the code generated from `protocols/` and
//! the message format it reads and writes. It knows nothing about what any
//! request means.
#![deny(unsafe_code)]

pub mod codec;
pub mod conn;
pub mod desc;
pub mod ids;
pub mod trace;

/// One module per interface, and `Iface` over all of them.
#[allow(clippy::too_many_arguments)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/protocols.rs"));
}
