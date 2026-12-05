//! xic on a virtual terminal of its own: `open` gets the display to run on,
//! and `probe` only looks, taking the session, finding the graphics cards,
//! monitors and input devices, taking each from logind and giving everything
//! back.

pub mod open;

use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::backend::dbus::system_socket;
use crate::backend::session::{Session, Whoami};
use crate::backend::udev;
use crate::devices::display::Card;
use crate::devices::input::Input;
use crate::session::Device;

/// Who this process is.
pub fn whoami(session: Option<String>) -> io::Result<Whoami> {
    // Its own directory in `/proc` is its user's.
    let uid = std::fs::metadata("/proc/self")?.uid();
    Ok(Whoami {
        uid,
        pid: std::process::id(),
        session,
    })
}

/// Opens our session on the system bus, at `address` if one is named.
pub fn session(address: Option<&str>, who: &Whoami) -> io::Result<Session> {
    Session::open(UnixStream::connect(system_socket(address))?, who)
}

/// Writes what there is and what of it can be taken. Without a session only
/// what there is, and then why there is none, as an error.
pub fn probe(out: &mut impl Write, sys: &Path, session: io::Result<Session>) -> io::Result<()> {
    let (cards, inputs) = (udev::cards(sys), udev::inputs(sys));
    let mut session = match session {
        Ok(session) => session,
        Err(error) => {
            found(out, &cards, &inputs, &mut |_| String::new())?;
            let why = format!("no session to take devices from: {error}");
            return Err(io::Error::other(why));
        }
    };
    let vt = session.vt();
    let seat = session.seat().unwrap_or("none").to_owned();
    let screen = if session.active() {
        "on screen"
    } else {
        "not on screen"
    };
    writeln!(
        out,
        "session {}: seat {seat}, vt {vt}, {screen}",
        session.path
    )?;
    found(out, &cards, &inputs, &mut |device| {
        match session.take_now(device) {
            // Closed again at once: dropping the session gives it back.
            Ok((_, false)) => ", taken".to_owned(),
            Ok((_, true)) => ", taken, paused".to_owned(),
            Err(error) => format!(", not taken: {error}"),
        }
    })
}

/// The cards with their connectors, then the input devices, each followed by
/// what `taken` says of it.
fn found(
    out: &mut impl Write,
    cards: &[Card],
    inputs: &[Input],
    taken: &mut dyn FnMut(Device) -> String,
) -> io::Result<()> {
    writeln!(out, "graphics cards: {}", cards.len())?;
    for card in cards {
        let boot = if card.boot { ", boot" } else { "" };
        let state = taken(card.device);
        writeln!(
            out,
            "  {} {} {}{boot}{state}",
            card.name, card.device, card.driver
        )?;
        for connector in &card.connectors {
            let shows = match connector.connected {
                true => format!("connected {}", connector.mode),
                false => "nothing connected".to_owned(),
            };
            writeln!(out, "    {}: {shows}", connector.name)?;
        }
    }
    writeln!(out, "input devices: {}", inputs.len())?;
    for input in inputs {
        // What types, points or switches is what we would read.
        let state = match input.what.is_nothing() {
            true => String::new(),
            false => taken(input.device),
        };
        writeln!(
            out,
            "  {} {} {} \"{}\"{state}",
            input.node, input.device, input.what, input.name
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn without_a_session_it_lists_what_there_is_and_says_why_nothing_is_taken() {
        let sys = Scratch::beside_the_tests("probe");
        let card = sys.join("class/drm/card0");
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("dev"), "226:0").unwrap();
        let mut said = Vec::new();
        let none = Err(io::Error::other("not on a terminal"));
        let error = probe(&mut said, &sys, none).unwrap_err();
        assert!(error.to_string().contains("not on a terminal"), "{error}");
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("graphics cards: 1\n  card0 226:0"), "{said}");
        assert!(said.contains("input devices: 0"), "{said}");
    }
}
