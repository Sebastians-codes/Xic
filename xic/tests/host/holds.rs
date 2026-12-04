//! The fake host's pointer constraints, relative pointer and shortcut
//! inhibiting: what xic asked for, and motion sent to it.

use wire::codec::{Args, Error, Fixed};
use wire::proto::{
    Iface, zwp_confined_pointer_v1 as confined,
    zwp_keyboard_shortcuts_inhibit_manager_v1 as inhibits,
    zwp_keyboard_shortcuts_inhibitor_v1 as inhibitor, zwp_locked_pointer_v1 as locked,
    zwp_pointer_constraints_v1 as constraints, zwp_relative_pointer_manager_v1 as relatives,
    zwp_relative_pointer_v1 as relative,
};

use super::Host;

#[derive(Default)]
pub struct Holds {
    /// What xic holds of our pointer: true for a lock, false to confine.
    pub pointer: Option<(u32, bool)>,
    /// Where it asked to leave the pointer.
    pub hint: Option<(i32, i32)>,
    /// Its inhibitor of our shortcuts.
    pub keys: Option<u32>,
    relative: u32,
}

impl Host {
    pub(super) fn holds_request(
        &mut self,
        iface: Iface,
        opcode: u16,
        args: &mut Args<'_, '_>,
    ) -> Result<(), Error> {
        match iface {
            Iface::ZwpPointerConstraintsV1 => {
                use constraints::Request as R;
                let (id, lock) = match R::parse(opcode, args)? {
                    R::LockPointer { id, .. } => (id, true),
                    R::ConfinePointer { id, .. } => (id, false),
                    R::Destroy => return Ok(()),
                };
                assert_eq!(self.holds.pointer, None, "two holds");
                self.holds.pointer = Some((id, lock));
                self.add(
                    id,
                    match lock {
                        true => Iface::ZwpLockedPointerV1,
                        false => Iface::ZwpConfinedPointerV1,
                    },
                );
            }
            Iface::ZwpLockedPointerV1 => match locked::Request::parse(opcode, args)? {
                locked::Request::SetCursorPositionHint {
                    surface_x,
                    surface_y,
                } => self.holds.hint = Some((surface_x.0 >> 8, surface_y.0 >> 8)),
                locked::Request::Destroy => self.holds.pointer = None,
                locked::Request::SetRegion { .. } => {}
            },
            Iface::ZwpConfinedPointerV1 => {
                if let confined::Request::Destroy = confined::Request::parse(opcode, args)? {
                    self.holds.pointer = None;
                }
            }
            Iface::ZwpRelativePointerManagerV1 => {
                if let relatives::Request::GetRelativePointer { id, .. } =
                    relatives::Request::parse(opcode, args)?
                {
                    self.holds.relative = id;
                    self.add(id, Iface::ZwpRelativePointerV1);
                }
            }
            Iface::ZwpKeyboardShortcutsInhibitManagerV1 => {
                if let inhibits::Request::InhibitShortcuts { id, .. } =
                    inhibits::Request::parse(opcode, args)?
                {
                    self.holds.keys = Some(id);
                    self.add(id, Iface::ZwpKeyboardShortcutsInhibitorV1);
                }
            }
            _ => {
                inhibitor::Request::parse(opcode, args)?;
                self.holds.keys = None;
            }
        }
        Ok(())
    }

    /// The pointer moved by this much, as the host's relative pointer says.
    pub fn moved(&mut self, x: i32, y: i32) {
        let id = self.holds.relative;
        let (x, y) = (Fixed(x * 256), Fixed(y * 256));
        self.send(|out| relative::ev::relative_motion(out, id, 0, 5, x, y, x, y));
    }
}
