//! The session's input devices while xic runs on hardware: asked of logind
//! when found, read once it gives them, let go when it pauses them or they
//! are unplugged. What their events mean is `input::devices`; asking logind
//! is `hardware.rs`.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use std::time::Duration;

use layout::{Point, Rect};

use crate::backend::Event;
use crate::devices::input::{Input, What};
use crate::input::codes::Raw;
use crate::input::devices::Inputs;
use crate::input::evdev::{Evdev, Lights};
use crate::input::keyboard::Modifiers;
use crate::input::layouts::Caps;
use crate::log::Level;
use crate::session::Device;

#[derive(Debug, Default)]
pub struct Devices {
    inputs: Inputs,
    /// Asked of logind, or ours: what each is.
    wanted: Vec<(Device, What)>,
    /// Those being read; a paused one is not.
    reading: Vec<(Device, Evdev)>,
    /// What the keyboards' lights were last told.
    lights: Lights,
    /// Reused for each read.
    raw: Vec<Raw>,
    /// Of the reports read since last taken, for the latency trace: how
    /// many, and the kernel's times of the first and the last.
    stamps: Option<(u32, Duration, Duration)>,
}

/// Whether xic reads a device: keyboards, mice and touchpads.
fn used(what: What) -> bool {
    what.keyboard || what.pointer || what.touchpad
}

impl Devices {
    /// What clients are told before any key: how keys repeat, and the
    /// modifiers.
    pub fn start(&self, out: &mut Vec<Event>) {
        self.inputs.start(out);
    }

    /// Whether the device is one of ours, asked for or taken.
    pub fn wants(&self, device: Device) -> bool {
        self.wanted.iter().any(|w| w.0 == device)
    }

    /// A device was found; whether to ask logind for it.
    pub fn found(&mut self, input: &Input) -> bool {
        if !used(input.what) || self.wanted.iter().any(|w| w.0 == input.device) {
            return false;
        }
        crate::log!(Level::Info, "input: {} is a {}", input.name, input.what);
        self.wanted.push((input.device, input.what));
        true
    }

    /// logind gave a device asked for, or gave it back after a pause: read
    /// it from now on unless `paused`.
    pub fn taken(&mut self, device: Device, descriptor: OwnedFd, paused: bool) {
        let Some(&(_, what)) = self.wanted.iter().find(|w| w.0 == device) else {
            return;
        };
        self.reading.retain(|r| r.0 != device);
        if paused {
            return;
        }
        let evdev = match Evdev::new(descriptor) {
            Ok(evdev) => evdev,
            Err(error) => return crate::log!(Level::Warn, "input {device}: {error}"),
        };
        let geometry = what.touchpad.then(|| evdev.geometry()).flatten();
        self.inputs.add(device, what, geometry);
        self.reading.push((device, evdev));
        // Whatever they showed before: the console, or nothing yet.
        self.light(Some(device));
    }

    /// Has the lights of one keyboard, or of all where they are to show
    /// something else now, say what is locked.
    fn light(&mut self, only: Option<Device>) {
        let lights = self.inputs.lights();
        if only.is_none() && lights == self.lights {
            return;
        }
        self.lights = lights;
        for (device, evdev) in &self.reading {
            let of = self.wanted.iter().find(|w| w.0 == *device);
            let keyboard = of.is_some_and(|w| w.1.keyboard);
            if keyboard
                && only.is_none_or(|o| o == *device)
                && let Err(error) = evdev.light(lights)
            {
                crate::log!(Level::Info, "input {device}: no lights: {error}");
            }
        }
    }

    /// The device is paused: what it held is let go, and it is not read
    /// until given back. Whether it was ours.
    pub fn stop(&mut self, device: Device, out: &mut Vec<Event>) -> bool {
        let ours = self.wanted.iter().any(|w| w.0 == device);
        self.reading.retain(|r| r.0 != device);
        self.inputs.remove(device, out);
        ours
    }

    /// The device is gone for good.
    pub fn gone(&mut self, device: Device, out: &mut Vec<Event>) {
        self.stop(device, out);
        self.wanted.retain(|w| w.0 != device);
    }

    /// The session left the screen, or came back: nothing stays held.
    pub fn active(&mut self, on: bool, out: &mut Vec<Event>) {
        if !on {
            self.inputs.release_all(out);
            self.light(None);
        }
    }

    /// Where the monitors lie and the pointer is, as the desktop has them.
    pub fn follow(&mut self, areas: impl Iterator<Item = Rect>, pointer: Option<Point>) {
        self.inputs.set_areas(areas);
        if let Some(at) = pointer {
            self.inputs.put(at);
        }
    }

    pub fn next_group(&mut self, out: &mut Vec<Event>) {
        self.inputs.next_group(out);
    }

    /// The layout in use, by its place in the keymap.
    pub fn group(&self) -> u32 {
        self.inputs.group()
    }

    /// Another keymap is in use, in its layout `group`, and Caps Lock is this.
    pub fn use_keys(&mut self, keys: Modifiers, group: u32, caps: Caps, out: &mut Vec<Event>) {
        self.inputs.use_keys(keys, group, caps, out);
        self.light(None);
    }

    /// Reads the devices with something to `say`, asked by their place among
    /// the descriptors, and appends what that meant.
    pub fn read(&mut self, out: &mut Vec<Event>, say: impl Fn(usize) -> bool) {
        let (mut at, mut gone) = (0, 0);
        while at < self.reading.len() {
            if !say(at + gone) {
                at += 1;
                continue;
            }
            let (device, evdev) = &mut self.reading[at];
            let device = *device;
            self.raw.clear();
            let alive = evdev.read(&mut self.raw).unwrap_or_else(|error| {
                crate::log!(Level::Warn, "input {device}: {error}");
                false
            });
            for raw in &self.raw {
                self.inputs.feed(device, raw, out);
            }
            if self.inputs.unsure(device) {
                // One that will not say is taken to hold nothing.
                let held = evdev.held().unwrap_or_default();
                let now = self.raw.last().map_or(Duration::ZERO, |raw| raw.time);
                self.inputs.recover(device, &held, now, out);
            }
            if crate::latency::on() {
                stamp(&mut self.stamps, &self.raw);
            } else {
                // One a trace left as it ended is not the next one's.
                self.stamps = None;
            }
            if alive {
                at += 1;
            } else {
                // Unplugged or revoked: logind or udev says which.
                self.reading.remove(at);
                gone += 1;
                self.inputs.remove(device, out);
            }
        }
        self.light(None);
    }

    /// What `stamps` holds, emptied.
    pub fn take_stamps(&mut self) -> Option<(u32, Duration, Duration)> {
        self.stamps.take()
    }

    /// The descriptors to watch.
    pub fn descriptors(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.reading.iter().map(|r| r.1.as_fd())
    }
}

/// Counts the reports among `raw` into `stamps`, keeping the first time and
/// the last.
fn stamp(stamps: &mut Option<(u32, Duration, Duration)>, raw: &[Raw]) {
    for report in raw.iter().filter(|r| r.is_report()) {
        let (count, first) = stamps.map_or((0, report.time), |(n, first, _)| (n, first));
        *stamps = Some((count.saturating_add(1), first, report.time));
    }
}

#[cfg(test)]
mod tests;
