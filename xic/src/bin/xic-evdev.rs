//! `xic-evdev event2 event5 ...`: records what input devices say, as a
//! stream (`src/input/stream.rs`) that the golden tests of
//! `src/input/devices.rs` read: the devices as sysfs classes them, then their
//! events, until interrupted. Reading `/dev/input` needs root or the `input`
//! group; nothing is grabbed, so the session goes on getting the events too.
#![deny(unsafe_code)]

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::process::ExitCode;

use xic::backend::poll::PollSet;
use xic::backend::udev;
use xic::input::evdev::Evdev;
use xic::input::stream::write_event;
use xic::log::{self, Level};
use xic::session::Device;

fn record(nodes: &[String]) -> io::Result<()> {
    let found = udev::inputs(Path::new("/sys"));
    let mut devices: Vec<(Device, Evdev)> = Vec::new();
    let mut out = io::stdout().lock();
    for node in nodes {
        let Some(input) = found.iter().find(|i| &i.node == node) else {
            return Err(io::Error::other(format!("no input device {node}")));
        };
        let file = File::open(format!("/dev/input/{node}"))?;
        let evdev = Evdev::new(OwnedFd::from(file))?;
        let kind = match input.what {
            w if w.touchpad => "touchpad",
            w if w.pointer => "pointer",
            _ => "keyboard",
        };
        let geometry = evdev.geometry().filter(|_| input.what.touchpad);
        let numbers = geometry.map_or(String::new(), |g| {
            let [x0, y0, x1, y1, rx, ry] = [
                g.min[0],
                g.min[1],
                g.max[0],
                g.max[1],
                g.resolution[0],
                g.resolution[1],
            ];
            format!(" {x0} {y0} {x1} {y1} {rx} {ry}")
        });
        writeln!(out, "# {}", input.name)?;
        writeln!(out, "device {} {kind}{numbers}", input.device)?;
        devices.push((input.device, evdev));
    }
    out.flush()?;
    let (mut polled, mut raw, mut text) = (PollSet::default(), Vec::new(), String::new());
    loop {
        polled.clear();
        for (_, evdev) in &devices {
            polled.watch(evdev.as_fd(), false);
        }
        polled.wait(None)?;
        for (device, evdev) in &mut devices {
            raw.clear();
            evdev.read(&mut raw)?;
            text.clear();
            raw.iter().for_each(|r| write_event(&mut text, *device, r));
            out.write_all(text.as_bytes())?;
        }
        out.flush()?;
    }
}

fn main() -> ExitCode {
    log::init();
    let nodes: Vec<String> = std::env::args().skip(1).collect();
    if nodes.is_empty() {
        xic::log!(
            Level::Error,
            "usage: xic-evdev event2 event5 ... (see xic --backend tty --probe)"
        );
        return ExitCode::from(2);
    }
    match record(&nodes) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
