//! Why a client has to go.

use wire::conn::{ReadError, SendError};
use wire::proto::wl_display::error as code;

use super::objects::{DISPLAY, NewIdError};

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    /// The client broke the protocol: it is told with `wl_display.error`.
    Protocol {
        object: u32,
        code: u32,
        message: &'static str,
    },
    /// The connection is no use any more; there is nothing to tell.
    Lost(&'static str),
    /// Nothing is wrong: a commit that waits has to take effect before the
    /// request can be answered, which is then read again.
    Later,
}

impl Fault {
    /// An error of `object`'s own interface, with a code from its enum.
    pub fn protocol(object: u32, code: u32, message: &'static str) -> Self {
        Fault::Protocol {
            object,
            code,
            message,
        }
    }

    pub fn invalid_object(object: u32, message: &'static str) -> Self {
        Self::protocol(object, code::INVALID_OBJECT, message)
    }

    pub fn invalid_method(object: u32, message: &'static str) -> Self {
        Self::protocol(object, code::INVALID_METHOD, message)
    }

    /// The server cannot do what was asked.
    pub fn implementation(object: u32, message: &'static str) -> Self {
        Self::protocol(object, code::IMPLEMENTATION, message)
    }

    pub fn new_id(error: NewIdError) -> Self {
        match error {
            NewIdError::Invalid => Self::invalid_object(DISPLAY, "invalid new id"),
            NewIdError::TooMany => Self::protocol(DISPLAY, code::NO_MEMORY, "too many objects"),
        }
    }
}

impl From<ReadError> for Fault {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::BadSize(_) => Self::invalid_method(DISPLAY, "impossible message size"),
            ReadError::TooManyFds => Self::invalid_method(DISPLAY, "too many file descriptors"),
            ReadError::Io(_) => Fault::Lost("reading failed"),
            ReadError::NoRoom => Fault::Lost("more input than fits"),
        }
    }
}

impl From<SendError> for Fault {
    fn from(error: SendError) -> Self {
        match error {
            SendError::Message(_) => Self::implementation(DISPLAY, "unencodable event"),
            SendError::Overflow => Fault::Lost("it stopped reading"),
            SendError::Io(_) => Fault::Lost("writing failed"),
        }
    }
}
