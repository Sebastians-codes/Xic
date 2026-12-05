//! A program that captures the first monitor of the compositor behind a
//! socket that lets it, frame after frame into shared memory, as fast as it
//! is answered: for measuring what that costs others' pacing. It blocks, so
//! it is for tools.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::ext_image_copy_capture_frame_v1::{self as frames, req as frame_req};
use wire::proto::ext_image_copy_capture_session_v1::{self as sessions, req as session_req};
use wire::proto::{
    Iface, ext_image_copy_capture_manager_v1 as manager,
    ext_output_image_capture_source_manager_v1 as outputs, wl_callback, wl_display, wl_registry,
    wl_shm, wl_shm_pool,
};

use super::broken;
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;
use crate::backend::shm;
use crate::pace::Report;

const WANTED: [(Iface, u32); 4] = [
    (Iface::WlShm, 1),
    (Iface::WlOutput, 1),
    (Iface::ExtOutputImageCaptureSourceManagerV1, 1),
    (Iface::ExtImageCopyCaptureManagerV1, 1),
];

struct Capturer {
    ids: Ids,
    registry: u32,
    announced: u32,
    names: [Option<u32>; WANTED.len()],
    globals: [u32; WANTED.len()],
    session: u32,
    size: (i32, i32),
    buffer: u32,
    frame: u32,
    /// When each frame was ready.
    ready: Vec<Duration>,
    failed: usize,
}

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

fn send(conn: &mut Conn, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
    conn.send(write).map_err(|e| broken(&format!("{e:?}")))?;
    conn.flush().map(drop)
}

impl Capturer {
    fn new() -> Self {
        Capturer {
            ids: Ids::client(),
            registry: 0,
            announced: 0,
            names: Default::default(),
            globals: Default::default(),
            session: 0,
            size: (0, 0),
            buffer: 0,
            frame: 0,
            ready: Vec::new(),
            failed: 0,
        }
    }

    fn id(&mut self) -> io::Result<u32> {
        self.ids.allocate().ok_or_else(|| broken("out of ids"))
    }

    fn start(&mut self, conn: &mut Conn) -> io::Result<()> {
        (self.registry, self.announced) = (self.id()?, self.id()?);
        let (registry, announced) = (self.registry, self.announced);
        send(conn, |out| {
            wl_display::req::get_registry(out, 1, registry)?;
            wl_display::req::sync(out, 1, announced)
        })
    }

    /// All globals are known: binds them and asks for a session.
    fn open(&mut self, conn: &mut Conn) -> io::Result<()> {
        for (index, &(iface, version)) in WANTED.iter().enumerate() {
            let missing = || broken(&format!("no {}", iface.name()));
            let name = self.names[index].ok_or_else(missing)?;
            let id = self.id()?;
            self.globals[index] = id;
            let new = NewId {
                interface: iface.name(),
                version,
                id,
            };
            let registry = self.registry;
            send(conn, |out| wl_registry::req::bind(out, registry, name, new))?;
        }
        let [_, output, sources, captures] = self.globals;
        let (source, session) = (self.id()?, self.id()?);
        self.session = session;
        send(conn, |out| {
            outputs::req::create_source(out, sources, source, output)?;
            manager::req::create_session(out, captures, session, source, 0)
        })
    }

    fn make_buffer(&mut self, conn: &mut Conn) -> io::Result<()> {
        let (width, height) = self.size;
        let bytes = width * height * 4;
        let file = shm::anonymous(bytes as u64)?;
        let (pool, buffer, memory) = (self.id()?, self.id()?, self.globals[0]);
        self.buffer = buffer;
        let format = wl_shm::format::XRGB8888;
        send(conn, |out| {
            wl_shm::req::create_pool(out, memory, pool, file, bytes)?;
            wl_shm_pool::req::create_buffer(
                out,
                pool,
                buffer,
                0,
                width,
                height,
                width * 4,
                format,
            )?;
            wl_shm_pool::req::destroy(out, pool)
        })
    }

    fn ask(&mut self, conn: &mut Conn) -> io::Result<()> {
        let frame = self.id()?;
        self.frame = frame;
        let (session, buffer) = (self.session, self.buffer);
        send(conn, |out| {
            session_req::create_frame(out, session, frame)?;
            frame_req::attach_buffer(out, frame, buffer)?;
            frame_req::capture(out, frame)
        })
    }

    fn hear(&mut self, conn: &mut Conn) -> io::Result<bool> {
        let next = conn.next_message().map_err(|e| broken(&format!("{e:?}")))?;
        let Some(mut message) = next else {
            return Ok(false);
        };
        let (id, opcode, args) = (message.object, message.opcode, &mut message.args);
        if id == 1 {
            match wl_display::Event::parse(opcode, args).map_err(malformed)? {
                wl_display::Event::Error { .. } => return Err(broken("protocol error")),
                wl_display::Event::DeleteId { id } => {
                    let released = self.ids.release(id);
                    released.map_err(|_| broken("deleting no object"))?;
                }
            }
        } else if id == self.registry {
            let event = wl_registry::Event::parse(opcode, args).map_err(malformed)?;
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
                && let Some(index) = WANTED.iter().position(|w| w.0.name() == interface)
            {
                self.names[index].get_or_insert(name);
            }
        } else if id == self.announced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            self.announced = 0;
            self.open(conn)?;
        } else if id == self.session {
            match sessions::Event::parse(opcode, args).map_err(malformed)? {
                sessions::Event::BufferSize { width, height } => {
                    self.size = (width as i32, height as i32);
                }
                sessions::Event::Done if self.buffer == 0 => {
                    self.make_buffer(conn)?;
                    self.ask(conn)?;
                }
                sessions::Event::Stopped => return Err(broken("the session stopped")),
                _ => {}
            }
        } else if id == self.frame {
            let over = match frames::Event::parse(opcode, args).map_err(malformed)? {
                frames::Event::Ready => {
                    self.ready.push(monotonic());
                    true
                }
                frames::Event::Failed { .. } => {
                    self.failed += 1;
                    true
                }
                _ => false,
            };
            if over {
                let done = self.frame;
                send(conn, |out| frame_req::destroy(out, done))?;
                self.ask(conn)?;
            }
        }
        // What is left are formats of globals nobody asks about.
        Ok(true)
    }
}

/// Captures for `length`; the report is of the frames that came ready.
pub fn capture(socket: UnixStream, length: Duration) -> io::Result<Report> {
    let mut conn = Conn::new(socket, 1 << 16)?;
    let mut capturer = Capturer::new();
    capturer.start(&mut conn)?;
    let end = monotonic() + length;
    while monotonic() < end {
        let mut polled = PollSet::default();
        polled.watch(conn.as_fd(), false);
        let left = end.saturating_sub(monotonic());
        if polled.wait(Some(left))? == 0 {
            continue;
        }
        let fill = conn.fill().map_err(|e| broken(&format!("{e:?}")))?;
        while capturer.hear(&mut conn)? {}
        if fill == Fill::Closed {
            return Err(broken("closed"));
        }
    }
    Ok(Report::of(0, &capturer.ready, capturer.failed, 0))
}
