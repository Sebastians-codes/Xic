//! Keys and the pointer, from the backend to the client that has them.

use wire::codec::Fixed;
use wire::proto::{wl_keyboard, wl_pointer};

use super::{ClientId, Cx, Data, Fault, Server};

/// More keys or buttons than anyone holds; further ones are not remembered.
const MOST_HELD: usize = 32;
/// Repeats per second and the delay before them in milliseconds, until the
/// backend says otherwise.
pub const REPEAT: (i32, i32) = (25, 600);

/// What the seat holds, for whoever gets focus next.
#[derive(Debug)]
pub struct Seat {
    /// Keys held, by evdev code.
    pub keys: Vec<u32>,
    pub modifiers: [u32; 4],
    pub repeat: (i32, i32),
    /// The surface under the pointer.
    pub pointer: Option<Under>,
    pub buttons: Vec<u32>,
    /// Who heard the gesture under way begin, and on which surface.
    pub gesture: Option<(ClientId, u32)>,
    /// The latest button press a client was sent, and its serial.
    pub press: Option<(ClientId, u32)>,
    /// The button of that press.
    pub pressed: u32,
    /// The client of the latest press, until the keyboard is moved to
    /// another or the user types into one: the one the user clicked on and
    /// has not left since.
    pub clicked: Option<ClientId>,
}

impl Default for Seat {
    fn default() -> Self {
        Seat {
            keys: Vec::with_capacity(MOST_HELD),
            modifiers: [0; 4],
            repeat: REPEAT,
            pointer: None,
            buttons: Vec::with_capacity(MOST_HELD),
            gesture: None,
            press: None,
            pressed: 0,
            clicked: None,
        }
    }
}

impl Seat {
    /// The user's keyboard is now with `client`, or with no client: it is
    /// being moved there, or a key went there.
    pub fn turned_to(&mut self, client: Option<ClientId>) {
        self.clicked = self.clicked.filter(|&c| Some(c) == client);
    }
}

/// A surface a point is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub client: ClientId,
    /// Its `wl_surface`.
    pub surface: u32,
    /// Where its top left corner is on the monitor.
    pub origin: (i32, i32),
    pub popup: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Under {
    pub hit: Hit,
    /// The pointer in the surface.
    pub at: (i32, i32),
}

fn fixed(whole: i32) -> Fixed {
    Fixed(whole.saturating_mul(256))
}

/// Whether that changed what is held: not for one let go already, nor for one
/// past the most.
fn hold(held: &mut Vec<u32>, code: u32, pressed: bool) -> bool {
    match held.iter().position(|&c| c == code) {
        Some(at) if !pressed => {
            held.remove(at);
            true
        }
        None if pressed && held.len() < MOST_HELD => {
            held.push(code);
            true
        }
        _ => false,
    }
}

impl Cx<'_> {
    /// Runs `send` for every object of the client that stands for `kind`.
    pub fn each(
        &mut self,
        kind: fn(&Data) -> bool,
        mut send: impl FnMut(&mut Self, u32, u32) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if kind(self.resources.data(object)) {
                let version = self.objects.get(object).map_or(1, |o| o.version);
                send(self, object, version)?;
            }
        }
        Ok(())
    }

    fn each_pointer(
        &mut self,
        mut send: impl FnMut(&mut Self, u32) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        self.each(
            |d| matches!(d, Data::Pointer),
            |cx, object, version| {
                send(cx, object)?;
                match version {
                    ..5 => Ok(()),
                    _ => cx.send(object, |out| wl_pointer::ev::frame(out, object)),
                }
            },
        )
    }

    fn key(&mut self, code: u32, pressed: bool) -> Result<(), Fault> {
        let serial = self.input_serial();
        let time = self.shared.now.as_millis() as u32;
        let state = match pressed {
            true => wl_keyboard::key_state::PRESSED,
            false => wl_keyboard::key_state::RELEASED,
        };
        self.each(
            |d| matches!(d, Data::Keyboard),
            |cx, object, _| {
                cx.send(object, |out| {
                    wl_keyboard::ev::key(out, object, serial, time, code, state)
                })
            },
        )
    }

    /// A serial for an input event to this client, remembered as such.
    pub fn input_serial(&mut self) -> u32 {
        let serial = self.shared.next_input_serial();
        self.resources.input.note(serial);
        self.resources.visit.note(serial);
        serial
    }

    /// Whether the client may take a selection: it has the keyboard, and
    /// names input it was sent since the keyboard came, however long ago.
    /// An X11 satellite copies with whatever key or button it last saw.
    pub fn may_take_selection(&self, serial: u32) -> bool {
        self.focused() && self.resources.visit.holds(serial)
    }

    /// Whether the client has the keyboard and names input it was sent
    /// lately.
    pub fn may_select(&self, serial: u32) -> bool {
        self.focused() && self.resources.input.holds(serial)
    }

    /// A window of it has the keyboard, or a surface of it that took it.
    pub(super) fn focused(&self) -> bool {
        let window = self.shared.focus.map(|f| f.client);
        window.or(self.shared.keyboard.map(|k| k.0)) == Some(self.client)
    }

    pub fn send_modifiers(&mut self, object: u32) -> Result<(), Fault> {
        let serial = self.input_serial();
        let [depressed, latched, locked, group] = self.shared.seat.modifiers;
        self.send(object, |out| {
            wl_keyboard::ev::modifiers(out, object, serial, depressed, latched, locked, group)
        })
    }

    /// `leave` or `enter` for the surface the pointer moved off or onto.
    pub(super) fn pointer_crossed(&mut self, under: Under, entered: bool) -> Result<(), Fault> {
        let surface = under.hit.surface;
        if self.resources.surface(surface).is_none() {
            return Ok(());
        }
        let serial = self.input_serial();
        if entered {
            self.resources.entered = Some(serial);
        }
        let (x, y) = under.at;
        self.each_pointer(|cx, object| {
            cx.send(object, |out| match entered {
                true => wl_pointer::ev::enter(out, object, serial, surface, fixed(x), fixed(y)),
                false => wl_pointer::ev::leave(out, object, serial, surface),
            })
        })
    }

    /// A pointer bound while the pointer is over a surface of the client
    /// joins that visit: it would hear no motion without its `enter`.
    pub fn pointer_bound(&mut self, object: u32, version: u32) -> Result<(), Fault> {
        let over = self.shared.seat.pointer;
        let Some(under) = over.filter(|u| u.hit.client == self.client) else {
            return Ok(());
        };
        let surface = under.hit.surface;
        let entered = self.resources.entered;
        let Some(serial) = entered.filter(|_| self.resources.surface(surface).is_some()) else {
            return Ok(());
        };
        let (x, y) = under.at;
        self.send(object, |out| {
            wl_pointer::ev::enter(out, object, serial, surface, fixed(x), fixed(y))
        })?;
        match version {
            ..5 => Ok(()),
            _ => self.send(object, |out| wl_pointer::ev::frame(out, object)),
        }
    }
}

impl Server {
    /// The client with keyboard focus.
    pub(super) fn typing(&self) -> Option<ClientId> {
        let window = self.shared.focus.map(|f| f.client);
        window.or(self.shared.keyboard.map(|k| k.0))
    }

    pub(super) fn key(&mut self, code: u32, pressed: bool) {
        // Let go for its client already, as when a picker or the lock opened.
        if !hold(&mut self.shared.seat.keys, code, pressed) {
            return;
        }
        // A key let go may have been held since before a click.
        if pressed {
            self.shared.seat.turned_to(self.typing());
        }
        if let Some(client) = self.typing() {
            self.on_client(client, |cx| cx.key(code, pressed));
        }
    }

    pub(super) fn release_keys(&mut self) {
        while let Some(&code) = self.shared.seat.keys.last() {
            self.key(code, false);
        }
        self.modifiers([0; 4]);
    }

    pub(super) fn release_buttons(&mut self) {
        while !self.dragging() {
            let Some(&code) = self.shared.seat.buttons.last() else {
                return;
            };
            self.button(code, false);
        }
    }

    pub(super) fn modifiers(&mut self, state: [u32; 4]) {
        self.shared.seat.modifiers = state;
        if let Some(client) = self.typing() {
            self.on_client(client, |cx| {
                cx.each(
                    |d| matches!(d, Data::Keyboard),
                    |cx, object, _| cx.send_modifiers(object),
                )
            });
        }
    }

    pub(super) fn repeat_info(&mut self, rate: i32, delay: i32) {
        self.shared.seat.repeat = (rate, delay);
        self.each_client(|cx| {
            cx.each(
                |d| matches!(d, Data::Keyboard),
                |cx, object, version| match version {
                    ..4 => Ok(()),
                    _ => cx.send(object, |out| {
                        wl_keyboard::ev::repeat_info(out, object, rate, delay)
                    }),
                },
            )
        });
    }

    /// The pointer is at `point` of the monitor, over `hit`. While a button
    /// is held it stays with the surface it was pressed on.
    pub fn pointer_to(&mut self, point: Option<(i32, i32)>, hit: Option<Hit>) {
        if self.dragging() {
            return self.drag_to(point, hit);
        }
        let before = self.shared.seat.pointer;
        let grabbed = !self.shared.seat.buttons.is_empty();
        let hit = match before {
            Some(under) if grabbed && point.is_some() => Some(under.hit),
            _ => hit,
        };
        let now = hit.zip(point).map(|(hit, (x, y))| Under {
            hit,
            at: (x - hit.origin.0, y - hit.origin.1),
        });
        self.shared.seat.pointer = now;
        let name = |u: Under| (u.hit.client, u.hit.surface);
        if before.map(name) != now.map(name) {
            if !self.shared.paced {
                self.reset_cursor();
            }
            if let Some(old) = before {
                self.on_client(old.hit.client, |cx| cx.pointer_crossed(old, false));
            }
            if let Some(new) = now {
                self.on_client(new.hit.client, |cx| cx.pointer_crossed(new, true));
            }
        } else if let Some(new) = now.filter(|n| before.map(|b| b.at) != Some(n.at)) {
            let time = self.shared.now.as_millis() as u32;
            let (x, y) = new.at;
            self.on_client(new.hit.client, |cx| {
                cx.each_pointer(|cx, object| {
                    cx.send(object, |out| {
                        wl_pointer::ev::motion(out, object, time, fixed(x), fixed(y))
                    })
                })
            });
        }
    }

    pub(super) fn button(&mut self, code: u32, pressed: bool) {
        let changed = hold(&mut self.shared.seat.buttons, code, pressed);
        // The host keeps the release of a drag it took over: this one it
        // didn't take.
        if !pressed && self.abandon_export() {
            return;
        }
        if self.dragging() {
            if self.shared.seat.buttons.is_empty() {
                self.drag_release();
            }
            return;
        }
        // One let go already, or whose press the picker took, is no client's.
        if !changed {
            return;
        }
        if pressed {
            self.choose_layer(self.shared.seat.pointer.map(|u| u.hit));
        }
        if pressed {
            self.press_outside_popups(self.shared.seat.pointer.map(|u| u.hit));
        }
        let Some(under) = self.shared.seat.pointer else {
            return;
        };
        if pressed {
            self.readmit(under.hit);
        }
        let time = self.shared.now.as_millis() as u32;
        let state = match pressed {
            true => wl_pointer::button_state::PRESSED,
            false => wl_pointer::button_state::RELEASED,
        };
        self.on_client(under.hit.client, |cx| {
            if pressed {
                cx.ping_if_quiet()?;
            }
            let serial = cx.input_serial();
            if pressed {
                cx.shared.seat.press = Some((cx.client, serial));
                cx.shared.seat.pressed = code;
                cx.shared.seat.clicked = Some(cx.client);
            }
            cx.each_pointer(|cx, object| {
                cx.send(object, |out| {
                    wl_pointer::ev::button(out, object, serial, time, code, state)
                })
            })
        });
    }

    /// A click anywhere but in a popup of the grab's client ends the grab.
    fn press_outside_popups(&mut self, hit: Option<Hit>) {
        let holder = self.shared.grabs.holder();
        if !hit.is_some_and(|h| h.popup && holder == Some(h.client)) {
            self.end_grab();
        }
    }

    pub(super) fn axis(&mut self, horizontal: bool, value: i32, v120: i32) {
        let Some(under) = self.shared.seat.pointer else {
            return;
        };
        let time = self.shared.now.as_millis() as u32;
        let axis = match horizontal {
            true => wl_pointer::axis::HORIZONTAL_SCROLL,
            false => wl_pointer::axis::VERTICAL_SCROLL,
        };
        self.on_client(under.hit.client, |cx| {
            cx.each_pointer(|cx, object| {
                // A wheel's turn, from the version that counts it in 120ths.
                let counts = cx.objects.get(object).is_some_and(|o| o.version >= 8);
                if v120 != 0 && counts {
                    cx.send(object, |out| {
                        wl_pointer::ev::axis_value120(out, object, axis, v120)
                    })?;
                }
                cx.send(object, |out| {
                    wl_pointer::ev::axis(out, object, time, axis, Fixed(value))
                })
            })
        });
    }
}
