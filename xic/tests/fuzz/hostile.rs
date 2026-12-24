//! One session: a server, a well-behaved client, and clients that do as the
//! dice say among input and time passing.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use layout::{Rect, Size};
use wire::codec::Out;
use wire::proto::xdg_wm_base;
use xic::backend::Event;
use xic::backend::fence::Fake;
use xic::event_loop::{EventLoop, Input};
use xic::render::cpu::Canvas;
use xic::server::{ClientId, Object, Settings};

use crate::client::{Seen, Shell, TestClient, settle};
use crate::dice::Dice;
use crate::sharing::{NODE, offered};
use crate::types::Types;
use crate::watchdog::Watchdog;

/// Small, so that drawing it costs little.
const SCREEN: Size = Size { w: 320, h: 200 };
/// How many things happen in a session.
const STEPS: u32 = 600;

/// The client that does as it should, and must be served all along.
pub struct Good {
    client: TestClient,
    shell: Shell,
}

impl Good {
    fn new(server: &mut EventLoop) -> Self {
        let mut client = TestClient::connect(server);
        client.get_registry();
        client.roundtrip(server);
        let shell = client.shell();
        client.open_window(server, shell);
        Good { client, shell }
    }

    /// A round trip, and every ping heard answered: one that is silent for
    /// long is rightly taken for hung.
    fn answers(&mut self, server: &mut EventLoop, seed: u64) {
        self.client.pump(server);
        let base = self.shell.base;
        let pings: Vec<u32> = self
            .client
            .seen
            .iter()
            .filter_map(|s| match s {
                Seen::Ping(serial) => Some(*serial),
                _ => None,
            })
            .collect();
        for serial in pings {
            self.client
                .send(|out| xdg_wm_base::req::pong(out, base, serial));
        }
        self.client.roundtrip(server);
        assert!(self.client.error().is_none(), "seed {seed}");
        // Its own list would grow for ever.
        self.client
            .seen
            .retain(|s| matches!(s, Seen::Global { .. }));
    }
}

/// A client that does as the dice say.
pub struct Hostile {
    pub id: ClientId,
    /// Its end of the socket, read so that the server is not held up.
    socket: UnixStream,
    /// The globals it was told of.
    pub globals: Vec<(u32, String, u32)>,
}

pub struct Session {
    pub dice: Dice,
    pub server: EventLoop,
    fences: Fake,
    /// Files handed over, to start and end writes to and signal.
    pub files: Vec<OwnedFd>,
    pub hostile: Vec<Hostile>,
    now: Duration,
    pub types: Types,
}

/// Binds every global there is, as a client that means to misuse them all.
fn newcomer(server: &mut EventLoop, dice: &mut Dice) -> Hostile {
    let (ours, theirs) = UnixStream::pair().expect("a socket");
    let kept = ours.try_clone().expect("a socket");
    let id = match dice.one_in(3) {
        true => server.connect_trusted(theirs),
        false => server.connect(theirs),
    };
    let id = id.expect("taken");
    let mut client = TestClient::over(ours, id);
    client.get_registry();
    client.pump(server);
    // Most start as a program with a window does: deeper from the first step.
    if !dice.one_in(4) {
        let shell = client.shell();
        client.keyboard(shell);
        client.pointer(shell);
        client.open_window(server, shell);
    }
    let globals: Vec<(u32, String, u32)> = client
        .seen
        .iter()
        .filter_map(|seen| match seen {
            Seen::Global {
                name,
                interface,
                version,
            } => Some((*name, interface.clone(), *version)),
            _ => None,
        })
        .collect();
    for (name, interface, version) in &globals {
        if dice.one_in(12) {
            continue;
        }
        let version = match dice.one_in(6) {
            true => 1 + dice.below(u64::from(*version)) as u32,
            false => *version,
        };
        client.bind(*name, interface, version);
    }
    client.pump(server);
    kept.set_nonblocking(true).expect("nonblocking");
    Hostile {
        id,
        socket: kept,
        globals,
    }
}

impl Session {
    fn new(seed: u64) -> Self {
        let mut server = EventLoop::headless(Settings::default());
        server.input(Input::Backend(Event::Resized(SCREEN)));
        server.offer_dmabuf(NODE, offered());
        let fences = Fake::default();
        server.use_fences(fences.clone());
        server.use_system_randomness().expect("randomness");
        Session {
            dice: Dice::new(seed),
            server,
            fences,
            files: Vec::new(),
            hostile: Vec::new(),
            now: Duration::from_secs(1),
            types: Types::read(),
        }
    }

    pub fn objects(&self, id: ClientId) -> Vec<(u32, Object)> {
        let client = self.server.server().client(id);
        client.map_or_else(Vec::new, |c| c.objects.iter().collect())
    }

    /// Something the user, the display or the clock does.
    fn happening(&mut self) {
        let at = |dice: &mut Dice| dice.below(400) as i32 - 40;
        let event = match self.dice.below(9) {
            0 | 1 => Event::Pointer {
                x: at(&mut self.dice),
                y: at(&mut self.dice),
            },
            2 => Event::Button {
                code: 0x110 + self.dice.below(3) as u32,
                pressed: !self.dice.one_in(2),
            },
            // Keys, Mod and the letters bound with it among them.
            3 | 4 => Event::Key {
                code: self.dice.of(&[1, 16, 17, 28, 30, 33, 35, 42, 57, 125]),
                pressed: !self.dice.one_in(3),
            },
            5 => Event::Modifiers(self.dice.of(&[0, 1, 0x40, 0x41, 0x48])),
            6 => Event::Axis {
                horizontal: self.dice.one_in(2),
                value: self.dice.below(8000) as i32 - 4000,
                v120: self.dice.of(&[0, 120, -120]),
                finger: self.dice.one_in(3),
            },
            7 => Event::AxisStop,
            _ => Event::Frame,
        };
        self.server.input(Input::Backend(event));
    }

    /// Time passes, or something waited for happens; true if the clock moved.
    fn passing(&mut self) -> bool {
        let mut moved = false;
        match self.dice.below(5) {
            0 => {
                self.now += Duration::from_millis(self.dice.of(&[1, 7, 400, 20_000]));
                self.server.input(Input::Clock(self.now));
                self.server.input(Input::Due);
                moved = true;
            }
            1 => self.server.frame(),
            2 | 3 if !self.files.is_empty() => {
                let pick = self.dice.below(self.files.len() as u64) as usize;
                let file = &self.files[pick];
                // Of a file that is no timeline or buffer, nothing is lost.
                let _ = match self.dice.below(3) {
                    0 => self.fences.start(file),
                    1 => self.fences.finish(file),
                    _ => self.fences.signal(file, u64::from(self.dice.small())),
                };
            }
            _ => settle(&mut self.server),
        }
        moved
    }

    /// Draws what the monitor shows, reading clients' pixels as a display
    /// would: their sizes, crops and transforms meet the renderer here.
    fn draw(&mut self) {
        self.server.with_pixels(|scene, pixels| {
            let size = scene.size;
            let mut buffer = vec![0; (size.w.max(0) * size.h.max(0)) as usize];
            let mut canvas = Canvas {
                pixels: &mut buffer,
                size,
            };
            canvas.draw(scene, &[Rect::new(0, 0, size.w, size.h)], pixels);
        });
    }

    /// Reads and discards what the server sent, descriptors and all.
    fn drain(&mut self) {
        for client in &mut self.hostile {
            // Now and then one is left unread, as a hung program is.
            if self.dice.one_in(3) {
                continue;
            }
            let mut sink = [0; 16 * 1024];
            while client.socket.read(&mut sink).is_ok_and(|read| read > 0) {}
        }
    }

    /// One thing happens; true if the clock moved.
    fn step(&mut self) -> bool {
        let mut moved = false;
        let alive = |s: &EventLoop, id| s.server().client(id).is_some();
        let server = &self.server;
        self.hostile.retain(|h| alive(server, h.id));
        if self.hostile.len() < 2 || (self.hostile.len() < 4 && self.dice.one_in(40)) {
            let newcomer = newcomer(&mut self.server, &mut self.dice);
            self.hostile.push(newcomer);
        }
        let at = self.dice.below(self.hostile.len() as u64) as usize;
        match self.dice.below(100) {
            0..72 => {
                // One at a time mostly, so that the next knows what this
                // one made; some together, as they come off a socket.
                let together = match self.dice.one_in(10) {
                    true => 2 + self.dice.below(5),
                    false => 1,
                };
                let mut out = Out::default();
                for _ in 0..together {
                    self.request(at, &mut out);
                }
                self.deliver(at, out);
            }
            72..86 => self.happening(),
            86..96 => moved = self.passing(),
            96..98 => self.draw(),
            98 => self.drain(),
            // Gone without a word, perhaps in the middle of a message.
            _ => {
                let gone = self.hostile.swap_remove(at);
                self.server.input(Input::Gone(gone.id));
            }
        }
        // Now and then it speaks up unasked too.
        moved || self.dice.one_in(50)
    }
}

/// A session of `seed`: panics if the server fails its well-behaved client.
pub fn session(seed: u64, watchdog: &Watchdog) {
    let mut session = Session::new(seed);
    let mut good = Good::new(&mut session.server);
    for _ in 0..STEPS {
        // Before time can pass again: what it was asked meanwhile.
        if session.step() {
            good.answers(&mut session.server, seed);
        }
        watchdog.step(seed);
    }
    for client in std::mem::take(&mut session.hostile) {
        session.server.input(Input::Gone(client.id));
    }
    good.answers(&mut session.server, seed);
    assert_eq!(session.server.server().clients().count(), 1, "seed {seed}");
}
