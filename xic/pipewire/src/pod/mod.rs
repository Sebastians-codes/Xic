//! PipeWire's values ("PODs"): a size, a type and a body, padded to eight
//! bytes, in the machine's byte order. Owns reading and writing them; what a
//! message or a parameter means is not known here.

mod read;
mod write;

pub use read::{Object, Reader, Value};
pub use write::Writer;

/// The type each value names in its head.
pub mod kind {
    pub const NONE: u32 = 1;
    pub const BOOL: u32 = 2;
    pub const ID: u32 = 3;
    pub const INT: u32 = 4;
    pub const LONG: u32 = 5;
    pub const FLOAT: u32 = 6;
    pub const STRING: u32 = 8;
    pub const RECTANGLE: u32 = 10;
    pub const FRACTION: u32 = 11;
    pub const STRUCT: u32 = 14;
    pub const OBJECT: u32 = 15;
    pub const FD: u32 = 18;
    pub const CHOICE: u32 = 19;
}

/// How the values of a choice are meant.
pub mod choice {
    pub const NONE: u32 = 0;
    /// The default, then the least and the most.
    pub const RANGE: u32 = 1;
    /// The default, then each that may be had.
    pub const ENUM: u32 = 3;
    /// The default, then bits that may be set.
    pub const FLAGS: u32 = 4;
}

/// Bytes a body of `size` takes with its padding.
fn padded(size: usize) -> usize {
    size.next_multiple_of(8)
}

#[cfg(test)]
mod tests;
