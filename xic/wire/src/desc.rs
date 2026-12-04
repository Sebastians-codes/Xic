//! What each message looks like: the type of the generated `REQUESTS` and
//! `EVENTS` tables. For tools that read messages without knowing them
//! (tracing); dispatch uses the generated `parse`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Uint,
    Fixed,
    String,
    Object,
    NewId,
    AnyNewId,
    Array,
    Fd,
}

/// One message's name and arguments; its index in the table is its opcode.
#[derive(Debug, PartialEq, Eq)]
pub struct Signature {
    pub name: &'static str,
    /// The first interface version that has the message.
    pub since: u32,
    pub args: &'static [Kind],
}
