//! All settings, as Rust: change and recompile. Features are switched by the
//! `const` bools here.

/// The `wl_fixes` global.
pub const FIXES: bool = true;

/// Executables trusted with privileged globals, as `/proc/<pid>/exe` names
/// them. Empty until xiq runs on xic.
pub const TRUSTED_EXECUTABLES: &[&str] = &[];

/// The most unsent bytes a client may let pile up before it is disconnected.
pub const OUTGOING_CAP: usize = 256 * 1024;
