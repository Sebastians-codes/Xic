//! A window of the compositor we run in that draws like a video player, on a
//! timer, and notes when the display says each picture was shown: for
//! measuring pacing, against xic or its host. It blocks, so it is for tools.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::{
    Iface, wl_buffer, wl_callback, wl_compositor, wl_display, wl_registry, wl_shm, wl_shm_pool,
    wl_surface, wp_presentation, wp_presentation_feedback, xdg_surface, xdg_toplevel, xdg_wm_base,
};

use super::broken;
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;
use crate::backend::shm;
use crate::pace::Report;

const SIZE: (i32, i32) = (640, 360);
const BUFFERS: usize = 4;
/// Compositor, shared memory, window management and presentation.
const WANTED: [(Iface, u32); 4] = [
    (Iface::WlCompositor, 4),
    (Iface::WlShm, 1),
    (Iface::XdgWmBase, 1),
    (Iface::WpPresentation, 1),
];

#[derive(Default)]
struct Player {
    ids: Option<Ids>,
    registry: u32,
    announced: u32,
    names: [Option<u32>; WANTED.len()],
    globals: [u32; WANTED.len()],
    surface: u32,
    shell: u32,
    /// The size asked for, fullscreen as a game's window is; else a video's.
    fullscreen: Option<(i32, i32)>,
    /// Each buffer, and whether the compositor still has it.
    buffers: Vec<(u32, bool)>,
    configured: bool,
    asked: Vec<u32>,
    shown: Vec<Duration>,
    discarded: usize,
    refresh: u32,
}

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

fn send(conn: &mut Conn, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
    conn.send(write).map_err(|e| broken(&format!("{e:?}")))?;
    conn.flush().map(drop)
}

impl Player {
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

    /// All globals are known: binds them and makes the window.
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
        let [compositor, memory, base, _] = self.globals;
        let (surface, shell, toplevel) = (self.id()?, self.id()?, self.id()?);
        (self.surface, self.shell) = (surface, shell);
        send(conn, |out| {
            wl_compositor::req::create_surface(out, compositor, surface)?;
            xdg_wm_base::req::get_xdg_surface(out, base, shell, surface)?;
            xdg_surface::req::get_toplevel(out, shell, toplevel)?;
            xdg_toplevel::req::set_title(out, toplevel, "xic pace")
        })?;
        if self.fullscreen.is_some() {
            send(conn, |out| {
                xdg_toplevel::req::set_fullscreen(out, toplevel, None)
            })?;
        }
        self.make_buffers(conn, memory)?;
        send(conn, |out| wl_surface::req::commit(out, surface))
    }

    fn make_buffers(&mut self, conn: &mut Conn, memory: u32) -> io::Result<()> {
        let (width, height) = self.size();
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

    fn size(&self) -> (i32, i32) {
        self.fullscreen.unwrap_or(SIZE)
    }

    /// Commits the next picture, if a buffer is free.
    fn draw(&mut self, conn: &mut Conn) -> io::Result<()> {
        let Some(free) = self.buffers.iter_mut().find(|b| !b.1) else {
            return Ok(());
        };
        free.1 = true;
        let buffer = free.0;
        let feedback = self.id()?;
        self.asked.push(feedback);
        let (surface, presentation) = (self.surface, self.globals[3]);
        let (width, height) = self.size();
        send(conn, |out| {
            wl_surface::req::attach(out, surface, Some(buffer), 0, 0)?;
            wl_surface::req::damage_buffer(out, surface, 0, 0, width, height)?;
            wp_presentation::req::feedback(out, presentation, surface, feedback)?;
            wl_surface::req::commit(out, surface)
        })
    }

    /// Handles the next buffered event; false when there is none.
    fn hear(&mut self, conn: &mut Conn) -> io::Result<bool> {
        let next = conn.next_message().map_err(|e| broken(&format!("{e:?}")))?;
        let Some(mut message) = next else {
            return Ok(false);
        };
        let (id, opcode, args) = (message.object, message.opcode, &mut message.args);
        let [_, memory, base, presentation] = self.globals;
        if id == 1 {
            match wl_display::Event::parse(opcode, args).map_err(malformed)? {
                wl_display::Event::Error { .. } => return Err(broken("protocol error")),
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
        } else if id == self.announced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            // Its id comes round again.
            self.announced = 0;
            self.open(conn)?;
        } else if id == memory {
            wl_shm::Event::parse(opcode, args).map_err(malformed)?;
        } else if id == base {
            let xdg_wm_base::Event::Ping { serial } =
                xdg_wm_base::Event::parse(opcode, args).map_err(malformed)?;
            send(conn, |out| xdg_wm_base::req::pong(out, base, serial))?;
        } else if id == presentation {
            wp_presentation::Event::parse(opcode, args).map_err(malformed)?;
        } else if id == self.shell {
            let xdg_surface::Event::Configure { serial } =
                xdg_surface::Event::parse(opcode, args).map_err(malformed)?;
            let shell = self.shell;
            send(conn, |out| {
                xdg_surface::req::ack_configure(out, shell, serial)
            })?;
            self.configured = true;
        } else if let Some(buffer) = self.buffers.iter_mut().find(|b| b.0 == id) {
            wl_buffer::Event::parse(opcode, args).map_err(malformed)?;
            buffer.1 = false;
        } else if self.asked.contains(&id) {
            self.answered(opcode, args)?;
            if !matches!(opcode, 0) {
                self.asked.retain(|&asked| asked != id);
            }
        } else if id == self.surface {
            wl_surface::Event::parse(opcode, args).map_err(malformed)?;
        }
        // What is left is the toplevel, whose wishes a measurement ignores.
        Ok(true)
    }

    fn answered(&mut self, opcode: u16, args: &mut wire::codec::Args<'_, '_>) -> io::Result<()> {
        use wp_presentation_feedback::Event;
        match Event::parse(opcode, args).map_err(malformed)? {
            Event::SyncOutput { .. } => {}
            Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                ..
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                self.shown.push(Duration::new(seconds, tv_nsec));
                self.refresh = refresh;
            }
            Event::Discarded => self.discarded += 1,
        }
        Ok(())
    }
}

/// Draws `rate` pictures a second for `length` into a window of the
/// compositor behind `socket`, a fullscreen one of a size if given.
pub fn play(
    socket: UnixStream,
    rate: u32,
    length: Duration,
    fullscreen: Option<(i32, i32)>,
) -> io::Result<Report> {
    let mut conn = Conn::new(socket, 1 << 16)?;
    let mut player = Player {
        fullscreen,
        ..Player::default()
    };
    player.start(&mut conn)?;
    let period = Duration::from_secs(1) / rate.max(1);
    let begun = monotonic();
    let mut started = None;
    let mut frame = 0_u32;
    loop {
        let now = monotonic();
        if player.configured {
            started.get_or_insert(now);
        }
        let Some(start) = started else {
            if now - begun > Duration::from_secs(5) {
                return Err(broken("no window in time"));
            }
            hear_for(&mut conn, &mut player, Duration::from_millis(100))?;
            continue;
        };
        // A moment past the end for the last pictures' answers.
        if now >= start + length + Duration::from_millis(500) {
            break;
        }
        let due = start + period * frame;
        if now >= due && now < start + length {
            player.draw(&mut conn)?;
            frame += 1;
            continue;
        }
        let wait = match now < start + length {
            true => due.saturating_sub(now),
            false => Duration::from_millis(100),
        };
        hear_for(&mut conn, &mut player, wait)?;
    }
    Ok(Report::of(
        rate,
        &player.shown,
        player.discarded,
        player.refresh,
    ))
}

/// Waits at most `limit` for the compositor and handles what it said.
fn hear_for(conn: &mut Conn, player: &mut Player, limit: Duration) -> io::Result<()> {
    let mut polled = PollSet::default();
    polled.watch(conn.as_fd(), false);
    if polled.wait(Some(limit))? == 0 {
        return Ok(());
    }
    let fill = conn.fill().map_err(|e| broken(&format!("{e:?}")))?;
    while player.hear(conn)? {}
    match fill {
        Fill::Closed => Err(broken("closed")),
        _ => Ok(()),
    }
}
