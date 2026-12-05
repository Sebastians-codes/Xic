//! A directory of a test's own: no other test, process or run is given the
//! same one, and it goes when the test lets go of it. The integration tests
//! include this file too.

use std::fs;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    /// A new, empty directory under `parent`. Keep `name` short: sockets go
    /// in these, and their paths have about a hundred bytes.
    pub fn under(parent: &Path, name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        fs::create_dir_all(parent).unwrap();
        let parent = parent.canonicalize().unwrap();
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("{name}-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                // Left by an earlier run that had our process id.
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{}: {error}", dir.display()),
            }
        }
    }

    /// For the tests inside the library, which are told of no temporary
    /// directory: beside the test binary.
    #[allow(dead_code)] // the integration tests have a place of their own
    pub fn beside_the_tests(name: &str) -> Self {
        let exe = std::env::current_exe().unwrap();
        Self::under(exe.parent().unwrap(), name)
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Nothing to do about a failure while a test ends.
        let _ = fs::remove_dir_all(&self.0);
    }
}
