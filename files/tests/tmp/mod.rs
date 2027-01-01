//! Where the tests work: cargo's folder for that, by its real path. The one cargo gives may have a
//! `..` in it, which no job takes.

use std::path::PathBuf;

pub fn folder() -> PathBuf {
    std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()
}
