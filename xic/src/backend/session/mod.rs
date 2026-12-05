//! Our session with logind: we become its controller, take devices from it
//! and give them up when it asks, as when another terminal comes to the
//! screen. Dropping it gives everything back; so does the bus noticing that
//! we are gone, which then restores the terminal.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use crate::backend::dbus::{Bus, Received};
use crate::log::Level;
use crate::session::{Device, Effect, Held, calls};

/// Who we are, for finding our session.
#[derive(Clone, Debug)]
pub struct Whoami {
    pub uid: u32,
    pub pid: u32,
    /// `XDG_SESSION_ID`.
    pub session: Option<String>,
}

#[derive(Debug)]
pub struct Session {
    bus: Bus,
    pub path: String,
    /// `None` for a session without a seat.
    seat: Option<String>,
    /// logind's unique name on the bus.
    owner: String,
    held: Held,
}

/// Something of ours to act on.
#[derive(Debug)]
pub enum News {
    /// Use the device no more. If logind waits to hear that we stopped, say
    /// so with [`Session::stopped`] once we have.
    Stop(Device, bool),
    /// The device is ours again through this descriptor.
    Use(Device, OwnedFd),
    Forget(Device),
    Active(bool),
}

/// Our session: the one our process is in, else the one `XDG_SESSION_ID`
/// names, else the user's graphical one: a program started by the user's
/// service manager is in none.
fn find(bus: &mut Bus, who: &Whoami) -> io::Result<String> {
    let path = |got: Received| calls::path_in(&got.message).map_err(io::Error::other);
    let own = bus.call(calls::session_of_pid(who.pid)).and_then(path);
    let named = own.or_else(|own| match &who.session {
        Some(id) => bus.call(calls::session_by_id(id)).and_then(path),
        None => Err(own),
    });
    named.or_else(|named| {
        let user = bus.call(calls::user(who.uid)).and_then(path)?;
        let got = bus.call(calls::display_of(&user))?;
        let display = calls::object_in(&got.message).map_err(io::Error::other)?;
        display.ok_or(named)
    })
}

impl Session {
    /// Finds our session over `socket`, a system bus, and takes control of
    /// it.
    pub fn open(socket: UnixStream, who: &Whoami) -> io::Result<Session> {
        let mut bus = Bus::login(socket, who.uid)?;
        bus.call(calls::hello())?;
        let owner = bus.call(calls::owner())?;
        let owner = calls::name_in(&owner.message).map_err(io::Error::other)?;
        let path = find(&mut bus, who)?;
        for rule in calls::watch(&path) {
            bus.call(rule)?;
        }
        let seat = bus.call(calls::seat_of(&path))?;
        let seat = calls::object_in(&seat.message).map_err(io::Error::other)?;
        bus.call(calls::take_control(&path))?;
        let active = bus.call(calls::active_of(&path))?;
        let active = calls::flag_in(&active.message).map_err(io::Error::other)?;
        Ok(Session {
            bus,
            path,
            seat,
            owner,
            held: Held::new(active),
        })
    }

    /// Whether something already read from the bus waits to be heard.
    pub fn waiting(&self) -> bool {
        self.bus.waiting()
    }

    pub fn active(&self) -> bool {
        self.held.active()
    }

    pub fn seat(&self) -> Option<&str> {
        self.seat.as_deref()
    }

    /// The virtual terminal the session is on.
    pub fn vt(&mut self) -> io::Result<u32> {
        let got = self.bus.call(calls::vt_of(&self.path))?;
        calls::number_in(&got.message).map_err(io::Error::other)
    }

    /// Takes a device: its descriptor, and whether it is paused for now.
    pub fn take(&mut self, device: Device) -> io::Result<(OwnedFd, bool)> {
        let mut got = self.bus.call(calls::take_device(&self.path, device))?;
        let (index, paused) = calls::device_in(&got.message).map_err(io::Error::other)?;
        let descriptor = take_nth(&mut got.descriptors, index)?;
        self.held.taken(device, paused);
        Ok((descriptor, paused))
    }

    pub fn release(&mut self, device: Device) -> io::Result<()> {
        self.held.released(device);
        self.bus.call(calls::release_device(&self.path, device))?;
        Ok(())
    }

    /// Brings virtual terminal `vt` to the screen.
    pub fn switch_to(&mut self, vt: u32) -> io::Result<()> {
        let seat = self.seat.as_deref();
        let seat = seat.ok_or_else(|| io::Error::other("the session has no seat"))?;
        self.bus.call(calls::switch_to(seat, vt))?;
        Ok(())
    }

    /// Tells logind we use a device it asked back no more.
    pub fn stopped(&mut self, device: Device) -> io::Result<()> {
        self.bus.send(calls::paused(&self.path, device))?;
        Ok(())
    }

    /// Takes in what the bus said; what is for us to do is appended to
    /// `news`.
    pub fn hear(&mut self, news: &mut Vec<News>) -> io::Result<()> {
        let mut effects = Vec::new();
        while let Some(mut got) = self.bus.heard()? {
            let Some(signal) = calls::signal(&got.message, &self.owner, &self.path) else {
                continue;
            };
            effects.clear();
            self.held.heard(signal, &mut effects);
            for &effect in &effects {
                match effect {
                    Effect::Stop(device) => {
                        let waited = effects.contains(&Effect::Acknowledge(device));
                        news.push(News::Stop(device, waited));
                    }
                    Effect::Forget(device) => news.push(News::Forget(device)),
                    Effect::Active(active) => news.push(News::Active(active)),
                    Effect::Use(device, index) => {
                        let descriptor = take_nth(&mut got.descriptors, index)?;
                        news.push(News::Use(device, descriptor));
                    }
                    // With a device in use it waits until we stopped.
                    Effect::Acknowledge(device) => {
                        if !effects.contains(&Effect::Stop(device)) {
                            self.stopped(device)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl AsFd for Session {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.bus.as_fd()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let held: Vec<_> = self.held.devices().iter().map(|d| d.0).collect();
        for device in held {
            if let Err(error) = self.release(device) {
                crate::log!(Level::Warn, "device {device} was not given back: {error}");
            }
        }
        if let Err(error) = self.bus.call(calls::release_control(&self.path)) {
            crate::log!(Level::Warn, "the session was not given up: {error}");
        }
    }
}

/// The descriptor of `index` among those that came with a message.
fn take_nth(descriptors: &mut Vec<OwnedFd>, index: u32) -> io::Result<OwnedFd> {
    let index = index as usize;
    match index < descriptors.len() {
        true => Ok(descriptors.swap_remove(index)),
        false => Err(io::Error::other("the device's descriptor did not come")),
    }
}
