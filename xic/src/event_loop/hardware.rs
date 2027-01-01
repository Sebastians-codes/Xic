//! The session and the device messages, while xic runs on hardware: what
//! logind asks is done and answered, and what udevd says is taken in. The
//! display is the tty backend's; keyboards, mice and touchpads are asked
//! for, read and let go here, through `devices.rs`.

use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::devices::Devices;
use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::drm::looks::Why;
use crate::backend::session::{News, Session};
use crate::backend::udev::{self, Monitor};
use crate::backend::{Event, shm};
use crate::devices::input::Input as Found;
use crate::devices::uevent::{Action, Uevent};
use crate::input::bindings;
use crate::input::keyboard::Modifiers;
use crate::input::keymap;
use crate::input::layouts::Caps;
use crate::log::Level;
use crate::session::Device;

#[derive(Debug, Default)]
pub struct Hardware {
    pub session: Option<Session>,
    pub monitor: Option<Monitor>,
    /// The input devices, once [`EventLoop::start_input`] began reading
    /// them; and where sysfs is, to find new ones.
    devices: Option<Devices>,
    sys: PathBuf,
    /// Reused.
    news: Vec<News>,
    events: Vec<Event>,
    asks: Vec<bindings::Session>,
    /// udev said a card's connectors changed, since last looked.
    displays: bool,
}

impl Hardware {
    pub fn new(session: Option<Session>, monitor: Option<Monitor>) -> Self {
        Hardware {
            session,
            monitor,
            ..Hardware::default()
        }
    }

    /// Asks logind for the device, if it is an input device to read.
    fn want(&mut self, input: &Found) {
        let (Some(devices), Some(session)) = (&mut self.devices, &mut self.session) else {
            return;
        };
        if devices.found(input)
            && let Err(error) = session.take(input.device)
        {
            crate::log!(Level::Warn, "input {}: {error}", input.device);
        }
    }

    /// News of one of the input devices, or of the session for them; given
    /// back if it is of no input device. A stop is answered by the caller.
    fn tell_devices(&mut self, news: News) -> Option<News> {
        let Some(devices) = &mut self.devices else {
            return Some(news);
        };
        let out = &mut self.events;
        match news {
            News::Taken {
                device,
                descriptor,
                paused,
            } if devices.wants(device) => devices.taken(device, descriptor, paused),
            News::Use(device, descriptor) if devices.wants(device) => {
                devices.taken(device, descriptor, false);
            }
            News::Stop(device, waited) if devices.wants(device) => {
                devices.stop(device, out);
                if waited {
                    self.stopped(device);
                }
            }
            News::Forget(device) | News::Released(device) if devices.wants(device) => {
                devices.gone(device, out);
            }
            News::Active(on) => {
                devices.active(on, out);
                return Some(news);
            }
            news => return Some(news),
        }
        None
    }

    /// What logind has said since the last call.
    fn hear(&mut self) -> Vec<News> {
        let Some(session) = &mut self.session else {
            return Vec::new();
        };
        let heard = session.flush().and_then(|()| session.hear(&mut self.news));
        self.session_result(heard);
        std::mem::take(&mut self.news)
    }

    /// Tells logind we stopped using a device.
    fn stopped(&mut self, device: Device) {
        let told = self.session.as_mut().map(|s| s.stopped(device));
        self.session_result(told.unwrap_or(Ok(())));
    }

    fn session_result(&mut self, result: std::io::Result<()>) {
        if let Err(error) = result {
            crate::log!(Level::Error, "the session is lost: {error}");
            self.session = None;
        }
    }

    fn devices(&mut self) {
        loop {
            let Some(monitor) = &self.monitor else {
                return;
            };
            match monitor.next() {
                Ok(Some(event)) => {
                    crate::log!(Level::Debug, "udev: {event:?}");
                    self.displays |= event.subsystem == "drm" && event.hotplug;
                    self.input_plugged(&event);
                }
                Ok(None) => return,
                Err(error) => {
                    crate::log!(Level::Warn, "no more device messages: {error}");
                    self.monitor = None;
                    return;
                }
            }
        }
    }

    /// An input device came or went.
    fn input_plugged(&mut self, event: &Uevent) {
        let Some(node) = event.node.strip_prefix("input/") else {
            return;
        };
        match (event.action, event.device) {
            (Action::Add, _) => {
                let found = udev::inputs(&self.sys).into_iter().find(|i| i.node == node);
                if let Some(input) = found {
                    self.want(&input);
                }
            }
            (Action::Remove, Some(device)) => {
                if let Some(devices) = &mut self.devices {
                    devices.gone(device, &mut self.events);
                }
            }
            _ => {}
        }
    }
}

impl EventLoop {
    /// Runs the session and the device messages with the loop from now on.
    pub fn use_hardware(&mut self, hardware: Hardware) {
        self.hardware = Some(Box::new(hardware));
    }

    fn hear_hardware(&mut self) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let mut news = hardware.hear();
        if !news.is_empty() {
            self.rest.disturb();
            self.rest.closed();
        }
        for news in news.drain(..) {
            let level = match news {
                News::Refused(..) => Level::Warn,
                _ => Level::Info,
            };
            crate::log!(level, "logind: {news:?}");
            let left = match &mut self.hardware {
                Some(hardware) => hardware.tell_devices(news),
                None => Some(news),
            };
            if let Some(news) = left {
                self.obey(news);
            }
        }
        if let Some(hardware) = &mut self.hardware {
            // Emptied, to be filled again.
            hardware.news = news;
            hardware.devices();
        }
        let hardware = self.hardware.as_mut();
        if hardware.is_some_and(|h| std::mem::take(&mut h.displays)) {
            self.rest.disturb();
            self.rest.closed();
            self.displays_changed(Why::Message);
        }
    }

    /// Does what logind asks of the display, and only then says so.
    fn obey(&mut self, news: News) {
        match news {
            News::Stop(device, waited) => {
                self.display_lost(device);
                if let Some(hardware) = self.hardware.as_mut().filter(|_| waited) {
                    hardware.stopped(device);
                }
            }
            News::Use(device, descriptor) => self.display_regained(device, descriptor),
            News::Forget(_) | News::Active(_) => {}
            // Nothing is taken or given back while the loop runs.
            News::Taken { .. } | News::Released(_) | News::Refused(..) => {}
        }
    }
}

impl EventLoop {
    /// Reads the session's keyboards, mice and touchpads from now on, those
    /// under `sys` and those plugged in later, and gives clients the keymap.
    pub fn start_input(&mut self, sys: &Path) -> io::Result<()> {
        self.give_keymap(keymap::KEYMAP)?;
        let Some(hardware) = &mut self.hardware else {
            return Err(io::Error::other("no session to take input devices from"));
        };
        let devices = Devices::default();
        devices.start(&mut hardware.events);
        (hardware.devices, hardware.sys) = (Some(devices), sys.to_owned());
        for input in udev::inputs(sys) {
            hardware.want(&input);
        }
        self.pass_input(Ready::All);
        Ok(())
    }

    /// Clients have this keymap from now on.
    fn give_keymap(&mut self, text: &str) -> io::Result<()> {
        let file = keymap::file(text);
        let size = u32::try_from(file.len()).map_err(io::Error::other)?;
        self.input(Input::Keymap(shm::sealed(&file)?, size));
        Ok(())
    }

    /// Whether the keyboards are read here, and not a host's.
    pub(super) fn reads_devices(&self) -> bool {
        let hardware = self.hardware.as_ref();
        hardware.is_some_and(|h| h.devices.is_some())
    }

    /// The keyboards have the keymap `text` from now on, with these modifier
    /// keys, and are in the layout `moved` makes of the one they are in.
    pub(super) fn change_keymap(
        &mut self,
        text: &str,
        (keys, caps): (Modifiers, Caps),
        moved: impl Fn(u32) -> u32,
    ) -> io::Result<()> {
        self.give_keymap(text)?;
        if let Some(hardware) = &mut self.hardware
            && let Some(devices) = &mut hardware.devices
        {
            let group = moved(devices.group());
            devices.use_keys(keys, group, caps, &mut hardware.events);
        }
        self.pass_input(Ready::None);
        Ok(())
    }

    /// An event of the input devices, whose pointer is told among all the
    /// monitors, as one of the monitor it is on, in that one's own pixels.
    fn input_of_devices(&mut self, event: Event) {
        let Event::Pointer { x, y } = event else {
            return self.input(Input::Backend(event)).map_or((), drop);
        };
        let Some(monitor) = self.desktop.monitor_at(layout::Point { x, y }) else {
            return;
        };
        let (origin, scale) = (monitor.origin(), monitor.scale());
        // The pixel the desktop takes for this very position: else it would
        // put the pointer back, and slow motion would be lost to that.
        let physical = |v: i32, from: i32| crate::render::scale::first_pixel(v - from, scale);
        let on = Event::Pointer {
            x: physical(x, origin.x),
            y: physical(y, origin.y),
        };
        self.report(monitor.number(), on);
    }

    /// Reads the input devices, and hands what they and the session said on
    /// to the desktop; then does what its keys asked of the session.
    /// Only those `ready` says so of, by their place among them.
    fn pass_input(&mut self, ready: Ready) {
        let pointer = self.desktop.pointer();
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        if let Some(devices) = &mut hardware.devices {
            let areas = self.desktop.monitors().map(|m| m.bounds());
            devices.follow(areas, pointer);
            match ready {
                Ready::All => devices.read(&mut hardware.events, |_| true),
                Ready::Polled(first) => {
                    let polled = &self.polled;
                    devices.read(&mut hardware.events, |at| polled.readable(first + at));
                }
                Ready::None => {}
            }
            if let Some((count, first, last)) = devices.take_stamps() {
                let (first, last) = (first.as_nanos(), last.as_nanos());
                self.latency
                    .mark("evdev", format_args!("{count} {first} {last}"));
            }
        }
        let mut events = std::mem::take(&mut hardware.events);
        for event in events.drain(..) {
            self.input_of_devices(event);
        }
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        hardware.events = events;
        self.desktop.take_session_asks(&mut hardware.asks);
        if hardware.asks.is_empty() {
            return;
        }
        for ask in std::mem::take(&mut hardware.asks) {
            match (ask, &mut hardware.session, &mut hardware.devices) {
                (bindings::Session::SwitchVt(vt), Some(session), _) => {
                    if let Err(error) = session.switch_to(vt) {
                        crate::log!(Level::Warn, "no switch to terminal {vt}: {error}");
                    }
                }
                (bindings::Session::NextLayout, _, Some(devices)) => {
                    devices.next_group(&mut hardware.events);
                }
                _ => {}
            }
        }
        // The layout's new modifiers.
        self.pass_input(Ready::None);
    }
}

/// Which input devices to read.
enum Ready {
    None,
    All,
    /// Those the poll set says it of, the first of them at this entry.
    Polled(usize),
}

/// logind's bus and udevd's socket, and the input devices; due at once while
/// something already read from the bus waits.
pub(super) const HARDWARE: Source = Source {
    inputs_only: true,
    closes: false,
    watch: |event_loop| {
        let Some(hardware) = &event_loop.hardware else {
            return;
        };
        if let Some(session) = &hardware.session {
            event_loop.polled.watch(session.as_fd(), session.unsent());
        }
        if let Some(monitor) = &hardware.monitor {
            event_loop.polled.watch(monitor.as_fd(), false);
        }
        event_loop.first_device = event_loop.polled.len();
        if let Some(devices) = &hardware.devices {
            for fd in devices.descriptors() {
                event_loop.polled.watch(fd, false);
            }
        }
    },
    due: |event_loop| {
        let session = event_loop.hardware.as_ref()?.session.as_ref()?;
        session.waiting().then_some(Duration::ZERO)
    },
    ready: |event_loop, entries| {
        let first = event_loop.first_device;
        let polled = &event_loop.polled;
        let told = (entries.start..first).any(|at| polled.readable(at) || polled.writable(at));
        // A mouse reports a thousand times a second and more: what has
        // nothing to say is not asked each time.
        if told || (HARDWARE.due)(event_loop).is_some() {
            event_loop.hear_hardware();
            // There may be other devices than those watched.
            event_loop.pass_input(Ready::All);
        } else {
            event_loop.pass_input(Ready::Polled(first));
        }
    },
};
