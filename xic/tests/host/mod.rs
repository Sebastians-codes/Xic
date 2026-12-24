//! A fake host compositor on the generated code, for the nested backend. It
//! runs in the same thread, answers what a window needs and remembers what it
//! was shown.
#![allow(dead_code)] // each test crate uses its own part

use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use wire::codec::{Error, Fixed, Out};
use wire::conn::{Conn, Fill, Message};
use wire::proto::{
    Iface, wl_buffer, wl_callback, wl_compositor, wl_display, wl_keyboard, wl_pointer, wl_registry,
    wl_seat, wl_shm, wl_shm_pool, wl_surface, wp_cursor_shape_device_v1,
    wp_cursor_shape_manager_v1, xdg_surface, xdg_toplevel, xdg_wm_base, zxdg_decoration_manager_v1,
    zxdg_toplevel_decoration_v1,
};
use xic::backend::clock::Clock;
use xic::backend::nested::Nested;
use xic::desktop::Options;
use xic::event_loop::EventLoop;
use xic::server::Settings;

const LIMIT: Duration = Duration::from_secs(2);

const GLOBALS: [(Iface, u32); 10] = [
    (Iface::WlCompositor, 6),
    (Iface::WlShm, 1),
    (Iface::XdgWmBase, 6),
    (Iface::WlSeat, 9),
    (Iface::ZxdgDecorationManagerV1, 1),
    (Iface::WpCursorShapeManagerV1, 1),
    (Iface::WlDataDeviceManager, 3),
    (Iface::ZwpPointerConstraintsV1, 1),
    (Iface::ZwpRelativePointerManagerV1, 1),
    (Iface::ZwpKeyboardShortcutsInhibitManagerV1, 1),
];

/// The registry name `wp_presentation` has after the others, when offered.
const PRESENTATION: u32 = GLOBALS.len() as u32 + 1;

#[derive(Clone, Copy)]
pub struct Buffer {
    pub offset: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Default)]
pub struct Seen {
    pub title: String,
    pub bound: Vec<(&'static str, u32)>,
    pub server_side_decoration: bool,
    pub cursor_shape: Option<u32>,
    pub acked: Vec<u32>,
    pub pongs: Vec<u32>,
    /// Committed frames: the buffer and its damage.
    pub frames: Vec<(u32, Vec<[i32; 4]>)>,
    pub frame_requests: usize,
    /// Frame callbacks not yet answered.
    pub callbacks: Vec<u32>,
    /// Commits without a new buffer.
    pub bare_commits: usize,
}

pub struct Host {
    /// Taken out while its messages are handled.
    conn: Option<Conn>,
    pub rules: strict::Rules,
    /// Keep a broken rule for the test to look at, instead of failing.
    pub lenient: bool,
    pool: Option<File>,
    pub buffers: Vec<(u32, Buffer)>,
    pub seen: Seen,
    pub sharing: sharing::Sharing,
    /// Surfaces besides the window's that had a buffer attached, and where
    /// they were offset to.
    pub attached_elsewhere: Vec<(u32, Option<u32>)>,
    pub offsets: Vec<(u32, i32, i32)>,
    pub display: presentation::Display,
    pub holds: holds::Holds,
    pub size: (i32, i32),
    surface: u32,
    wm_base: u32,
    shell: u32,
    toplevel: u32,
    pub keyboard: u32,
    pub pointer: u32,
    attached: Option<u32>,
    damage: Vec<[i32; 4]>,
    configured: bool,
    /// Release buffers as soon as they are shown.
    pub releases: bool,
    serial: u32,
    pub gone: bool,
    /// Runs something and returns how much it allocated; set by the test that
    /// installs the counting allocator.
    pub counter: fn(&mut dyn FnMut()) -> usize,
    allocated: usize,
}

impl Host {
    /// A fake host and a loop running xic nested in it.
    pub fn start(size: (i32, i32), options: Options) -> (Host, EventLoop) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let nested = Nested::new(theirs, Clock::manual()).unwrap();
        let server = EventLoop::nested(Settings::default(), nested, options);
        (Host::over(ours, size), server)
    }

    /// A host with nobody nested in it, and the other end of its socket.
    pub fn bare() -> (Host, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut host = Host::over(ours, (320, 200));
        host.lenient = true;
        (host, theirs)
    }

    /// A host for an xic of its own process, which connected by `socket`.
    pub fn serving(socket: UnixStream) -> Host {
        let mut host = Host::over(socket, (320, 200));
        host.rules.apart = true;
        host
    }

    fn over(ours: UnixStream, size: (i32, i32)) -> Host {
        Host {
            conn: Some(Conn::new(ours, 1 << 20).unwrap()),
            rules: Default::default(),
            lenient: false,
            pool: None,
            buffers: Vec::new(),
            seen: Seen::default(),
            sharing: Default::default(),
            attached_elsewhere: Vec::new(),
            offsets: Vec::new(),
            display: Default::default(),
            holds: Default::default(),
            size,
            surface: 0,
            wm_base: 0,
            shell: 0,
            toplevel: 0,
            keyboard: 0,
            pointer: 0,
            attached: None,
            damage: Vec::new(),
            configured: false,
            releases: true,
            serial: 0,
            gone: false,
            counter: |run| {
                run();
                0
            },
            allocated: 0,
        }
    }

    /// Nothing goes to a client that was disconnected.
    pub fn send(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) {
        if let Some(conn) = &mut self.conn {
            conn.send(write).unwrap();
        }
    }

    /// Sends what is queued and takes what has arrived.
    pub fn serve(&mut self) {
        self.flush();
        self.read();
    }

    fn flush(&mut self) {
        if let Some(conn) = &mut self.conn {
            let _ = conn.flush();
            self.rules.flushed();
        }
    }

    /// Runs both sides until neither has anything to say, showing a frame
    /// every 16 ms of the fake clock for as long as xic asks for them.
    pub fn pump(&mut self, server: &mut EventLoop) {
        let start = Instant::now();
        loop {
            self.flush();
            let mut busy = false;
            let counter = self.counter;
            self.allocated += counter(&mut || {
                while server.turn(Some(Duration::ZERO)).unwrap() > 0 {
                    busy = true;
                    if server.desktop().wants_to_quit() {
                        return;
                    }
                    assert!(start.elapsed() < LIMIT, "xic never became idle");
                }
            });
            if server.desktop().wants_to_quit() {
                return;
            }
            busy |= self.read();
            if !busy {
                if self.seen.callbacks.is_empty() {
                    return;
                }
                self.frame(server);
            }
            assert!(start.elapsed() < LIMIT, "the exchange never ended");
        }
    }

    /// The next refresh: time passes and the waiting callbacks fire.
    pub fn frame(&mut self, server: &mut EventLoop) {
        server.advance(Duration::from_millis(16));
        self.answer_callbacks();
    }

    /// Delivers what is queued and returns what xic's work allocated for it,
    /// every frame it led to included.
    pub fn pump_counted(&mut self, server: &mut EventLoop) -> usize {
        let (frames, before) = (self.seen.frames.len(), self.allocated);
        self.pump(server);
        assert!(self.seen.frames.len() > frames, "no frame");
        self.allocated - before
    }

    fn read(&mut self) -> bool {
        let Some(conn) = &mut self.conn else {
            return false;
        };
        match conn.fill().unwrap() {
            Fill::Read | Fill::Full => {}
            Fill::WouldBlock => return false,
            Fill::Closed => {
                self.gone = true;
                return false;
            }
        }
        let mut conn = self.conn.take().expect("read once at a time");
        let mut replies = VecDeque::new();
        while self.rules.broke.is_none() {
            let Some(mut message) = conn.next_message().unwrap() else {
                break;
            };
            self.handle(&mut message, &mut replies);
        }
        self.conn = Some(conn);
        for reply in replies {
            self.answer(reply);
        }
        self.disconnect_if_broken();
        true
    }

    fn handle(&mut self, message: &mut Message<'_>, replies: &mut VecDeque<Reply>) {
        let (id, opcode) = (message.object, message.opcode);
        let Some((object, request)) = self.rules.admit(id, opcode, message.body) else {
            return;
        };
        let taken = self.take(object.iface, id, opcode, &mut message.args, replies);
        if let Err(error) = taken {
            let why = format!("{}.{}: {error:?}", object.iface.name(), request.name);
            self.rules
                .violate(id, wl_display::error::INVALID_METHOD, why);
        } else if matches!(request.name, "destroy" | "release") {
            self.destroyed(id, replies);
        }
    }

    /// As libwayland does: says why, and hangs up.
    fn disconnect_if_broken(&mut self) {
        let Some(broke) = self.rules.broke.clone() else {
            return;
        };
        assert!(self.lenient, "xic broke the host's rules: {broke:?}");
        self.send(|out| wl_display::ev::error(out, 1, broke.object, broke.code, &broke.why));
        self.flush();
        self.conn = None;
        self.gone = true;
    }

    fn add(&mut self, id: u32, iface: Iface) {
        self.rules.create(id, iface);
    }

    fn destroyed(&mut self, id: u32, replies: &mut VecDeque<Reply>) {
        if self.rules.destroy(id) {
            replies.push_back(Reply::Deleted(id));
        }
    }
}

enum Reply {
    Globals(u32),
    Done(u32),
    Deleted(u32),
    Seat(u32),
    /// Which clock `wp_presentation` tells times on.
    Clock(u32),
    Configure,
    Shown,
}

mod holds;
pub mod presentation;
mod requests;
pub mod sharing;
pub mod strict;

impl Host {
    fn answer(&mut self, reply: Reply) {
        match reply {
            Reply::Globals(registry) => {
                let display = self.display.refresh.map(|_| (Iface::WpPresentation, 1));
                for (name, (iface, version)) in (1..).zip(GLOBALS.into_iter().chain(display)) {
                    self.send(|out| {
                        wl_registry::ev::global(out, registry, name, iface.name(), version)
                    });
                }
            }
            Reply::Done(callback) => {
                self.send(|out| wl_callback::ev::done(out, callback, 0));
                if self.rules.destroy(callback) {
                    self.send(|out| wl_display::ev::delete_id(out, 1, callback));
                }
            }
            Reply::Deleted(id) => self.send(|out| wl_display::ev::delete_id(out, 1, id)),
            Reply::Seat(seat) => self.send(|out| wl_seat::ev::capabilities(out, seat, 3)),
            Reply::Clock(presentation) => self.bound_presentation(presentation),
            Reply::Configure => self.configure(self.size.0, self.size.1),
            Reply::Shown => {
                if self.releases {
                    let buffer = self.seen.frames.last().unwrap().0;
                    self.release(buffer);
                }
            }
        }
    }

    pub fn configure(&mut self, width: i32, height: i32) {
        self.size = (width, height);
        self.serial += 1;
        let (toplevel, shell, serial) = (self.toplevel, self.shell, self.serial);
        self.send(|out| {
            xdg_toplevel::ev::configure(out, toplevel, width, height, &[])?;
            xdg_surface::ev::configure(out, shell, serial)
        });
    }

    pub fn release(&mut self, buffer: u32) {
        self.send(|out| wl_buffer::ev::release(out, buffer));
    }

    pub fn close(&mut self) {
        let toplevel = self.toplevel;
        self.send(|out| xdg_toplevel::ev::close(out, toplevel));
    }

    pub fn ping(&mut self, serial: u32) {
        let wm_base = self.wm_base;
        self.send(|out| xdg_wm_base::ev::ping(out, wm_base, serial));
    }

    pub fn modifiers(&mut self, mask: u32) {
        let keyboard = self.keyboard;
        self.send(|out| wl_keyboard::ev::modifiers(out, keyboard, 1, mask, 0, 0, 0));
    }

    pub fn key(&mut self, code: u32) {
        let keyboard = self.keyboard;
        self.send(|out| {
            wl_keyboard::ev::key(out, keyboard, 1, 0, code, 1)?;
            wl_keyboard::ev::key(out, keyboard, 2, 0, code, 0)
        });
    }

    /// Presses or releases one key.
    pub fn press(&mut self, code: u32, down: bool) {
        let keyboard = self.keyboard;
        self.send(|out| wl_keyboard::ev::key(out, keyboard, 3, 0, code, u32::from(down)));
    }

    pub fn repeat_info(&mut self, rate: i32, delay: i32) {
        let keyboard = self.keyboard;
        self.send(|out| wl_keyboard::ev::repeat_info(out, keyboard, rate, delay));
    }

    pub fn leave_keyboard(&mut self) {
        let (keyboard, surface) = (self.keyboard, self.surface);
        self.send(|out| wl_keyboard::ev::leave(out, keyboard, 4, surface));
    }

    pub fn motion(&mut self, x: i32, y: i32) {
        let pointer = self.pointer;
        self.send(|out| wl_pointer::ev::motion(out, pointer, 0, Fixed(x * 256), Fixed(y * 256)));
    }

    pub fn leave_pointer(&mut self) {
        let (pointer, surface) = (self.pointer, self.surface);
        self.send(|out| wl_pointer::ev::leave(out, pointer, 8, surface));
    }

    pub fn keymap(&mut self) {
        let keyboard = self.keyboard;
        let fd: OwnedFd = File::open("/dev/null").unwrap().into();
        self.send(|out| wl_keyboard::ev::keymap(out, keyboard, 1, fd, 0));
    }

    pub fn enter_pointer(&mut self) {
        let (pointer, surface) = (self.pointer, self.surface);
        self.send(|out| wl_pointer::ev::enter(out, pointer, 7, surface, Fixed(0), Fixed(0)));
    }

    /// A scroll of fingers down the pad, in a frame, and then their lift.
    pub fn scroll_by_finger(&mut self, value: i32) {
        let pointer = self.pointer;
        for stop in [false, true] {
            let by = wl_pointer::axis_source::FINGER;
            self.send(|out| wl_pointer::ev::axis_source(out, pointer, by));
            match stop {
                true => self.send(|out| wl_pointer::ev::axis_stop(out, pointer, 2, 0)),
                false => self.scroll(value),
            }
            self.send(|out| wl_pointer::ev::frame(out, pointer));
        }
    }

    pub fn scroll(&mut self, value: i32) {
        let pointer = self.pointer;
        self.send(|out| wl_pointer::ev::axis(out, pointer, 1, 0, Fixed(value * 256)));
    }

    /// The colour at a point of the last committed frame.
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        let id = self.seen.frames.last().expect("no frame").0;
        let buffer = self.buffers.iter().rfind(|b| b.0 == id).unwrap().1;
        assert!(x < buffer.width && y < buffer.height);
        let at = buffer.offset + (y * buffer.width + x) * 4;
        let mut bytes = [0; 4];
        let pool = self.pool.as_ref().unwrap();
        pool.read_exact_at(&mut bytes, at as u64).unwrap();
        u32::from_ne_bytes(bytes)
    }
}
