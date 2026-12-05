//! libwayland's rules toward its clients, which the fake host holds xic to:
//! objects must exist, messages must be ones their object's version has, with
//! arguments that fit, and new ids come in the client library's order.

use wire::desc::{Kind, Signature};
use wire::proto::{Iface, wl_display};

/// The first id of the server's naming.
pub const SERVER: u32 = 0xff00_0000;

/// What xic would be disconnected for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub object: u32,
    pub code: u32,
    pub why: String,
}

#[derive(Clone, Copy)]
pub struct Object {
    pub iface: Iface,
    pub version: u32,
}

/// An id freed, and the flush that carries its `delete_id`; 0 for none yet.
struct Freed {
    id: u32,
    flush: u64,
}

pub struct Rules {
    /// Client objects by id; 0 is none and 1 the display.
    objects: Vec<Option<Object>>,
    /// The server's own.
    own: Vec<(u32, Object)>,
    /// In the order they were deleted.
    free: Vec<Freed>,
    /// Flushes to the client so far.
    flushes: u64,
    /// The version of objects made by the request being handled.
    pub making: u32,
    pub broke: Option<Violation>,
    /// The client is a process of its own, so that no flush says what it
    /// has read: no rule rests on that then.
    pub apart: bool,
}

impl Default for Rules {
    fn default() -> Self {
        let display = Object {
            iface: Iface::WlDisplay,
            version: 1,
        };
        Rules {
            objects: vec![None, Some(display)],
            own: Vec::new(),
            free: Vec::new(),
            flushes: 0,
            making: 1,
            broke: None,
            apart: false,
        }
    }
}

impl Rules {
    pub fn violate(&mut self, object: u32, code: u32, why: impl Into<String>) {
        let why = why.into();
        self.broke.get_or_insert(Violation { object, code, why });
    }

    pub fn get(&self, id: u32) -> Option<Object> {
        match id {
            SERVER.. => self.own.iter().find(|o| o.0 == id).map(|o| o.1),
            _ => *self.objects.get(id as usize)?,
        }
    }

    /// An object of the server's naming.
    pub fn offer(&mut self, id: u32, iface: Iface, version: u32) {
        self.own.retain(|o| o.0 != id);
        self.own.push((id, Object { iface, version }));
    }

    pub fn flushed(&mut self) {
        self.flushes += 1;
        for freed in self.free.iter_mut().filter(|f| f.flush == 0) {
            freed.flush = self.flushes;
        }
    }

    /// Whether the client has certainly read of this deletion: what it asks
    /// now was written after it took in the flush before the latest.
    fn known(&self, freed: &Freed) -> bool {
        !self.apart && freed.flush != 0 && freed.flush < self.flushes
    }

    /// A request made `id`. libwayland reuses the id freed last that it has
    /// heard of, else takes the next unused one.
    pub fn create(&mut self, id: u32, iface: Iface) {
        let made = Object {
            iface,
            version: self.making,
        };
        let index = id as usize;
        let refused = match self.free.iter().position(|f| f.id == id) {
            Some(at) if self.free[at].flush == 0 => Some("reused before its delete_id went out"),
            Some(at) if self.free[at + 1..].iter().any(|f| self.known(f)) => {
                Some("reused out of order: another was freed later")
            }
            Some(at) => {
                self.free.remove(at);
                None
            }
            None if index < self.objects.len() => Some("is in use"),
            None if index > self.objects.len() => Some("skips an id"),
            None if self.free.iter().any(|f| self.known(f)) => {
                Some("is new although a freed id waits")
            }
            None => {
                self.objects.push(None);
                None
            }
        };
        match refused {
            Some(why) => {
                let code = wl_display::error::INVALID_OBJECT;
                self.violate(1, code, format!("new id {id} {why}"));
            }
            None => self.objects[index] = Some(made),
        }
    }

    /// The object is gone; true if its client is to be told.
    pub fn destroy(&mut self, id: u32) -> bool {
        if id >= SERVER {
            self.own.retain(|o| o.0 != id);
            return false;
        }
        let live = self.objects.get_mut(id as usize).and_then(Option::take);
        if live.is_some() {
            self.free.push(Freed { id, flush: 0 });
        }
        live.is_some()
    }

    /// Checks a request before it is handled; `None` once it broke a rule.
    pub fn admit(
        &mut self,
        id: u32,
        opcode: u16,
        body: &[u8],
    ) -> Option<(Object, &'static Signature)> {
        let Some(object) = self.get(id) else {
            let why = format!("invalid object {id}");
            self.violate(1, wl_display::error::INVALID_OBJECT, why);
            return None;
        };
        let bad = wl_display::error::INVALID_METHOD;
        let name = object.iface.name();
        let Some(request) = object.iface.requests().get(usize::from(opcode)) else {
            self.violate(id, bad, format!("{name} has no request {opcode}"));
            return None;
        };
        if request.since > object.version {
            let why = format!(
                "{name}.{} needs version {}, the object has {}",
                request.name, request.since, object.version
            );
            self.violate(id, bad, why);
            return None;
        }
        if let Err(why) = self.arguments(request.args, body) {
            self.violate(id, bad, format!("{name}.{}: {why}", request.name));
            return None;
        }
        self.making = object.version;
        Some((object, request))
    }

    /// The body holds exactly these arguments, and named objects exist.
    fn arguments(&self, kinds: &[Kind], mut body: &[u8]) -> Result<(), String> {
        let word = |body: &mut &[u8]| {
            let (first, rest) = body.split_first_chunk::<4>().ok_or("too short")?;
            *body = rest;
            Ok::<u32, String>(u32::from_ne_bytes(*first))
        };
        let bytes = |body: &mut &[u8]| {
            let length = (word(body)? as usize).next_multiple_of(4);
            *body = body.get(length..).ok_or("too short")?;
            Ok::<(), String>(())
        };
        for kind in kinds {
            match kind {
                Kind::Int | Kind::Uint | Kind::Fixed | Kind::NewId => {
                    word(&mut body)?;
                }
                Kind::Object => {
                    let named = word(&mut body)?;
                    if named != 0 && self.get(named).is_none() {
                        return Err(format!("argument names no object {named}"));
                    }
                }
                Kind::String | Kind::Array => bytes(&mut body)?,
                Kind::AnyNewId => {
                    bytes(&mut body)?;
                    word(&mut body)?;
                    word(&mut body)?;
                }
                Kind::Fd => {}
            }
        }
        match body {
            [] => Ok(()),
            _ => Err("too long".into()),
        }
    }
}
