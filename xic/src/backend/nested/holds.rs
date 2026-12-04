//! What xic asks of the host while a client of ours holds the pointer: the
//! same, for our window, so that the host's pointer cannot leave it. The
//! host's motion without a position is passed on whatever is held. Its
//! shortcuts are never inhibited: nobody takes a Mod combination from the
//! user, and the host's protocol can't inhibit less.

use std::io;

use wire::codec::Fixed;
use wire::proto::{
    wl_surface, zwp_confined_pointer_v1 as confined, zwp_locked_pointer_v1 as locked,
    zwp_pointer_constraints_v1 as constraints, zwp_relative_pointer_manager_v1 as relatives,
};

use super::Nested;
use super::objects::Role;
use crate::server::Grip;

#[derive(Default)]
pub struct Holds {
    /// The host's constraints and relative pointer managers; 0 for one it
    /// does not have.
    pub managers: [u32; 2],
    pointer: Option<(Grip, u32)>,
}

impl Nested {
    pub(super) fn hear_motion(&mut self, pointer: u32) -> io::Result<()> {
        let manager = self.holds.managers[1];
        if manager == 0 {
            return Ok(());
        }
        let id = self.objects.add(Role::RelativePointer)?;
        self.send(|out| relatives::req::get_relative_pointer(out, manager, id, pointer))
    }

    /// Holds the host's pointer over our window as a client holds ours, or
    /// lets it go; `leave_at` is where an unlocked client wants it.
    pub fn hold_pointer(
        &mut self,
        wanted: Option<Grip>,
        leave_at: Option<(i32, i32)>,
    ) -> io::Result<()> {
        if self.holds.pointer.map(|p| p.0) == wanted {
            return Ok(());
        }
        if let Some((hold, id)) = self.holds.pointer.take() {
            self.let_go(hold, id, leave_at)?;
        }
        let (manager, pointer) = (self.holds.managers[0], self.setup.pointer);
        let Some(hold) = wanted.filter(|_| manager != 0 && pointer != 0) else {
            return Ok(());
        };
        let role = match hold {
            Grip::Lock => Role::Locked,
            Grip::Confine => Role::Confined,
        };
        let (id, surface) = (self.objects.add(role)?, self.setup.surface);
        let always = constraints::lifetime::PERSISTENT;
        self.send(|out| match hold {
            Grip::Lock => {
                constraints::req::lock_pointer(out, manager, id, surface, pointer, None, always)
            }
            Grip::Confine => {
                constraints::req::confine_pointer(out, manager, id, surface, pointer, None, always)
            }
        })?;
        self.holds.pointer = Some((hold, id));
        Ok(())
    }

    fn let_go(&mut self, hold: Grip, id: u32, at: Option<(i32, i32)>) -> io::Result<()> {
        let surface = self.setup.surface;
        self.send(|out| match hold {
            Grip::Lock => {
                if let Some((x, y)) = at {
                    let fixed = |v: i32| Fixed(v.saturating_mul(256));
                    locked::req::set_cursor_position_hint(out, id, fixed(x), fixed(y))?;
                    // The hint counts from a commit of the surface.
                    wl_surface::req::commit(out, surface)?;
                }
                locked::req::destroy(out, id)
            }
            Grip::Confine => confined::req::destroy(out, id),
        })
    }
}
