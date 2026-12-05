//! A window of the compositor we run in that answers each pointer motion with
//! a new picture, as a game does, and notes on `CLOCK_MONOTONIC` when it
//! heard each motion, when it committed and when the compositor says the
//! picture was shown: for measuring input latency (`scripts/latency.sh`).
//! Each motion is answered at once while a buffer is free; paced, as a game
//! with vsync is, motion heard waits for the frame callback of the last
//! picture and goes into the next one together. It blocks, so it is for
//! tools.
//!
//! Its lines, written when it ends:
//! `recv <ns> <count> <time ms> <x> <y>` a motion, `<count>` of them so far
//! (`<x> <y>` the raw delta for relative motion, `<time>` then in µs);
//! `commit <ns> <picture> <count>` a picture with the motions up to `<count>`;
//! `shown <picture> <ns> <refresh ns> <flags>` or `discarded <picture>`.

use std::fmt::Write as _;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::codec::{Args, Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::{
    Iface, wl_buffer, wl_callback, wl_compositor, wl_display, wl_pointer, wl_registry, wl_seat,
    wl_shm, wl_shm_pool, wl_surface, wp_presentation, wp_presentation_feedback, xdg_surface,
    xdg_toplevel, xdg_wm_base, zwp_pointer_constraints_v1, zwp_relative_pointer_manager_v1,
    zwp_relative_pointer_v1,
};

use super::broken;
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;
use crate::backend::shm;

const SIZE: (i32, i32) = (640, 360);
const BUFFERS: usize = 3;
/// The square drawn anew for each picture, and all that is damaged.
const SQUARE: i32 = 64;
const WANTED: [(Iface, u32); 7] = [
    (Iface::WlCompositor, 4),
    (Iface::WlShm, 1),
    (Iface::XdgWmBase, 1),
    (Iface::WpPresentation, 1),
    (Iface::WlSeat, 5),
    (Iface::ZwpRelativePointerManagerV1, 1),
    (Iface::ZwpPointerConstraintsV1, 1),
];
/// How many of `WANTED` every compositor must have; the rest only for
/// relative motion.
const NEEDED: usize = 5;

/// What is asked of the window.
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    pub length: Duration,
    /// Fullscreen, with buffers this large; `(0, 0)` for the size the
    /// compositor proposes.
    pub fullscreen: Option<(i32, i32)>,
    /// The pointer locked and its relative motion answered, as in a game.
    pub relative: bool,
    /// A picture only once the last one's frame callback came.
    pub paced: bool,
}

#[derive(Default)]
struct Responder {
    ids: Option<Ids>,
    registry: u32,
    announced: u32,
    names: [Option<u32>; WANTED.len()],
    globals: [u32; WANTED.len()],
    surface: u32,
    shell: u32,
    toplevel: u32,
    /// The size the compositor proposed, if it did.
    proposed: (i32, i32),
    pointer: u32,
    relative: u32,
    size: (i32, i32),
    buffers: Vec<(u32, bool)>,
    configured: bool,
    /// Motion heard, and how much of it the last picture showed.
    heard: u64,
    drawn: u64,
    /// The feedback of each picture in flight, and its number.
    asked: Vec<(u32, u32)>,
    /// The frame callback waited for, paced; 0 for none.
    callback: u32,
    pictures: u32,
    lines: String,
}

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

fn send(conn: &mut Conn, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
    conn.send(write).map_err(|e| broken(&format!("{e:?}")))?;
    conn.flush().map(drop)
}

impl Responder {
    fn id(&mut self) -> io::Result<u32> {
        let ids = self.ids.get_or_insert_with(Ids::client);
        ids.allocate().ok_or_else(|| broken("out of ids"))
    }

    fn start(&mut self, conn: &mut Conn) -> io::Result<()> {
        (self.registry, self.announced) = (self.id()?, self.id()?);
        let (registry, announced) = (self.registry, self.announced);
        send(conn, |out| {
            wl_display::req::get_registry(out, 1, registry)?;
            wl_display::req::sync(out, 1, announced)
        })
    }

    fn bind(&mut self, conn: &mut Conn, relative: bool) -> io::Result<()> {
        let wanted = if relative { WANTED.len() } else { NEEDED };
        for (index, &(iface, version)) in WANTED.iter().enumerate().take(wanted) {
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
        Ok(())
    }

    /// All globals are known: binds them and makes the window.
    fn open(&mut self, conn: &mut Conn, asked: &Asked) -> io::Result<()> {
        self.bind(conn, asked.relative)?;
        let [compositor, _, base, _, seat, manager, constraints] = self.globals;
        let (surface, shell, toplevel) = (self.id()?, self.id()?, self.id()?);
        (self.surface, self.shell, self.toplevel) = (surface, shell, toplevel);
        self.pointer = self.id()?;
        let pointer = self.pointer;
        send(conn, |out| {
            wl_compositor::req::create_surface(out, compositor, surface)?;
            xdg_wm_base::req::get_xdg_surface(out, base, shell, surface)?;
            xdg_surface::req::get_toplevel(out, shell, toplevel)?;
            xdg_toplevel::req::set_title(out, toplevel, "xic latency")?;
            wl_seat::req::get_pointer(out, seat, pointer)
        })?;
        if asked.fullscreen.is_some() {
            send(conn, |out| {
                xdg_toplevel::req::set_fullscreen(out, toplevel, None)
            })?;
        }
        if asked.relative {
            self.relative = self.id()?;
            let (relative, lock) = (self.relative, self.id()?);
            let persistent = zwp_pointer_constraints_v1::lifetime::PERSISTENT;
            send(conn, |out| {
                zwp_relative_pointer_manager_v1::req::get_relative_pointer(
                    out, manager, relative, pointer,
                )?;
                zwp_pointer_constraints_v1::req::lock_pointer(
                    out,
                    constraints,
                    lock,
                    surface,
                    pointer,
                    None,
                    persistent,
                )
            })?;
        }
        send(conn, |out| wl_surface::req::commit(out, surface))
    }

    /// Makes the buffers, once the size is known: asked for, proposed or
    /// our own.
    fn make_buffers(&mut self, conn: &mut Conn, fullscreen: Option<(i32, i32)>) -> io::Result<()> {
        self.size = match fullscreen {
            Some((0, 0)) if self.proposed.0 > 0 && self.proposed.1 > 0 => self.proposed,
            Some((0, 0)) | None => SIZE,
            Some(size) => size,
        };
        let memory = self.globals[1];
        let (width, height) = self.size;
        let one = width * height * 4;
        let all = one * BUFFERS as i32;
        let file = shm::anonymous(all as u64)?;
        let pool = self.id()?;
        send(conn, |out| {
            wl_shm::req::create_pool(out, memory, pool, file, all)
        })?;
        for index in 0..BUFFERS as i32 {
            let buffer = self.id()?;
            self.buffers.push((buffer, false));
            let format = wl_shm::format::XRGB8888;
            send(conn, |out| {
                wl_shm_pool::req::create_buffer(
                    out,
                    pool,
                    buffer,
                    index * one,
                    width,
                    height,
                    width * 4,
                    format,
                )
            })?;
        }
        Ok(())
    }

    /// Commits a picture of what was heard, unless one is in flight, nothing
    /// new was heard or no buffer is free. The first goes out unasked, for
    /// the window to be shown.
    fn draw(&mut self, conn: &mut Conn, asked: &Asked) -> io::Result<()> {
        let first = self.pictures == 0 && self.configured;
        if self.callback != 0 || !(first || self.heard > self.drawn) {
            return Ok(());
        }
        if self.buffers.is_empty() {
            self.make_buffers(conn, asked.fullscreen)?;
        }
        let paced = asked.paced;
        let Some(free) = self.buffers.iter_mut().find(|b| !b.1) else {
            return Ok(());
        };
        free.1 = true;
        let buffer = free.0;
        // New ids go out in the order they were taken: the callback first.
        if paced {
            self.callback = self.id()?;
            let (surface, callback) = (self.surface, self.callback);
            send(conn, |out| wl_surface::req::frame(out, surface, callback))?;
        }
        let feedback = self.id()?;
        self.pictures += 1;
        self.asked.push((feedback, self.pictures));
        self.drawn = self.heard;
        let (surface, presentation) = (self.surface, self.globals[3]);
        // Where the last motion was: the square moves, so its damage is real.
        let x = (self.heard % 8) as i32 * SQUARE;
        send(conn, |out| {
            wl_surface::req::attach(out, surface, Some(buffer), 0, 0)?;
            wl_surface::req::damage_buffer(out, surface, x, 0, SQUARE, SQUARE)?;
            wp_presentation::req::feedback(out, presentation, surface, feedback)?;
            wl_surface::req::commit(out, surface)
        })?;
        let (ns, picture, count) = (monotonic().as_nanos(), self.pictures, self.drawn);
        let _ = writeln!(self.lines, "commit {ns} {picture} {count}");
        Ok(())
    }

    fn moved(&mut self, time: u64, x: i32, y: i32) {
        self.heard += 1;
        let (ns, count) = (monotonic().as_nanos(), self.heard);
        let _ = writeln!(self.lines, "recv {ns} {count} {time} {x} {y}");
    }

    /// Handles the next buffered event; false when there is none.
    fn hear(&mut self, conn: &mut Conn, asked: &Asked) -> io::Result<bool> {
        let next = conn.next_message().map_err(|e| broken(&format!("{e:?}")))?;
        let Some(mut message) = next else {
            return Ok(false);
        };
        let (id, opcode, args) = (message.object, message.opcode, &mut message.args);
        let base = self.globals[2];
        if id == 1 {
            match wl_display::Event::parse(opcode, args).map_err(malformed)? {
                wl_display::Event::Error { message, .. } => {
                    return Err(broken(&format!("protocol error: {message}")));
                }
                wl_display::Event::DeleteId { id } => {
                    let ids = self.ids.get_or_insert_with(Ids::client);
                    ids.release(id).map_err(|_| broken("deleting no object"))?;
                }
            }
        } else if id == self.registry {
            let event = wl_registry::Event::parse(opcode, args).map_err(malformed)?;
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
                && let Some(index) = WANTED.iter().position(|w| w.0.name() == interface)
            {
                self.names[index] = Some(name);
            }
        } else if id == self.callback && id != 0 {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            self.callback = 0;
        } else if id == self.announced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            self.announced = 0;
            self.open(conn, asked)?;
        } else if id == base && base != 0 {
            let xdg_wm_base::Event::Ping { serial } =
                xdg_wm_base::Event::parse(opcode, args).map_err(malformed)?;
            send(conn, |out| xdg_wm_base::req::pong(out, base, serial))?;
        } else if id == self.shell && id != 0 {
            let xdg_surface::Event::Configure { serial } =
                xdg_surface::Event::parse(opcode, args).map_err(malformed)?;
            let shell = self.shell;
            send(conn, |out| {
                xdg_surface::req::ack_configure(out, shell, serial)
            })?;
            self.configured = true;
        } else if id == self.toplevel && id != 0 {
            if let xdg_toplevel::Event::Configure { width, height, .. } =
                xdg_toplevel::Event::parse(opcode, args).map_err(malformed)?
            {
                self.proposed = (width, height);
            }
        } else if id == self.pointer && id != 0 {
            self.pointed(opcode, args, asked.relative)?;
        } else if id == self.relative && id != 0 {
            self.relative_motion(opcode, args)?;
        } else if let Some(buffer) = self.buffers.iter_mut().find(|b| b.0 == id) {
            wl_buffer::Event::parse(opcode, args).map_err(malformed)?;
            buffer.1 = false;
        } else if let Some(&(_, picture)) = self.asked.iter().find(|a| a.0 == id)
            && self.answered(opcode, args, picture)?
        {
            self.asked.retain(|a| a.0 != id);
        }
        // The rest (the toplevel, the lock, the seat, the surface) a
        // measurement ignores.
        Ok(true)
    }

    fn pointed(&mut self, opcode: u16, args: &mut Args<'_, '_>, relative: bool) -> io::Result<()> {
        let event = wl_pointer::Event::parse(opcode, args).map_err(malformed)?;
        if let wl_pointer::Event::Motion {
            time,
            surface_x,
            surface_y,
        } = event
            && !relative
        {
            self.moved(time.into(), surface_x.0 >> 8, surface_y.0 >> 8);
        }
        Ok(())
    }

    fn relative_motion(&mut self, opcode: u16, args: &mut Args<'_, '_>) -> io::Result<()> {
        let zwp_relative_pointer_v1::Event::RelativeMotion {
            utime_hi,
            utime_lo,
            dx_unaccel,
            dy_unaccel,
            ..
        } = zwp_relative_pointer_v1::Event::parse(opcode, args).map_err(malformed)?;
        let time = u64::from(utime_hi) << 32 | u64::from(utime_lo);
        self.moved(time, dx_unaccel.0 >> 8, dy_unaccel.0 >> 8);
        Ok(())
    }

    /// Notes what became of a picture; whether its feedback is over.
    fn answered(&mut self, opcode: u16, args: &mut Args<'_, '_>, picture: u32) -> io::Result<bool> {
        use wp_presentation_feedback::Event;
        match Event::parse(opcode, args).map_err(malformed)? {
            Event::SyncOutput { .. } => return Ok(false),
            Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                flags,
                ..
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                let ns = Duration::new(seconds, tv_nsec).as_nanos();
                let _ = writeln!(self.lines, "shown {picture} {ns} {refresh} {flags}");
            }
            Event::Discarded => {
                let _ = writeln!(self.lines, "discarded {picture}");
            }
        }
        Ok(true)
    }
}

/// Answers motion for `asked.length` from its first configure, in a window
/// of the compositor behind `socket`; returns its lines.
pub fn respond(socket: UnixStream, asked: Asked) -> io::Result<String> {
    let mut conn = Conn::new(socket, 1 << 16)?;
    let mut responder = Responder::default();
    responder.start(&mut conn)?;
    let begun = monotonic();
    let mut started = None;
    loop {
        let now = monotonic();
        if responder.configured {
            started.get_or_insert(now);
        }
        match started {
            None if now - begun > Duration::from_secs(5) => {
                return Err(broken("no window in time"));
            }
            Some(start) if now >= start + asked.length => break,
            _ => {}
        }
        responder.draw(&mut conn, &asked)?;
        hear_for(
            &mut conn,
            &mut responder,
            &asked,
            Duration::from_millis(100),
        )?;
    }
    Ok(responder.lines)
}

/// Waits at most `limit` for the compositor and handles what it said.
fn hear_for(
    conn: &mut Conn,
    responder: &mut Responder,
    asked: &Asked,
    limit: Duration,
) -> io::Result<()> {
    let mut polled = PollSet::default();
    polled.watch(conn.as_fd(), false);
    if polled.wait(Some(limit))? == 0 {
        return Ok(());
    }
    let fill = conn.fill().map_err(|e| broken(&format!("{e:?}")))?;
    while responder.hear(conn, asked)? {}
    match fill {
        Fill::Closed => Err(broken("closed")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
