//! Our session with logind: we become its controller, take devices from it
//! and give them up when it asks, as when another terminal comes to the
//! screen. Dropping it gives everything back; so does the bus noticing that
//! we are gone, which then restores the terminal.
//!
//! Opening it waits for logind, and so does [`Session::take_now`], for
//! startup. Everything else only sends: what comes of it is [`News`] from
//! [`Session::hear`], so the loop never waits.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use dbus::{Kind, Message};

use crate::backend::dbus::{Bus, Received, refusal};
use crate::log::Level;
use crate::session::{Asked, Device, Effect, Held, Request, Signal, calls};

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
    vt: u32,
    held: Held,
    asked: Asked,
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
    /// A device asked for is ours through this descriptor; `paused` if not to
    /// be used until [`News::Use`].
    Taken {
        device: Device,
        descriptor: OwnedFd,
        paused: bool,
    },
    Released(Device),
    /// logind did not do what was asked, and why.
    Refused(Request, String),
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
        let vt = bus.call(calls::vt_of(&path))?;
        let vt = calls::number_in(&vt.message).map_err(io::Error::other)?;
        let active = bus.call(calls::active_of(&path))?;
        let active = calls::flag_in(&active.message).map_err(io::Error::other)?;
        Ok(Session {
            bus,
            path,
            seat,
            owner,
            vt,
            held: Held::new(active),
            asked: Asked::default(),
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

    /// The virtual terminal the session is on; 0 if on none.
    pub fn vt(&self) -> u32 {
        self.vt
    }

    /// Asks for a device: [`News::Taken`] or [`News::Refused`] follows.
    pub fn take(&mut self, device: Device) -> io::Result<()> {
        let call = calls::take_device(&self.path, device);
        self.ask(call, Request::Take(device))
    }

    /// Gives a device back, also one asked for and not yet here, which then
    /// is not told of; [`News::Released`] follows.
    pub fn release(&mut self, device: Device) -> io::Result<()> {
        let call = calls::release_device(&self.path, device);
        self.ask(call, Request::Release(device))?;
        self.asked.unwanted(device);
        self.held.released(device);
        Ok(())
    }

    /// Asks for virtual terminal `vt` on the screen: [`News::Active`] tells
    /// that we left it, [`News::Refused`] that we will not.
    pub fn switch_to(&mut self, vt: u32) -> io::Result<()> {
        let seat = self.seat.as_deref();
        let seat = seat.ok_or_else(|| io::Error::other("the session has no seat"))?;
        self.ask(calls::switch_to(seat, vt), Request::Switch(vt))
    }

    fn ask(&mut self, call: Message, request: Request) -> io::Result<()> {
        if !self.asked.room() {
            return Err(io::Error::other("logind answers nothing we ask"));
        }
        let serial = self.bus.send(call)?;
        self.asked.sent(serial, request);
        Ok(())
    }

    /// Takes a device and waits for it: its descriptor, and whether it is
    /// paused for now. For startup, never while frames are drawn.
    pub fn take_now(&mut self, device: Device) -> io::Result<(OwnedFd, bool)> {
        let mut got = self.bus.call(calls::take_device(&self.path, device))?;
        let (index, paused) = calls::device_in(&got.message).map_err(io::Error::other)?;
        let descriptor = take_nth(&mut got.descriptors, index)?;
        self.held.taken(device, paused);
        Ok((descriptor, paused))
    }

    /// Whether something waits for room to be sent: then watch for it and
    /// [`Session::flush`].
    pub fn unsent(&self) -> bool {
        self.bus.unsent()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.bus.flush()
    }

    /// Tells logind we use a device it asked back no more.
    pub fn stopped(&mut self, device: Device) -> io::Result<()> {
        self.bus.send(calls::paused(&self.path, device))?;
        Ok(())
    }

    /// Takes in what the bus said, without waiting; what is for us to know is
    /// appended to `news`.
    pub fn hear(&mut self, news: &mut Vec<News>) -> io::Result<()> {
        while let Some(got) = self.bus.heard()? {
            if matches!(got.message.kind, Kind::Return | Kind::Error) {
                self.answered(got, news);
            } else if let Some(signal) = calls::signal(&got.message, &self.owner, &self.path) {
                self.signalled(signal, got.descriptors, news)?;
            }
        }
        Ok(())
    }

    /// A reply to something asked from the loop.
    fn answered(&mut self, mut got: Received, news: &mut Vec<News>) {
        let serial = got.message.reply_serial;
        let ours = serial.filter(|_| calls::answers(&got.message, &self.owner));
        let Some((request, wanted)) = ours.and_then(|serial| self.asked.answered(serial)) else {
            return;
        };
        // A take given up since: its descriptor closes here.
        if !wanted {
            return;
        }
        if got.message.kind == Kind::Error {
            news.push(News::Refused(request, refusal(&got.message)));
            return;
        }
        match request {
            Request::Take(device) => {
                let reply = calls::device_in(&got.message).map_err(io::Error::other);
                let taken = reply.and_then(|(index, paused)| {
                    Ok((take_nth(&mut got.descriptors, index)?, paused))
                });
                news.push(match taken {
                    Ok((descriptor, paused)) => {
                        self.held.taken(device, paused);
                        News::Taken {
                            device,
                            descriptor,
                            paused,
                        }
                    }
                    Err(error) => News::Refused(request, error.to_string()),
                });
            }
            Request::Release(device) => news.push(News::Released(device)),
            Request::Switch(_) => {}
        }
    }

    fn signalled(
        &mut self,
        signal: Signal,
        mut descriptors: Vec<OwnedFd>,
        news: &mut Vec<News>,
    ) -> io::Result<()> {
        let mut effects = Vec::new();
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
                    let descriptor = take_nth(&mut descriptors, index)?;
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
            let call = calls::release_device(&self.path, device);
            if let Err(error) = self.bus.call(call) {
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
