//! What a hostile client sends: requests to its own objects with arguments
//! mostly fitting, sometimes wrong, huge or missing.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use wire::codec::{Body, Error, Out};
use wire::desc::Kind;
use wire::proto::{Iface, wl_registry};
use xic::event_loop::Input;
use xic::server::Object;

use crate::client::pool_file;
use crate::hostile::Session;

const WORDS: [&str; 14] = [
    "",
    "a",
    "text/plain;charset=utf-8",
    "text/uri-list",
    "wl_surface",
    "wl_compositor",
    "xic",
    "eDP-1",
    "nested",
    "gaps",
    "blur",
    "-1",
    "99999999999999999999",
    "ünï\u{202e}",
];

impl Session {
    /// A descriptor, of the kind expected or of another.
    fn descriptor(&mut self) -> OwnedFd {
        let fd: OwnedFd = match self.dice.below(8) {
            0 => UnixStream::pair().expect("a socket").0.into(),
            1 => std::fs::File::open("/dev/null").expect("null").into(),
            2 => std::fs::File::open("/").expect("a directory").into(),
            3 => pool_file(0),
            4 => pool_file(self.dice.below(64)),
            // Sparse: a great length that costs nothing.
            5 => pool_file(1 << 31),
            _ => pool_file(1 << 16),
        };
        if self.dice.one_in(4) && self.files.len() < 24 {
            self.files.push(fd.try_clone().expect("a copy"));
        }
        fd
    }

    /// An object to name: mostly one of the interface wanted.
    fn named(&mut self, wanted: Option<&str>, objects: &[(u32, Object)]) -> u32 {
        let fitting: Vec<u32> = objects
            .iter()
            .filter(|o| wanted.is_some_and(|w| o.1.iface.name() == w))
            .map(|o| o.0)
            .collect();
        match self.dice.below(24) {
            0 => 0,
            1 => self.dice.number(),
            2 => self.dice.of(objects).0,
            _ if fitting.is_empty() => self.dice.of(objects).0,
            _ => self.dice.of(&fitting),
        }
    }

    /// One argument of a request, by its kind.
    fn argument(
        &mut self,
        (kind, wanted): (Kind, Option<&str>),
        objects: &[(u32, Object)],
        body: &mut Body<'_>,
    ) -> Result<(), Error> {
        match kind {
            Kind::Int | Kind::Uint | Kind::Fixed => {
                let value = self.dice.small();
                body.uint(value)
            }
            Kind::Object => {
                let id = self.named(wanted, objects);
                body.uint(id)
            }
            Kind::NewId => {
                let id = self.fresh(objects);
                body.uint(id)
            }
            Kind::AnyNewId => {
                let name = self.dice.of(&WORDS);
                body.string(name)?;
                body.uint(self.dice.small())?;
                let id = self.fresh(objects);
                body.uint(id)
            }
            Kind::String => self.text(body),
            Kind::Array => {
                let length = self.dice.below(40) as usize;
                let bytes: Vec<u8> = (0..length).map(|_| self.dice.small() as u8).collect();
                body.array(&bytes)
            }
            Kind::Fd => match self.dice.one_in(60) {
                true => Ok(()),
                false => {
                    let fd = self.descriptor();
                    body.fd(fd)
                }
            },
        }
    }

    /// A string: sensible, empty, long, or not one at all.
    fn text(&mut self, body: &mut Body<'_>) -> Result<(), Error> {
        match self.dice.below(40) {
            0 => body.uint(0),
            1 => body.string(&"x".repeat(self.dice.below(3900) as usize)),
            // No NUL, a NUL inside, no UTF-8, or a length beyond the body.
            2 => body.array(b"abcd"),
            3 => body.array(b"a\0b\0"),
            4 => body.array(&[0xff, 0xfe, 0]),
            5 => body.uint(self.dice.number()),
            _ => body.string(self.dice.of(&WORDS[1..])),
        }
    }

    /// The id a new object is to have: mostly one the server takes.
    fn fresh(&mut self, objects: &[(u32, Object)]) -> u32 {
        if self.dice.one_in(30) {
            return self.dice.number();
        }
        let free = (2..).find(|id| objects.iter().all(|o| o.0 != *id));
        free.unwrap_or(2)
    }

    /// Whether the client has an object of each interface the request names.
    fn possible(&self, iface: Iface, opcode: u16, objects: &[(u32, Object)]) -> bool {
        let signature = iface.requests().get(usize::from(opcode));
        let args = signature.map_or(0, |s| s.args.len());
        (0..args).all(|at| {
            let wanted = self.types.of(iface.name(), opcode, at);
            wanted.is_none_or(|w| objects.iter().any(|o| o.1.iface.name() == w))
        })
    }

    /// One request to one of the client's objects, mostly well formed.
    pub fn request(&mut self, at: usize, out: &mut Out) {
        let objects = self.objects(self.hostile[at].id);
        if objects.is_empty() {
            return;
        }
        let (id, object) = self.dice.of(&objects);
        let requests = object.iface.requests();
        // Mostly one the object's version has.
        let had: Vec<u16> = (0..requests.len())
            .filter(|&at| requests[at].since <= object.version)
            .map(|at| at as u16)
            .collect();
        let mut opcode = match had.is_empty() || self.dice.one_in(200) {
            true => self.dice.small() as u16,
            false => self.dice.of(&had),
        };
        // One whose objects there are, if a few goes find one.
        for _ in 0..4 {
            if had.is_empty() || self.possible(object.iface, opcode, &objects) {
                break;
            }
            opcode = self.dice.of(&had);
        }
        // Binding for real is how more objects are come by.
        if object.iface == Iface::WlRegistry && !self.dice.one_in(4) {
            return self.bind(at, id, &objects, out);
        }
        let signature = requests.get(usize::from(opcode));
        let args = signature.map_or(&[][..], |s| s.args);
        // Too long a message is simply not sent.
        let _ = out.message(id, opcode, |body| {
            for (at, &kind) in args.iter().enumerate() {
                let wanted = self.types.of(object.iface.name(), opcode, at);
                let wanted = wanted.map(str::to_owned);
                self.argument((kind, wanted.as_deref()), &objects, body)?;
            }
            if self.dice.one_in(80) {
                body.uint(self.dice.number())?;
            }
            Ok(())
        });
    }

    fn bind(&mut self, at: usize, registry: u32, objects: &[(u32, Object)], out: &mut Out) {
        let globals = &self.hostile[at].globals;
        if globals.is_empty() {
            return;
        }
        let pick = self.dice.below(globals.len() as u64) as usize;
        let (name, interface, version) = globals[pick].clone();
        let id = self.fresh(objects);
        let new = wire::codec::NewId {
            interface: &interface,
            version: 1 + self.dice.below(u64::from(version)) as u32,
            id,
        };
        let _ = wl_registry::req::bind(out, registry, name, new);
    }

    /// Hands the client's bytes to the server, at times mangled or cut.
    pub fn deliver(&mut self, at: usize, mut out: Out) {
        if !out.bytes.is_empty() && self.dice.one_in(150) {
            let spot = self.dice.below(out.bytes.len() as u64) as usize;
            out.bytes[spot] ^= 1 << self.dice.below(8);
        }
        if self.dice.one_in(200) {
            out.bytes
                .truncate(self.dice.below(out.bytes.len() as u64 + 1) as usize);
        }
        let mut fds: Vec<OwnedFd> = out.fds.drain(..).collect();
        // More descriptors than the message takes, now and then many.
        if self.dice.one_in(40) {
            let extra = self.dice.of(&[1, 3, 40]);
            fds.extend((0..extra).map(|_| self.descriptor()));
        }
        let id = self.hostile[at].id;
        self.server.input(Input::Bytes(id, out.bytes, fds));
    }
}
