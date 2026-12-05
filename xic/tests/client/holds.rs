//! The test client's pointer constraints, relative pointer and inhibitor.

use wire::codec::{Args, Fixed};
use wire::proto::{
    Iface, zwp_confined_pointer_v1 as confined,
    zwp_keyboard_shortcuts_inhibit_manager_v1 as inhibits,
    zwp_keyboard_shortcuts_inhibitor_v1 as inhibitor, zwp_locked_pointer_v1 as locked,
    zwp_pointer_constraints_v1 as constraints, zwp_relative_pointer_manager_v1 as relatives,
    zwp_relative_pointer_v1 as relative,
};

use super::{Seen, Shell, TestClient};

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    let held = |on| Some(Seen::Hold(object, on));
    match iface {
        Iface::ZwpLockedPointerV1 => match locked::Event::parse(opcode, args).unwrap() {
            locked::Event::Locked => held(true),
            locked::Event::Unlocked => held(false),
        },
        Iface::ZwpConfinedPointerV1 => match confined::Event::parse(opcode, args).unwrap() {
            confined::Event::Confined => held(true),
            confined::Event::Unconfined => held(false),
        },
        Iface::ZwpKeyboardShortcutsInhibitorV1 => {
            match inhibitor::Event::parse(opcode, args).unwrap() {
                inhibitor::Event::Active => held(true),
                inhibitor::Event::Inactive => held(false),
            }
        }
        Iface::ZwpRelativePointerV1 => {
            let relative::Event::RelativeMotion {
                dx, dy, dx_unaccel, ..
            } = relative::Event::parse(opcode, args).unwrap();
            Some(Seen::Relative([dx.0, dy.0, dx_unaccel.0]))
        }
        other => panic!("event from {}", other.name()),
    }
}

impl TestClient {
    /// A lock or confinement of `pointer` to `surface`, kept or one-off.
    pub fn constrain(&mut self, lock: bool, surface: u32, pointer: u32, once: bool) -> [u32; 2] {
        let manager = self.bound("zwp_pointer_constraints_v1");
        let life = match once {
            true => constraints::lifetime::ONESHOT,
            false => constraints::lifetime::PERSISTENT,
        };
        let iface = match lock {
            true => Iface::ZwpLockedPointerV1,
            false => Iface::ZwpConfinedPointerV1,
        };
        let id = self.new_object(iface);
        self.send(|out| match lock {
            true => constraints::req::lock_pointer(out, manager, id, surface, pointer, None, life),
            false => {
                constraints::req::confine_pointer(out, manager, id, surface, pointer, None, life)
            }
        });
        [manager, id]
    }

    /// Unlocks, with the pointer wanted at a point of the surface.
    pub fn unlock_at(&mut self, lock: u32, surface: u32, (x, y): (i32, i32)) {
        self.send(|out| {
            locked::req::set_cursor_position_hint(out, lock, Fixed(x * 256), Fixed(y * 256))
        });
        self.commit(surface);
        self.send(|out| locked::req::destroy(out, lock));
    }

    pub fn unconstrain(&mut self, lock: bool, held: u32) {
        self.send(|out| match lock {
            true => locked::req::destroy(out, held),
            false => confined::req::destroy(out, held),
        });
    }

    pub fn relative(&mut self, pointer: u32) -> u32 {
        let manager = self.bound("zwp_relative_pointer_manager_v1");
        let id = self.new_object(Iface::ZwpRelativePointerV1);
        self.send(|out| relatives::req::get_relative_pointer(out, manager, id, pointer));
        id
    }

    /// An inhibitor for `surface`; returns the manager and it.
    pub fn inhibit(&mut self, s: Shell, surface: u32) -> [u32; 2] {
        let manager = self.bound("zwp_keyboard_shortcuts_inhibit_manager_v1");
        let id = self.new_object(Iface::ZwpKeyboardShortcutsInhibitorV1);
        self.send(|out| inhibits::req::inhibit_shortcuts(out, manager, id, surface, s.seat));
        [manager, id]
    }
}
