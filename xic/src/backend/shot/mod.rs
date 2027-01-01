//! `xic shot`: the program xic starts for each screenshot, with the pixels as
//! its input and a trusted connection. It puts the picture on the clipboard
//! (`clipboard`), encodes it (the crate `png`), saves it (`file`), tells the user
//! and stays only until something else is copied. What is in the picture was
//! settled before, in xic.

mod clipboard;
mod cut;
mod file;

pub use cut::Cut;

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::child::Child;
use super::cpu_time::{local, monotonic};
use super::trusted;
use crate::config::SHOT_TELLER;
use crate::log::Level;
use clipboard::Clipboard;

/// What tells the user.
const NOTIFIER: &str = "notify-send";

/// Tells the user of the picture at `path`, or that there is none and `why`.
fn notify(copied: bool, saved: Result<&Path, &io::Error>) -> io::Result<Child> {
    let mut command = match saved {
        Ok(path) => {
            let title = if copied {
                "Screenshot copied"
            } else {
                "Screenshot"
            };
            let [program, arguments @ ..] = SHOT_TELLER else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            let mut command = Command::new(program);
            command.args(arguments).arg(path).arg(title);
            command
        }
        Err(why) => {
            let title = if copied {
                "Screenshot copied, but not saved"
            } else {
                "Screenshot failed"
            };
            let mut command = Command::new(NOTIFIER);
            command.arg(title).arg(why.to_string());
            command
        }
    };
    command.env_remove(trusted::SOCKET_VARIABLE);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    Child::spawn(command)
}

/// Saves and offers the part of the picture on standard input that `cut` says.
pub fn run(cut: &Cut) -> io::Result<()> {
    let started = monotonic();
    let took = || monotonic().saturating_sub(started);
    let pixels = {
        let input = io::stdin().as_fd().try_clone_to_owned()?;
        cut.read(&File::from(input))?
    };
    // The whole picture stays in memory for as long as anyone has it open.
    trusted::let_go_of_input()?;
    // Offered before there is anything to paste: who asks meanwhile waits.
    let offered = trusted::given().and_then(Clipboard::offer);
    crate::log!(Level::Debug, "screenshot: offered after {:?}", took());
    let encoded = png::encode(&pixels, cut.part.size.w as usize, cut.clear);
    let encoded = encoded.ok_or(io::ErrorKind::InvalidInput)?;
    drop(pixels);
    crate::log!(Level::Debug, "screenshot: encoded after {:?}", took());
    let saved = file::folder().and_then(|to| file::save(&to, local(), &encoded));
    let failed = offered.as_ref().err();
    failed.inspect(|e| crate::log!(Level::Warn, "a screenshot is not on the clipboard: {e}"));
    let failed = saved.as_ref().err();
    failed.inspect(|e| crate::log!(Level::Warn, "a screenshot is not saved: {e}"));
    let told = notify(offered.is_ok(), saved.as_deref());
    // Without the program nobody is told, as before there was one.
    let told = told.inspect_err(|e| crate::log!(Level::Info, "{NOTIFIER}: {e}"));
    let mut told = told.ok();
    match offered {
        Ok(clipboard) => clipboard.serve(encoded)?,
        Err(error) if saved.is_err() => return Err(error),
        Err(_) => {}
    }
    // Ended with us, it might not have told yet. What waits for its button goes
    // on without us.
    if let Some(child) = &mut told {
        let mut set = super::poll::PollSet::default();
        set.watch(child.as_fd(), false);
        set.wait(Some(LONGEST_TELLING))?;
    }
    Ok(())
}

const LONGEST_TELLING: Duration = Duration::from_secs(5);
