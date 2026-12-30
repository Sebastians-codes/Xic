//! A scripted test client on the generated code, and the Scenario DSL. The
//! server runs in the same thread: nothing sleeps, and a wait that cannot be
//! satisfied fails as soon as both sides are quiet.
#![allow(dead_code, unused_imports)] // each test crate uses its own part

mod capture;
mod events;
mod extra;
mod gestures;
mod holds;
mod idle;
mod input;
mod ipc;
mod layer;
mod lock;
mod outputs;
mod power;
mod scenario;
#[path = "../../src/scratch.rs"]
mod scratch;
mod shell;
mod surface;

use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::{Iface, wl_display, wl_fixes, wl_registry};
use xic::event_loop::EventLoop;
use xic::server::{ClientId, SERVER_ID};

pub use capture::{Capture, Heard};
pub use scenario::Scenario;
pub use scratch::Scratch;
pub use shell::{HEIGHT, Shell, Window, screen};
pub use surface::{Graphics, pool_file};

/// A directory of this test's own, gone when it is dropped.
pub fn scratch(name: &str) -> Scratch {
    let parent = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    Scratch::under(parent, name)
}

/// The hard limit on every wait.
pub const LIMIT: Duration = Duration::from_secs(2);

/// An event the client received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// The answers to `xic_press_drag_v1.start_drag`.
    DragStarted,
    DragRefused,
    /// The background effects that can be had, as a bit set.
    Effects(u32),
    Global {
        name: u32,
        interface: String,
        version: u32,
    },
    Done(u32),
    Deleted(u32),
    /// A pixel format `wl_shm` offers.
    Format(u32),
    /// A constraint or inhibitor said it is in force, or no longer.
    Hold(u32, bool),
    /// Relative motion: x, y and x as the device said.
    Relative([i32; 3]),
    /// A format and modifier told on binding dmabufs.
    Modifier(u32, u64),
    /// Dmabuf feedback: the table, a device, the entries of a tranche.
    Table(Vec<(u32, u64)>),
    MainDevice(u64),
    Tranche(Vec<u16>),
    FeedbackDone,
    /// A buffer the server made from params.
    Made(u32),
    Refused,
    /// The buffer object given back.
    Released(u32),
    GlobalRemoved(u32),
    Ping(u32),
    /// An `xdg_surface.configure`.
    Configured {
        object: u32,
        serial: u32,
    },
    /// An `xdg_toplevel.configure`.
    Shape {
        object: u32,
        size: (i32, i32),
        states: Vec<u32>,
    },
    CloseAsked(u32),
    Placed {
        object: u32,
        at: [i32; 4],
    },
    PopupDone(u32),
    Repositioned(u32),
    Decoration(u32),
    Capabilities(u32),
    Keymap {
        format: u32,
        size: u32,
    },
    Entered {
        keyboard: u32,
        surface: u32,
    },
    Left {
        keyboard: u32,
        surface: u32,
    },
    /// Where an output is among them all.
    Geometry(i32, i32),
    /// The whole scale a `wl_output` told.
    OutputScale(i32),
    LogicalPosition(i32, i32),
    LogicalSize(i32, i32),
    /// A surface came onto the monitor bound as `output`, or left it.
    Onto {
        surface: u32,
        output: u32,
        entered: bool,
    },
    Mode {
        output: u32,
        size: (i32, i32),
        refresh: i32,
    },
    Key {
        key: u32,
        pressed: bool,
    },
    Modifiers([u32; 4]),
    Repeat(i32, i32),
    /// The pointer came onto a surface, at a point of it.
    Pointed {
        surface: u32,
        at: (i32, i32),
    },
    Unpointed(u32),
    Motion(i32, i32),
    Button {
        code: u32,
        pressed: bool,
        serial: u32,
    },
    Axis {
        horizontal: bool,
        value: i32,
    },
    /// A swipe or a pinch of the touchpad began on a surface.
    GestureBegin {
        object: u32,
        surface: u32,
        fingers: u32,
    },
    /// Its next step; a swipe says nothing of scale or turning.
    GestureUpdate {
        object: u32,
        by: (i32, i32),
        scale: i32,
    },
    GestureEnd {
        object: u32,
        cancelled: bool,
    },
    /// A wheel's turn in 120ths of a click, of the scroll that follows.
    Clicks(i32),
    /// What scrolls, as `wl_pointer.axis_source`.
    Source(u32),
    /// Nothing scrolls that way any more.
    Stopped {
        horizontal: bool,
    },
    /// A type the selection's offer has.
    Offered {
        offer: u32,
        kind: String,
    },
    Selection(Option<u32>),
    Primary(Option<u32>),
    /// The server named a new offer.
    Introduced(u32, Iface),
    DragEnter {
        surface: u32,
        at: (i32, i32),
        offer: Option<u32>,
    },
    DragMotion(i32, i32),
    DragLeave,
    Dropped,
    SourceActions(u32),
    /// The agreed drag action, told to an offer or a source.
    Action(u32, u32),
    Target(Option<String>),
    Performed(u32),
    Finished(u32),
    Clock(u32),
    /// The feedback, and when and at which refresh it says it was shown.
    Presented(u32, Duration, u32),
    Discarded(u32),
    /// A session lock was granted, or never will be.
    Locked(u32),
    NotLocked(u32),
    /// A lock or layer surface's configure.
    Cover {
        object: u32,
        serial: u32,
        size: (i32, i32),
    },
    /// What xic's shell is told: a workspace, a window at a workspace with
    /// its state, and so on.
    Workspace {
        number: u32,
        name: String,
        state: u32,
    },
    Window {
        number: u32,
        at: (u32, u32),
        name: String,
    },
    WindowClosed(u32),
    FocusedOutput(String),
    ShellDone,
    Dumped(String),
    /// What `zwlr_output_manager_v1` and its objects said.
    Arranged(u32),
    Head(u32, &'static str, String),
    HeadGone(u32),
    CurrentMode(u32),
    ModeSize(u32, (i32, i32)),
    Judged(&'static str),
    /// A setting the shell protocol told of.
    Setting {
        name: String,
        value: String,
        shape: String,
    },
    SetRefused(String),
    /// An output whose modes follow: width, height, rate and `mode_state`.
    ShellModes(String),
    ShellMode([i32; 3], u32),
    SettingDefault {
        name: String,
        value: String,
    },
    /// Where Alt+Tab's cards are, and a place for a title.
    Cards {
        output: String,
        chosen: u32,
    },
    /// The shell protocol said where a floating window lies.
    Place {
        window: u32,
        at: (i32, i32, i32, i32),
    },
    Titlebar(u32, (i32, i32)),
    Card {
        window: u32,
        at: (i32, i32, i32, i32),
    },
    /// The shell protocol said whether the screen is locked.
    ShellLocked(u32),
    /// The shell protocol said whether notifications are to stay quiet.
    ShellQuiet(u32),
    ShellRecording(u32, u32),
    ShellKey(String),
    /// The shell is to write what the user is asked to record, and one text.
    Choice(String),
    Label {
        what: (u32, u32, String),
        at: (i32, i32, i32, i32),
    },
    Scale(u32),
    Token(String),
    /// An exported window's handle, and an import whose window is gone.
    Handle(String),
    ForeignGone(u32),
    Cancelled(u32),
    /// What a screen capture's session or frame said.
    Capture(u32, Heard),
    /// Asked to write what was copied into the next descriptor.
    Send {
        source: u32,
        kind: String,
    },
    Error {
        object: u32,
        code: u32,
    },
}

/// Runs the server until it has nothing left to do.
pub fn settle(server: &mut EventLoop) {
    let start = Instant::now();
    while server.turn(Some(Duration::ZERO)).unwrap() > 0 {
        assert!(start.elapsed() < LIMIT, "the server never became idle");
    }
}

pub struct TestClient {
    /// Who the server takes it for.
    pub id: ClientId,
    pub conn: Conn,
    ids: Ids,
    /// The interface of each object, by id.
    objects: Vec<Option<Iface>>,
    pub seen: Vec<Seen>,
    pub closed: bool,
    pub registry: u32,
    /// Descriptors that came with `Send`, in order.
    pub fds: Vec<std::os::fd::OwnedFd>,
    /// The serial of the latest keyboard enter or key.
    pub serial: u32,
    /// The same for the pointer's enter or button.
    pub pointer_serial: u32,
    pub timed: input::Timed,
    /// The objects the server named.
    offers: Vec<(u32, Iface)>,
}

impl TestClient {
    pub fn connect(server: &mut EventLoop) -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let id = server.connect(theirs).unwrap();
        Self::over(ours, id)
    }

    pub fn connect_trusted(server: &mut EventLoop) -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let id = server.connect_trusted(theirs).unwrap();
        Self::over(ours, id)
    }

    /// The client's end of a socket the server knows as `id`.
    pub fn over(socket: UnixStream, id: ClientId) -> Self {
        TestClient {
            id,
            conn: Conn::new(socket, 1 << 20).unwrap(),
            ids: Ids::client(),
            objects: vec![None, Some(Iface::WlDisplay)],
            seen: Vec::new(),
            closed: false,
            registry: 0,
            fds: Vec::new(),
            serial: 0,
            pointer_serial: 0,
            timed: input::Timed::default(),
            offers: Vec::new(),
        }
    }

    /// The latest object of `iface` the server named.
    pub fn introduced(&self, iface: Iface) -> u32 {
        let found = self.offers.iter().rev().find(|o| o.1 == iface);
        found.expect("introduced").0
    }

    pub fn new_object(&mut self, iface: Iface) -> u32 {
        let id = self.ids.allocate().unwrap();
        self.objects
            .resize(self.objects.len().max(id as usize + 1), None);
        self.objects[id as usize] = Some(iface);
        id
    }

    pub fn send(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) {
        self.conn.send(write).unwrap();
    }

    pub fn sync(&mut self) -> u32 {
        let callback = self.new_object(Iface::WlCallback);
        self.send(|out| wl_display::req::sync(out, 1, callback));
        callback
    }

    pub fn get_registry(&mut self) -> u32 {
        let registry = self.new_object(Iface::WlRegistry);
        self.send(|out| wl_display::req::get_registry(out, 1, registry));
        self.registry = registry;
        registry
    }

    /// The registry name and version of a global it has announced.
    pub fn global(&self, wanted: &str) -> Option<(u32, u32)> {
        self.seen.iter().find_map(|seen| match seen {
            Seen::Global {
                name,
                interface,
                version,
            } if interface == wanted => Some((*name, *version)),
            _ => None,
        })
    }

    pub fn bind(&mut self, name: u32, interface: &str, version: u32) -> u32 {
        let iface = Iface::from_name(interface).unwrap();
        let id = self.new_object(iface);
        let new = NewId {
            interface,
            version,
            id,
        };
        let registry = self.registry;
        self.send(|out| wl_registry::req::bind(out, registry, name, new));
        id
    }

    pub fn destroy_fixes(&mut self, fixes: u32) {
        self.send(|out| wl_fixes::req::destroy(out, fixes));
    }

    /// Sends what is queued, lets the server work and reads its answers,
    /// until nothing moves any more.
    pub fn pump(&mut self, server: &mut EventLoop) {
        let start = Instant::now();
        loop {
            // A server that hung up makes writing fail; reading tells us.
            let _ = self.conn.flush();
            settle(server);
            if !self.receive() {
                return;
            }
            assert!(start.elapsed() < LIMIT, "the exchange never ended");
        }
    }

    /// Reads once; whether anything arrived.
    /// Reads what the server has already written, giving it no turn: what
    /// a client sees while the loop sleeps.
    pub fn read_written(&mut self) {
        let _ = self.conn.flush();
        while self.receive() {}
    }

    fn receive(&mut self) -> bool {
        if self.closed {
            return false;
        }
        match self.conn.fill().unwrap() {
            Fill::Read | Fill::Full => {}
            Fill::WouldBlock => return false,
            Fill::Closed => self.closed = true,
        }
        while let Some(mut message) = self.conn.next_message().unwrap() {
            let object = message.object;
            let iface = match object {
                SERVER_ID.. if self.seen.contains(&Seen::Made(object)) => Iface::WlBuffer,
                SERVER_ID.. => self.offers.iter().rev().find(|o| o.0 == object).unwrap().1,
                _ => self.objects[object as usize].unwrap(),
            };
            let typed = matches!((iface, message.opcode), (Iface::WlKeyboard, 1 | 3));
            if let Some(serial) = message.body.first_chunk().filter(|_| typed) {
                self.serial = u32::from_ne_bytes(*serial);
            }
            let pointed = matches!((iface, message.opcode), (Iface::WlPointer, 0 | 3));
            if let Some(serial) = message.body.first_chunk().filter(|_| pointed) {
                self.pointer_serial = u32::from_ne_bytes(*serial);
            }
            self.timed.note(iface, message.opcode, message.body);
            let seen = match iface {
                Iface::WlDataSource => input::source(object, &mut message, &mut self.fds),
                Iface::ExtDataControlDeviceV1
                | Iface::ExtDataControlSourceV1
                | Iface::ExtDataControlOfferV1 => {
                    input::control(iface, object, &mut message, &mut self.fds)
                }
                _ => events::parse(iface, object, message.opcode, &mut message.args),
            };
            if let Some(Seen::Deleted(id)) = seen {
                self.ids.release(id).unwrap();
            }
            if let Some(Seen::Introduced(id, iface)) = seen {
                self.offers.push((id, iface));
            }
            self.seen.extend(seen);
        }
        true
    }

    /// A sync round trip: panics unless the server answers it.
    pub fn roundtrip(&mut self, server: &mut EventLoop) {
        let callback = self.sync();
        self.pump(server);
        assert!(
            self.seen.contains(&Seen::Done(callback)),
            "no answer to sync: {:?}",
            self.seen
        );
    }

    pub fn error(&self) -> Option<(u32, u32)> {
        self.seen.iter().find_map(|seen| match seen {
            Seen::Error { object, code } => Some((*object, *code)),
            _ => None,
        })
    }
}
