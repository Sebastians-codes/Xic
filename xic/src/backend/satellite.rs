//! The process X11 programs go through, `xwayland-satellite`: running it as
//! our child on a display xic holds, whose sockets it is handed, and a
//! descriptor that tells the loop when it has ended.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use super::child::Child;
use super::trusted::keep;
use super::x_display::XDisplay;

pub struct Satellite {
    child: Child,
}

/// Names `display`'s sockets to the program `command` starts, and lets them
/// through to it. It makes no lock or socket of its own then.
fn hand_over(command: &mut Command, display: &XDisplay) {
    let sockets: [RawFd; 2] = display.sockets.each_ref().map(|s| s.as_raw_fd());
    for socket in sockets {
        command.arg("-listenfd").arg(socket.to_string());
    }
    // SAFETY: between fork and exec only `fcntl` runs, which is safe there.
    unsafe { command.pre_exec(move || sockets.into_iter().try_for_each(keep)) };
}

impl Satellite {
    /// Runs `program :display` with what `prepare` adds to its environment.
    /// Handed sockets, the satellite says what goes wrong in the system log;
    /// what it says otherwise comes out with ours.
    pub fn start(
        program: &str,
        display: &XDisplay,
        prepare: impl FnOnce(&mut Command),
    ) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(format!(":{}", display.number))
            .env_remove("DISPLAY");
        command.stdin(Stdio::null()).stdout(Stdio::null());
        prepare(&mut command);
        hand_over(&mut command, display);
        Ok(Satellite {
            child: Child::spawn(command)?,
        })
    }

    pub fn process(&self) -> u32 {
        self.child.id()
    }

    /// How it ended, once its descriptor says it has.
    pub fn reap(self) -> String {
        match self.child.reap() {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        }
    }
}

impl AsFd for Satellite {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.child.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_program_started_gets_both_sockets_and_is_told_their_numbers() {
        let root = Scratch::beside_the_tests("x-handed");
        let display = XDisplay::claim(&root).unwrap();
        let said = root.join("said");
        let mut command = Command::new("sh");
        let script = "echo \"$0 $*\"; for fd; do readlink /proc/self/fd/$fd; done; true";
        command.args(["-c", script, "-"]);
        command.stdout(fs::File::create(&said).unwrap());
        hand_over(&mut command, &display);
        assert!(Child::spawn(command).unwrap().reap().unwrap().success());
        let said = fs::read_to_string(said).unwrap();
        let [one, two] = display.sockets.each_ref().map(|s| s.as_raw_fd());
        let mut lines = said.lines();
        let told = format!("- -listenfd {one} -listenfd {two}");
        assert_eq!(lines.next(), Some(told.as_str()));
        let sockets = lines.filter(|l| l.starts_with("socket:")).count();
        assert_eq!(sockets, 2, "{said}");
    }
}
