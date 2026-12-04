//! What a client may ask of the pointer and the keyboard while the user is on
//! it: to lock or confine the pointer, to hear its motion without a
//! position, and to get the keys xic's binds would take. Each holds only
//! while the surface has the pointer, or for shortcuts the keyboard.

use wire::codec::Fixed;
use wire::proto::{
    wl_pointer, zwp_confined_pointer_v1 as confined,
    zwp_keyboard_shortcuts_inhibitor_v1 as inhibitor, zwp_locked_pointer_v1 as locked,
    zwp_relative_pointer_v1 as relative,
};

use super::{ClientId, Cx, Data, Fault, Server, Under};
use crate::shell::Kind;
use crate::surface::{Region, SurfaceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Lock,
    Confine,
}

/// A `zwp_locked_pointer_v1` or `zwp_confined_pointer_v1`.
#[derive(Debug)]
pub struct Constraint {
    pub object: u32,
    pub surface: SurfaceId,
    pub hold: Grip,
    /// Or only once.
    pub persistent: bool,
    /// Where it may act, and for a confinement where the pointer may go;
    /// `None` is the whole surface. `next` waits for a commit.
    pub region: Option<Region>,
    pub next: Option<Option<Region>>,
    /// Where the client would have the pointer after unlocking, likewise.
    pub hint: Option<(i32, i32)>,
    pub next_hint: Option<(i32, i32)>,
    /// A one-off that has had its turn.
    pub spent: bool,
}

impl Constraint {
    pub fn new(object: u32, surface: SurfaceId, hold: Grip, persistent: bool) -> Self {
        Constraint {
            object,
            surface,
            hold,
            persistent,
            region: None,
            next: None,
            hint: None,
            next_hint: None,
            spent: false,
        }
    }

    fn allows(&self, (x, y): (i32, i32)) -> bool {
        self.region.as_ref().is_none_or(|r| r.contains(x, y))
    }
}

/// A `zwp_keyboard_shortcuts_inhibitor_v1`.
#[derive(Debug)]
pub struct Inhibitor {
    pub object: u32,
    pub surface: SurfaceId,
    pub active: bool,
    /// The user took the shortcuts back; until the surface loses the
    /// keyboard.
    pub dismissed: bool,
}

/// The one constraint in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub client: ClientId,
    pub object: u32,
    pub hold: Grip,
}

/// A motion of the pointer: when in microseconds, and how far, as
/// accelerated and as the device said, in 24.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motion {
    pub time: u64,
    pub by: [i32; 2],
    pub raw: [i32; 2],
}

impl Cx<'_> {
    pub fn constraints_committed(&mut self, surface: SurfaceId) {
        for c in &mut self.resources.constraints {
            if c.surface == surface {
                if let Some(region) = c.next.take() {
                    c.region = region;
                }
                c.hint = c.next_hint.take().or(c.hint);
            }
        }
    }

    /// The client destroyed a constraint. A lock in force leaves the pointer
    /// where its hint says.
    pub fn constraint_destroyed(&mut self, object: u32) {
        let at = self
            .resources
            .constraints
            .iter()
            .position(|c| c.object == object);
        let Some(gone) = at.map(|at| self.resources.constraints.remove(at)) else {
            return;
        };
        let ours = self.shared.held;
        if !ours.is_some_and(|h| h.client == self.client && h.object == object) {
            return;
        }
        self.shared.held = None;
        let origin = self.shared.seat.pointer.map(|u| u.hit.origin);
        if let (Grip::Lock, Some((x, y)), Some(origin)) = (gone.hold, gone.hint, origin) {
            self.shared.warp = Some((origin.0.saturating_add(x), origin.1.saturating_add(y)));
        }
    }

    fn say(&mut self, held: Held, on: bool) -> Result<(), Fault> {
        let object = held.object;
        self.send(object, |out| match (held.hold, on) {
            (Grip::Lock, true) => locked::ev::locked(out, object),
            (Grip::Lock, false) => locked::ev::unlocked(out, object),
            (Grip::Confine, true) => confined::ev::confined(out, object),
            (Grip::Confine, false) => confined::ev::unconfined(out, object),
        })
    }

    /// Whether the surface the pointer is over, and where it is in it, still
    /// carries the constraint.
    fn carries(&self, held: Held, under: Under) -> bool {
        let surface = self.resources.surface(under.hit.surface);
        let found = self.resources.constraints.iter();
        found
            .filter(|c| c.object == held.object)
            .any(|c| Some(c.surface) == surface)
    }

    fn release(&mut self, held: Held) -> Result<(), Fault> {
        let found = self.resources.constraints.iter_mut();
        let Some(c) = found.into_iter().find(|c| c.object == held.object) else {
            return Ok(());
        };
        c.spent |= !c.persistent;
        self.say(held, false)
    }

    /// Puts into force a constraint waiting for the pointer to be here, other
    /// than one the user just dismissed.
    fn engage(&mut self, under: Under, dismissed: Option<u32>) -> Result<(), Fault> {
        let surface = self.resources.surface(under.hit.surface);
        let found = self.resources.constraints.iter().find(|c| {
            let free = !c.spent && dismissed != Some(c.object);
            Some(c.surface) == surface && free && c.allows(under.at)
        });
        let Some((object, hold)) = found.map(|c| (c.object, c.hold)) else {
            return Ok(());
        };
        let held = Held {
            client: self.client,
            object,
            hold,
        };
        self.shared.held = Some(held);
        self.say(held, true)
    }

    fn send_motion(&mut self, motion: Motion) -> Result<(), Fault> {
        let (high, low) = ((motion.time >> 32) as u32, motion.time as u32);
        let ([dx, dy], [ux, uy]) = (motion.by.map(Fixed), motion.raw.map(Fixed));
        self.each(
            |d| matches!(d, Data::RelativePointer),
            |cx, object, _| {
                cx.send(object, |out| {
                    relative::ev::relative_motion(out, object, high, low, dx, dy, ux, uy)
                })
            },
        )?;
        self.each(
            |d| matches!(d, Data::Pointer),
            |cx, object, version| match version {
                ..5 => Ok(()),
                _ => cx.send(object, |out| wl_pointer::ev::frame(out, object)),
            },
        )
    }

    fn inhibit(&mut self, focused: Option<SurfaceId>) -> Result<bool, Fault> {
        let mut any = false;
        for at in 0..self.resources.inhibitors.len() {
            let i = &mut self.resources.inhibitors[at];
            let here = Some(i.surface) == focused;
            i.dismissed &= here;
            let on = here && !i.dismissed;
            any |= on;
            if std::mem::replace(&mut i.active, on) != on {
                let object = i.object;
                self.send(object, |out| match on {
                    true => inhibitor::ev::active(out, object),
                    false => inhibitor::ev::inactive(out, object),
                })?;
            }
        }
        Ok(any)
    }
}

impl Server {
    /// Ends the constraint in force if the pointer left its surface, and
    /// puts one into force where it now is.
    pub fn update_constraint(&mut self) {
        let under = self.shared.seat.pointer.filter(|_| !self.dragging());
        // A dismissed constraint may act again once the pointer has left.
        let over = under.map(|u| (u.hit.client, u.hit.surface));
        self.shared.dismissed = self.shared.dismissed.filter(|d| over == Some(d.1));
        // Nor does one act on, or keep, a client without the keyboard.
        let typing = self.shared.focus.map(|f| f.client);
        let under = under.filter(|u| typing == Some(u.hit.client));
        if let Some(held) = self.shared.held {
            let mut stays = false;
            if let Some(under) = under.filter(|u| u.hit.client == held.client) {
                self.on_client(held.client, |cx| {
                    stays = cx.carries(held, under);
                    Ok(())
                });
            }
            if stays {
                return;
            }
            self.shared.held = None;
            self.on_client(held.client, |cx| cx.release(held));
        }
        if let Some(under) = under {
            let ours = |d: &(Held, _)| d.0.client == under.hit.client;
            let dismissed = self.shared.dismissed.filter(ours).map(|d| d.0.object);
            self.on_client(under.hit.client, |cx| cx.engage(under, dismissed));
        }
    }

    /// Where the pointer may be when it is moved to `to`; `None` while it is
    /// locked where it is.
    pub fn restrain(&mut self, to: (i32, i32)) -> Option<(i32, i32)> {
        let (Some(held), Some(under)) = (self.shared.held, self.shared.seat.pointer) else {
            return Some(to);
        };
        if held.hold == Grip::Lock {
            return None;
        }
        let client = self.client(held.client)?;
        let resources = &client.resources;
        let c = resources
            .constraints
            .iter()
            .find(|c| c.object == held.object)?;
        let (w, h) = resources.surfaces.get(c.surface)?.current.size()?;
        let origin = under.hit.origin;
        let inside = (
            to.0.saturating_sub(origin.0).clamp(0, (w - 1).max(0)),
            to.1.saturating_sub(origin.1).clamp(0, (h - 1).max(0)),
        );
        // A region with a hole in it: stay where it was.
        let (x, y) = if c.allows(inside) { inside } else { under.at };
        Some((origin.0.saturating_add(x), origin.1.saturating_add(y)))
    }

    /// The user takes the pointer and the shortcuts back, whoever holds
    /// them.
    pub fn release_holds(&mut self) {
        if let (Some(held), Some(under)) = (self.shared.held.take(), self.shared.seat.pointer) {
            self.shared.dismissed = Some((held, (under.hit.client, under.hit.surface)));
            self.on_client(held.client, |cx| cx.release(held));
        }
        if let Some(focus) = self.shared.focus {
            self.on_client(focus.client, |cx| {
                let active = cx.resources.inhibitors.iter_mut().filter(|i| i.active);
                active.for_each(|i| i.dismissed = true);
                Ok(())
            });
        }
        self.update_inhibitors();
    }

    /// Motion for the client under the pointer.
    pub fn relative_motion(&mut self, motion: Motion) {
        if let Some(under) = self.shared.seat.pointer {
            self.on_client(under.hit.client, |cx| cx.send_motion(motion));
        }
    }

    /// Says which inhibitors are in force: those on the surface of the
    /// window with the keyboard.
    pub fn update_inhibitors(&mut self) {
        let focus = self.shared.focus;
        let mut inhibited = false;
        for index in 0..self.clients.capacity() {
            let Some(id) = self.clients.handle_at(index) else {
                continue;
            };
            self.on_client(id, |cx| {
                if cx.resources.inhibitors.is_empty() {
                    return Ok(());
                }
                let window = focus.filter(|f| f.client == id);
                let shell = &cx.resources.shell;
                let focused = window.and_then(|w| shell.get(w.xdg));
                let focused = focused
                    .filter(|x| matches!(x.kind, Kind::Toplevel(_)))
                    .map(|x| x.surface);
                inhibited |= cx.inhibit(focused)?;
                Ok(())
            });
        }
        self.shared.inhibited = inhibited;
    }
}
