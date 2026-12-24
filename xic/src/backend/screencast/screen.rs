//! A client of xic's that captures one monitor, or what the user picks: the
//! monitors there are, the question to the user, what buffers a capture is to
//! go in, and one picture after another into them. It never waits: the caller
//! polls, reads and hears.

mod told;

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::ext_image_copy_capture_frame_v1::req as frame_req;
use wire::proto::ext_image_copy_capture_session_v1::req as session_req;
use wire::proto::{
    Iface, ext_image_capture_source_v1 as sources, ext_image_copy_capture_manager_v1 as manager,
    ext_output_image_capture_source_manager_v1 as outputs, wl_buffer, wl_display, wl_registry,
    wl_shm, wl_shm_pool, xic_pick_v1 as pick, xic_picker_v1 as picker,
    zwp_linux_buffer_params_v1 as params, zwp_linux_dmabuf_v1 as dmabufs,
    zxdg_output_manager_v1 as logical,
};

use crate::backend::pipewire::Plane;
use crate::surface::dmabuf::XRGB;
use told::{Objects, Told};

/// What we use besides monitors, and up to which version.
const WANTED: [(Iface, u32); 6] = [
    (Iface::WlShm, 1),
    (Iface::ExtOutputImageCaptureSourceManagerV1, 1),
    (Iface::ExtImageCopyCaptureManagerV1, 1),
    (Iface::ZxdgOutputManagerV1, 3),
    (Iface::ZwpLinuxDmabufV1, 4),
    (Iface::XicPickerV1, 1),
];
/// Where in [`WANTED`] each is.
const SHM: usize = 0;
const SOURCES: usize = 1;
const CAPTURES: usize = 2;
const LOGICAL: usize = 3;
const DMABUF: usize = 4;
const PICKER: usize = 5;

/// A monitor as xic tells of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    /// Its connector.
    pub name: String,
    /// Where it is and how large, as windows are laid out.
    pub position: (i32, i32),
    pub size: (i32, i32),
    /// How large in its own pixels.
    pub pixels: (i32, i32),
    /// Refreshes in a thousand seconds.
    pub refresh: i32,
    output: u32,
    logical: u32,
}

/// What the user is to pick from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub screens: bool,
    pub windows: bool,
    /// The app id of who will see it, or empty.
    pub app: String,
}

/// What the user picked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    pub window: bool,
    /// A monitor's connector.
    pub name: String,
    /// Where a monitor is, and how large it or the window, as windows are
    /// laid out.
    pub position: (i32, i32),
    pub size: (i32, i32),
    /// Refreshes in a thousand seconds.
    pub refresh: i32,
}

/// What a capture's buffers are to be like.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    pub size: (i32, i32),
    /// The GPU that draws into dmabufs, and the layouts it can draw; none
    /// where only shared memory is taken.
    pub device: Option<u64>,
    pub modifiers: Vec<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// Every monitor is known ([`Screen::monitors`]).
    Monitors,
    /// The user picked this: [`Screen::capture_picked`].
    Picked(Picked),
    /// They picked nothing.
    Cancelled,
    /// Captures want buffers like this from now on.
    Shape(Shape),
    /// The capture asked for is made; its picture is of this time.
    Ready(Duration),
    /// It was not. Another may be asked for, once the shape is right.
    Failed,
    /// The monitor or the window is gone.
    Stopped,
}

/// How far finding the monitors has come: each step ends with a sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Globals,
    Monitors,
    Known,
}

pub struct Screen {
    conn: Conn,
    ids: Ids,
    registry: u32,
    synced: u32,
    step: Step,
    /// Names and versions of what [`WANTED`] lists, then the objects.
    offered: [Option<(u32, u32)>; WANTED.len()],
    bound: [u32; WANTED.len()],
    outputs: Vec<(u32, u32)>,
    monitors: Vec<Monitor>,
    /// The question to the user, which stays for what they picked.
    pick: u32,
    session: u32,
    /// Told piece by piece, whole at `done`.
    shape: Shape,
    frame: u32,
    shown: Duration,
    heard: VecDeque<Heard>,
}

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("capturing: {what}"))
}

impl Screen {
    pub fn new(socket: UnixStream) -> io::Result<Self> {
        let mut screen = Screen {
            conn: Conn::new(socket, 1 << 16)?,
            ids: Ids::client(),
            registry: 0,
            synced: 0,
            step: Step::Globals,
            offered: Default::default(),
            bound: Default::default(),
            outputs: Vec::new(),
            monitors: Vec::new(),
            pick: 0,
            session: 0,
            shape: Shape::default(),
            frame: 0,
            shown: Duration::ZERO,
            heard: VecDeque::new(),
        };
        let registry = screen.id()?;
        screen.registry = registry;
        screen.say(|out| wl_display::req::get_registry(out, 1, registry))?;
        screen.sync()?;
        Ok(screen)
    }

    fn id(&mut self) -> io::Result<u32> {
        self.ids.allocate().ok_or_else(|| broken("out of ids"))
    }

    fn say(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
        let sent = self.conn.send(write);
        sent.map_err(|e| broken(format!("{e:?}")))?;
        self.conn.flush().map(drop)
    }

    fn sync(&mut self) -> io::Result<()> {
        let id = self.id()?;
        self.synced = id;
        self.say(|out| wl_display::req::sync(out, 1, id))
    }

    /// Whether something waits for room on the socket.
    pub fn unsent(&self) -> bool {
        self.conn.pending() > 0
    }

    /// Known after [`Heard::Monitors`].
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// Whether a capture asked for is not made yet.
    pub fn waiting(&self) -> bool {
        self.frame != 0
    }

    /// Reads what has arrived, and sends what waited.
    pub fn read(&mut self) -> io::Result<()> {
        self.conn.flush()?;
        let fill = self.conn.fill();
        let fill = fill.map_err(|e| broken(format!("{e:?}")))?;
        while self.next()? {}
        match fill {
            Fill::Closed => Err(broken("xic hung up")),
            _ => Ok(()),
        }
    }

    pub fn hear(&mut self) -> Option<Heard> {
        self.heard.pop_front()
    }

    /// Has the user pick something `wanted`, once: heard of as
    /// [`Heard::Picked`] or [`Heard::Cancelled`].
    pub fn ask_user(&mut self, wanted: &Wanted) -> io::Result<()> {
        let id = self.id()?;
        self.pick = id;
        let picker = self.bound[PICKER];
        let kind = |on: bool, kind| if on { kind } else { 0 };
        let kinds =
            kind(wanted.screens, picker::kind::OUTPUT) | kind(wanted.windows, picker::kind::WINDOW);
        self.say(|out| picker::req::pick(out, picker, id, kinds, &wanted.app))
    }

    /// Captures `monitor` from now on, the pointer in it or not. Its shape is
    /// told first. Chosen again, the first capture is made at once.
    pub fn choose(&mut self, monitor: &Monitor, pointer: bool) -> io::Result<()> {
        let (offers, output) = (self.bound[SOURCES], monitor.output);
        self.capture(pointer, |out, source| {
            outputs::req::create_source(out, offers, source, output)
        })
    }

    /// The same of what the user picked.
    pub fn capture_picked(&mut self, pointer: bool) -> io::Result<()> {
        let picked = self.pick;
        self.capture(pointer, |out, source| {
            pick::req::create_source(out, picked, source)
        })
    }

    fn capture(
        &mut self,
        pointer: bool,
        create: impl FnOnce(&mut Out, u32) -> Result<(), Error>,
    ) -> io::Result<()> {
        let (source, session) = (self.id()?, self.id()?);
        let last = std::mem::replace(&mut self.session, session);
        let captures = self.bound[CAPTURES];
        let options = match pointer {
            true => manager::options::PAINT_CURSORS,
            false => 0,
        };
        self.say(|out| {
            create(out, source)?;
            manager::req::create_session(out, captures, session, source, options)?;
            sources::req::destroy(out, source)?;
            match last {
                0 => Ok(()),
                last => session_req::destroy(out, last),
            }
        })
    }

    /// A buffer of `size` over what [`Plane`]s describe, in `modifier` if it
    /// is a dmabuf.
    pub fn buffer(&mut self, planes: &[Plane], size: (i32, i32), modifier: u64) -> io::Result<u32> {
        let first = planes.first().ok_or_else(|| broken("no planes"))?;
        match first.dmabuf {
            true => self.dmabuf(planes, size, modifier),
            false => self.memory(first, size),
        }
    }

    fn dmabuf(&mut self, planes: &[Plane], (w, h): (i32, i32), modifier: u64) -> io::Result<u32> {
        let (made, buffer) = (self.id()?, self.id()?);
        let dmabuf = self.bound[DMABUF];
        let copies = planes.iter().map(|p| p.descriptor.try_clone());
        let copies: Vec<_> = copies.collect::<io::Result<_>>()?;
        self.say(|out| {
            dmabufs::req::create_params(out, dmabuf, made)?;
            for (index, (plane, fd)) in planes.iter().zip(copies).enumerate() {
                let (high, low) = ((modifier >> 32) as u32, modifier as u32);
                let (offset, stride) = (plane.offset, plane.stride);
                params::req::add(out, made, fd, index as u32, offset, stride, high, low)?;
            }
            params::req::create_immed(out, made, buffer, w, h, XRGB, 0)?;
            params::req::destroy(out, made)
        })?;
        Ok(buffer)
    }

    fn memory(&mut self, plane: &Plane, (w, h): (i32, i32)) -> io::Result<u32> {
        let (pool, buffer) = (self.id()?, self.id()?);
        let shm = self.bound[SHM];
        let fd = plane.descriptor.try_clone()?;
        let numbers = [plane.offset + plane.size, plane.offset, plane.stride];
        let [bytes, offset, stride] = numbers.map(|n| n as i32);
        let format = wl_shm::format::XRGB8888;
        self.say(|out| {
            wl_shm::req::create_pool(out, shm, pool, fd, bytes)?;
            wl_shm_pool::req::create_buffer(out, pool, buffer, offset, w, h, stride, format)?;
            wl_shm_pool::req::destroy(out, pool)
        })?;
        Ok(buffer)
    }

    pub fn forget(&mut self, buffer: u32) -> io::Result<()> {
        self.say(|out| wl_buffer::req::destroy(out, buffer))
    }

    /// Asks for the next picture, whole, into `buffer`. One at a time.
    pub fn ask(&mut self, buffer: u32) -> io::Result<()> {
        if self.waiting() {
            return Err(broken("a capture is under way"));
        }
        let frame = self.id()?;
        self.frame = frame;
        let (session, (w, h)) = (self.session, self.shape.size);
        self.say(|out| {
            session_req::create_frame(out, session, frame)?;
            frame_req::attach_buffer(out, frame, buffer)?;
            frame_req::damage_buffer(out, frame, 0, 0, w, h)?;
            frame_req::capture(out, frame)
        })
    }

    /// Takes back what was asked for: its buffer is not drawn into any more
    /// once xic has read this.
    pub fn cancel(&mut self) -> io::Result<()> {
        match std::mem::take(&mut self.frame) {
            0 => Ok(()),
            frame => self.say(|out| frame_req::destroy(out, frame)),
        }
    }

    /// Takes in one message, if a whole one has arrived.
    fn next(&mut self) -> io::Result<bool> {
        // The message borrows the connection, which its handling needs.
        let told = {
            let next = self.conn.next_message();
            let next = next.map_err(|e| broken(format!("{e:?}")))?;
            let Some(mut message) = next else {
                return Ok(false);
            };
            let known = Objects {
                registry: self.registry,
                synced: self.synced,
                pick: self.pick,
                session: self.session,
                frame: self.frame,
                monitors: &mut self.monitors,
                shape: &mut self.shape,
                offered: &mut self.offered,
                outputs: &mut self.outputs,
                shown: &mut self.shown,
            };
            known.told(message.object, message.opcode, &mut message.args)?
        };
        match told {
            Told::Nothing => {}
            Told::Deleted(id) => {
                let released = self.ids.release(id);
                released.map_err(|_| broken("deleting no object"))?;
            }
            Told::Synced => self.synced()?,
            Told::News(heard) => {
                if matches!(heard, Heard::Ready(_) | Heard::Failed) {
                    self.cancel()?;
                }
                self.heard.push_back(heard);
            }
        }
        Ok(true)
    }

    fn synced(&mut self) -> io::Result<()> {
        match self.step {
            Step::Globals => {
                self.bind()?;
                self.step = Step::Monitors;
                self.sync()
            }
            Step::Monitors => {
                self.step = Step::Known;
                // Its number is given out again, to a frame perhaps.
                self.synced = 0;
                self.monitors.retain(|m| m.size.0 > 0 && m.size.1 > 0);
                self.heard.push_back(Heard::Monitors);
                Ok(())
            }
            Step::Known => Ok(()),
        }
    }

    fn bind_one(&mut self, iface: Iface, name: u32, version: u32) -> io::Result<u32> {
        let (registry, id) = (self.registry, self.id()?);
        let interface = iface.name();
        let new = NewId {
            interface,
            version,
            id,
        };
        self.say(|out| wl_registry::req::bind(out, registry, name, new))?;
        Ok(id)
    }

    fn bind(&mut self) -> io::Result<()> {
        for (index, (iface, most)) in WANTED.into_iter().enumerate() {
            match self.offered[index] {
                Some((name, version)) => {
                    self.bound[index] = self.bind_one(iface, name, version.min(most))?;
                }
                // Without a GPU there are none, and only the portal asks the
                // user.
                None if [DMABUF, PICKER].contains(&index) => {}
                None => return Err(broken(format!("xic offers no {}", iface.name()))),
            }
        }
        for (name, version) in std::mem::take(&mut self.outputs) {
            let output = self.bind_one(Iface::WlOutput, name, version.min(4))?;
            let (logical, of) = (self.id()?, self.bound[LOGICAL]);
            self.say(|out| logical::req::get_xdg_output(out, of, logical, output))?;
            self.monitors.push(Monitor {
                output,
                logical,
                ..Monitor::default()
            });
        }
        Ok(())
    }
}

impl AsFd for Screen {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}
