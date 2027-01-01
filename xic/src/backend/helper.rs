//! xic's own helpers: this same binary run again to do one thing (the portal,
//! saving a screenshot, a clip). They are started by a path that means
//! whatever binary runs, not the one installed since, and the kernel names a
//! process after that path: without more each would be listed as `exe`.

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::process::Command;

use crate::config::{HELPERS, OURSELVES};

/// What the helper whose first argument this is is called.
fn name(does: &str) -> Option<&'static str> {
    let found = HELPERS.iter().find(|(word, _)| *word == does);
    found.map(|(_, name)| *name)
}

/// The command that runs `program`; one of ours is listed by its name.
pub fn command(program: &str, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(arguments);
    let does = arguments.first().filter(|_| program == OURSELVES);
    if let Some(name) = does.and_then(|does| name(does)) {
        command.arg0(name);
    }
    command
}

/// Gives this process the name of the helper it is, if it is one, and with it
/// each thread it makes from now on.
pub fn take_name(does: Option<&OsStr>) {
    let Some(name) = does.and_then(OsStr::to_str).and_then(name) else {
        return;
    };
    let mut ended = [0_u8; LONGEST + 1];
    ended[..name.len()].copy_from_slice(name.as_bytes());
    // SAFETY: reads up to the first zero, which is within `ended`. It fails
    // for nothing else, and a helper without its name works as well.
    unsafe { libc::prctl(libc::PR_SET_NAME, ended.as_ptr()) };
}

/// The kernel keeps no more of a name, in bytes.
const LONGEST: usize = 15;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_each_helper_by_a_name_the_kernel_keeps_whole() {
        for (does, called) in HELPERS {
            let shown = format!("{:?}", command(OURSELVES, &[does, "keep"]));
            assert!(
                shown.contains(&format!("{called:?} {does:?} \"keep\"")),
                "{shown}"
            );
            assert!(
                called.starts_with("xic-") && called.len() <= LONGEST,
                "{called}"
            );
        }
    }

    #[test]
    fn rejects_a_name_for_any_other_program() {
        for (program, argument) in [("/usr/bin/grim", "shot"), (OURSELVES, "dump")] {
            let shown = format!("{:?}", command(program, &[argument]));
            assert_eq!(shown, format!("{program:?} {argument:?}"));
        }
    }
}
