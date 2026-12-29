//! PipeWire's native protocol, as much of it as a program that offers a
//! video stream, listens to others' sound or sets what an output does to it
//! needs. Pure: bytes in, bytes out. Sockets, shared memory and
//! file descriptors are the caller's; a descriptor value is its index among
//! those sent with the message.

#![forbid(unsafe_code)]

pub mod capture;
pub mod event;
pub mod graph;
pub mod message;
pub mod outputs;
pub mod parameter;
pub mod pod;
pub mod pool;
pub mod record;
pub mod registry;
pub mod request;
pub mod sound;
pub mod stream;
pub mod turn;
pub mod words;

/// Bytes that are no valid PipeWire message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "malformed PipeWire message: {}", self.0)
    }
}

impl std::error::Error for Malformed {}
