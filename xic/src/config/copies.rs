//! What keeps the copies, for the program of that name to show.

use super::{Keep, OURSELVES, Privileged, Way};

/// Started with the session: this same program.
pub const COPIES: Privileged = Privileged {
    name: "what keeps the copies",
    argv: &[OURSELVES, "copies"],
    enabled: true,
    keep: Keep::Running,
    way: Way::Handed,
};

/// The programs it answers, which are installed beside xic. What was copied
/// may be a password: no other program is told of it.
pub const COPIES_ASKERS: [&str; 2] = ["copies", "shots"];
/// More that it answers, by their whole paths with a colon between them, as for
/// trying a build before installing it.
pub const COPIES_VARIABLE: &str = "XIC_COPIES";

/// How many it keeps if the user does not want fewer (`copying`), and the
/// bytes of them all: the oldest go first. They are in memory alone and end
/// with the session.
pub const COPIES_MOST: u32 = 500;
pub const COPIES_BYTES: usize = 160 << 20;
/// The bytes of one; a larger one is not kept, and is pasted as ever.
pub const COPY_BYTES: usize = 48 << 20;
/// What password managers offer beside a password, so that it is not kept; xic
/// does beside what is copied in a program the user wants none kept of.
pub const SECRET_KIND: &str = "x-kde-passwordManagerHint";
