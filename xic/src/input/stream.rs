//! A recorded run of evdev events in text, for tests and for recording real
//! devices: the devices first, then one event a line.
//!
//! ```text
//! device 13:66 keyboard
//! device 13:75 touchpad 0 0 4000 2500 40 40
//! 13:66 1.000000 EV_KEY 42 1
//! 13:66 1.000000 EV_SYN 0 0
//! next-group
//! ```
//! A touchpad names its range and resolution; `next-group` stands for the
//! layout bind. Pure.

use std::fmt::Write;
use std::time::Duration;

use super::codes::*;
use super::touchpad::Geometry;
use crate::devices::input::What;
use crate::session::Device;

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Device(Device, What, Option<Geometry>),
    Event(Device, Raw),
    NextGroup,
}

const TYPES: [(u16, &str); 4] = [
    (EV_SYN, "EV_SYN"),
    (EV_KEY, "EV_KEY"),
    (EV_REL, "EV_REL"),
    (EV_ABS, "EV_ABS"),
];

fn device(text: &str) -> Option<Device> {
    let (major, minor) = text.split_once(':')?;
    Some(Device {
        major: major.parse().ok()?,
        minor: minor.parse().ok()?,
    })
}

fn what(text: &str) -> Option<What> {
    let mut what = What::default();
    match text {
        "keyboard" => what.keyboard = true,
        "pointer" => what.pointer = true,
        "touchpad" => what.touchpad = true,
        _ => return None,
    }
    Some(what)
}

fn time(text: &str) -> Option<Duration> {
    let (seconds, micros) = text.split_once('.')?;
    let micros: u64 = micros.parse().ok()?;
    Some(Duration::from_secs(seconds.parse().ok()?) + Duration::from_micros(micros))
}

/// One line; `None` for a blank one, a comment, or one it cannot read.
pub fn parse_line(line: &str) -> Option<Line> {
    let line = line.split('#').next()?.trim();
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["next-group"] => Some(Line::NextGroup),
        ["device", at, kind, numbers @ ..] => {
            let n: Vec<i32> = numbers
                .iter()
                .map(|w| w.parse().ok())
                .collect::<Option<_>>()?;
            let geometry = match n.as_slice() {
                [x0, y0, x1, y1, rx, ry] => Some(Geometry {
                    min: [*x0, *y0],
                    max: [*x1, *y1],
                    resolution: [*rx, *ry],
                }),
                _ => None,
            };
            Some(Line::Device(device(at)?, what(kind)?, geometry))
        }
        [at, when, kind, code, value] => {
            let kind = TYPES.iter().find(|t| t.1 == *kind)?.0;
            let raw = Raw {
                time: time(when)?,
                kind,
                code: code.parse().ok()?,
                value: value.parse().ok()?,
            };
            Some(Line::Event(device(at)?, raw))
        }
        _ => None,
    }
}

/// An event as a line of a stream.
pub fn write_event(into: &mut String, device: Device, raw: &Raw) {
    let kind = TYPES.iter().find(|t| t.0 == raw.kind);
    let kind = kind.map_or("EV_OTHER", |t| t.1);
    let (seconds, micros) = (raw.time.as_secs(), raw.time.subsec_micros());
    // Writing to a String cannot fail.
    let _ = writeln!(
        into,
        "{device} {seconds}.{micros:06} {kind} {} {}",
        raw.code, raw.value
    );
}

#[cfg(test)]
mod tests;
