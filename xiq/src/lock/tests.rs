//! The lock screen as monitors come and go, against a fake compositor on the
//! other end of a socket pair, speaking the wire format by hand.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use wayland_client::globals::registry_queue_init;
use wayland_client::{Connection, EventQueue};

use super::*;

const REGISTRY: u32 = 2;
const CALLBACK: u32 = 3;
const SIZE: (u32, u32) = (640, 360);

fn message(object: u32, opcode: u16, body: &[u8]) -> Vec<u8> {
    let word = (8 + body.len() as u32) << 16 | u32::from(opcode);
    [&object.to_ne_bytes()[..], &word.to_ne_bytes(), body].concat()
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

fn global(name: u32, interface: &str) -> Vec<u8> {
    let mut text = interface.as_bytes().to_vec();
    text.resize(text.len() + 4 - text.len() % 4, 0);
    let length = interface.len() as u32 + 1;
    message(REGISTRY, 0, &[&words(&[name, length])[..], &text, &words(&[1])].concat())
}

/// A request of the locker's: whose, which and its first word.
type Request = (u32, u16, Option<u32>);

struct Fake {
    server: UnixStream,
    conn: Connection,
    queue: EventQueue<State>,
    st: State,
}

impl Fake {
    /// The locker, having asked to lock a compositor with outputs `outputs`.
    fn locking(outputs: &[u32]) -> Self {
        let (ours, mut server) = UnixStream::pair().unwrap();
        let mut hello = global(1, "wl_compositor");
        hello.extend(global(2, "wl_shm"));
        hello.extend(global(3, "ext_session_lock_manager_v1"));
        hello.extend(outputs.iter().flat_map(|&name| global(name, "wl_output")));
        hello.extend(message(CALLBACK, 0, &words(&[0])));
        server.write_all(&hello).unwrap();
        server.set_nonblocking(true).unwrap();
        let conn = Connection::from_socket(ours).unwrap();
        let (found, queue) = registry_queue_init::<State>(&conn).unwrap();
        let mut st = State::new(Secret::new().unwrap(), crate::widgets::tests::fonts());
        let qh = queue.handle();
        for g in found.contents().clone_list() {
            st.bind(found.registry(), g.name, &g.interface, g.version, &qh);
        }
        assert!(st.ask_lock(&qh));
        Fake { server, conn, queue, st }
    }

    fn hears(&mut self, events: Vec<u8>) {
        self.server.write_all(&events).unwrap();
        // All of it is there already: one read, never a wait.
        if let Some(guard) = self.queue.prepare_read() {
            guard.read().unwrap();
        }
        self.queue.dispatch_pending(&mut self.st).unwrap();
    }

    fn sent(&mut self) -> Vec<Request> {
        self.conn.flush().unwrap();
        let mut bytes = Vec::new();
        let _ = self.server.read_to_end(&mut bytes);
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_ne_bytes(b.try_into().unwrap()));
        let (mut at, mut out) = (0, Vec::new());
        while let (Some(object), Some(head)) = (word(at), word(at + 4)) {
            let length = (head >> 16) as usize;
            out.push((object, head as u16, word(at + 8).filter(|_| length > 8)));
            at += length;
        }
        out
    }

    fn lock_surface(&self, global: u32) -> u32 {
        let s = self.st.screens.iter().find(|s| s.global == global).unwrap();
        s.lock_surface.as_ref().unwrap().id().protocol_id()
    }

    /// The compositor sizes the lock surface of output `global`; it is drawn.
    fn configure(&mut self, global: u32) {
        let object = self.lock_surface(global);
        self.hears(message(object, 0, &words(&[1, SIZE.0, SIZE.1])));
        let qh = self.queue.handle();
        self.st.render(&qh);
    }

    /// Whether the last picture of output `global` has the password box on
    /// it: something over the bare background in the middle of its place.
    fn box_on(&self, global: u32) -> bool {
        let s = self.st.screens.iter().find(|s| s.global == global).unwrap();
        let Some(pool) = &s.pool else { return false };
        let (w, h) = SIZE;
        let slot = usize::from(pool.busy[1]);
        let y = (h as f32 * 0.56) as u32;
        (y..y + h * 58 / 1080).any(|y| {
            let at = (y * w + w / 2) as usize;
            let byte = (slot * (w * h) as usize + at) * 4;
            u32::from_ne_bytes(pool.map[byte..byte + 4].try_into().unwrap()) != s.bg[at]
        })
    }
}

#[test]
fn every_monitor_has_the_password_box() {
    let mut fake = Fake::locking(&[7, 8]);
    for global in [7, 8] {
        fake.configure(global);
        assert!(fake.box_on(global), "output {global}");
    }
    fake.st.on_key(Key::Text("a".into()));
    assert!(fake.st.screens.iter().all(|s| s.dirty), "and each shows what is typed");
}

#[test]
fn a_monitor_gone_while_locked_takes_its_surfaces_and_the_next_has_the_box() {
    let mut fake = Fake::locking(&[7, 8]);
    fake.configure(7);
    fake.configure(8);
    let gone = fake.lock_surface(7);
    fake.st.ptr = Some((7, 1.0, 1.0));
    fake.sent();
    fake.hears(message(REGISTRY, 1, &words(&[7])));
    assert_eq!(fake.st.screens.iter().map(|s| s.global).collect::<Vec<_>>(), [8]);
    assert_eq!(fake.st.ptr, None);
    let sent = fake.sent();
    assert!(sent.contains(&(gone, 0, None)), "its lock surface is destroyed: {sent:?}");
    assert!(fake.st.lock.is_some() && !fake.st.unlock);

    fake.hears(global(9, "wl_output"));
    fake.configure(9);
    assert!(fake.box_on(9) && fake.box_on(8));
}
