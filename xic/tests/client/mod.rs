//! A scripted test client on the generated code, and the Scenario DSL. The
//! server runs in the same thread: nothing sleeps, and a wait that cannot be
//! satisfied fails as soon as both sides are quiet.
#![allow(dead_code, unused_imports)] // each test crate uses its own part

mod scenario;
mod surface;

use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::{Iface, wl_buffer, wl_callback, wl_display, wl_fixes, wl_registry, wl_shm};
use xic::event_loop::EventLoop;
use xic::server::ClientId;

pub use scenario::Scenario;
pub use surface::{Graphics, pool_file};

/// The hard limit on every wait.
pub const LIMIT: Duration = Duration::from_secs(2);

/// An event the client received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Global {
        name: u32,
        interface: String,
        version: u32,
    },
    Done(u32),
    Deleted(u32),
    /// A pixel format `wl_shm` offers.
    Format(u32),
    /// The buffer object given back.
    Released(u32),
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
}

impl TestClient {
    pub fn connect(server: &mut EventLoop) -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let id = server.connect(theirs).unwrap();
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
        }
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
            let iface = self.objects[message.object as usize].unwrap();
            let (opcode, args) = (message.opcode, &mut message.args);
            let seen = match iface {
                Iface::WlDisplay => match wl_display::Event::parse(opcode, args).unwrap() {
                    wl_display::Event::DeleteId { id } => {
                        self.ids.release(id).unwrap();
                        Seen::Deleted(id)
                    }
                    wl_display::Event::Error {
                        object_id, code, ..
                    } => Seen::Error {
                        object: object_id,
                        code,
                    },
                },
                Iface::WlRegistry => match wl_registry::Event::parse(opcode, args).unwrap() {
                    wl_registry::Event::Global {
                        name,
                        interface,
                        version,
                    } => Seen::Global {
                        name,
                        interface: interface.to_owned(),
                        version,
                    },
                    wl_registry::Event::GlobalRemove { .. } => panic!("global_remove"),
                },
                Iface::WlCallback => {
                    wl_callback::Event::parse(opcode, args).unwrap();
                    Seen::Done(message.object)
                }
                Iface::WlShm => match wl_shm::Event::parse(opcode, args).unwrap() {
                    wl_shm::Event::Format { format } => Seen::Format(format),
                },
                Iface::WlBuffer => {
                    wl_buffer::Event::parse(opcode, args).unwrap();
                    Seen::Released(message.object)
                }
                other => panic!("event from {}", other.name()),
            };
            self.seen.push(seen);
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
