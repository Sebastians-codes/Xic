//! D-Bus on the wire, as much of it as a client of logind needs: values and
//! their signatures, messages, and the line protocol that logs a connection
//! in. Pure: bytes in, bytes out. Sockets and file descriptors are the
//! caller's; a descriptor value is its index among those sent with the
//! message.

#![forbid(unsafe_code)]

pub mod auth;
pub mod message;
pub mod read;
pub mod signature;
pub mod write;

pub use message::{Kind, Message};
pub use read::Reader;
pub use write::Writer;

/// The longest message taken or made: far more than logind says.
pub const MOST_MESSAGE: usize = 1 << 20;
/// How deeply containers may nest.
pub const MOST_DEPTH: usize = 32;

/// Bytes that are no valid D-Bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "malformed D-Bus: {}", self.0)
    }
}

impl std::error::Error for Malformed {}
