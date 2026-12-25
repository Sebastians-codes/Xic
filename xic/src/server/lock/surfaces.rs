//! A locker's surfaces, and what a covered screen does with the seat: only
//! those surfaces are drawn, hit and typed into.

use layout::{Point, Rect};
use wire::proto::ext_session_lock_surface_v1::{error, ev};
use wire::proto::ext_session_lock_v1 as lock_v1;

use super::LockRef;
use crate::render::scene::Element;
use crate::server::{ClientId, Cx, Data, Fault, Hit, Server};
use crate::surface::SurfaceId;

/// Configures a client may leave unanswered before the oldest is forgotten.
const MOST_SENT: usize = 8;
/// More lock surfaces than anyone has monitors.
const MOST_SURFACES: usize = 32;

/// An `ext_session_lock_surface_v1`.
#[derive(Debug)]
pub struct LockSurface {
    pub object: u32,
    /// The `ext_session_lock_v1` it was made for.
    pub lock: u32,
    pub surface: SurfaceId,
    /// Its monitor, by registry name.
    pub output: u32,
    /// Sizes configured and not yet acknowledged, by serial.
    sent: Vec<(u32, (i32, i32))>,
    /// The size its commits must have.
    acked: Option<(i32, i32)>,
}

impl Cx<'_> {
    /// Gives `surface` the role of covering `output` for lock `lock`.
    pub fn add_lock_surface(
        &mut self,
        object: u32,
        lock: u32,
        surface: SurfaceId,
        output: u32,
    ) -> Result<(), Fault> {
        if self.resources.lock_surfaces.len() >= MOST_SURFACES {
            return Err(Fault::implementation(lock, "too many lock surfaces"));
        }
        self.resources.lock_surfaces.push(LockSurface {
            object,
            lock,
            surface,
            output,
            sent: Vec::with_capacity(MOST_SENT),
            acked: None,
        });
        let holds = self.shared.lock.holder()
            == Some(LockRef {
                client: self.client,
                object: lock,
            });
        if let Some(s) = self.resources.surfaces.get_mut(surface) {
            s.shown = holds;
        }
        self.configure_lock_surface(object)
    }

    /// Sends the size of its monitor.
    fn configure_lock_surface(&mut self, object: u32) -> Result<(), Fault> {
        let serial = self.shared.next_serial();
        let found = self.resources.lock_surface(object);
        let output = found.and_then(|l| self.shared.outputs.get(l.output));
        let Some(size) = output.map(|o| o.info.size) else {
            return Ok(());
        };
        if let Some(l) = self.resources.lock_surface(object) {
            if l.sent.len() == MOST_SENT {
                l.sent.remove(0);
            }
            l.sent.push((serial, size));
        }
        let (width, height) = (size.0.max(0) as u32, size.1.max(0) as u32);
        self.send(object, |out| {
            ev::configure(out, object, serial, width, height)
        })
    }

    /// A monitor changed: its lock surfaces must follow.
    pub(in crate::server) fn resize_lock_surfaces(&mut self, output: u32) -> Result<(), Fault> {
        for index in 0..self.resources.lock_surfaces.len() {
            let found = self.resources.lock_surfaces.get(index);
            if let Some(object) = found.filter(|l| l.output == output).map(|l| l.object) {
                self.configure_lock_surface(object)?;
            }
        }
        Ok(())
    }

    pub fn ack_lock_configure(&mut self, object: u32, serial: u32) -> Result<(), Fault> {
        let Some(l) = self.resources.lock_surface(object) else {
            return Ok(());
        };
        let Some(at) = l.sent.iter().position(|&(s, _)| s == serial) else {
            return Err(Fault::protocol(
                object,
                error::INVALID_SERIAL,
                "no such configure",
            ));
        };
        l.acked = Some(l.sent[at].1);
        l.sent.drain(..=at);
        Ok(())
    }

    /// Refuses a commit of a lock surface that may not happen.
    pub fn lock_commit(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        let Some(l) = self.resources.lock_surface_of(surface) else {
            return Ok(());
        };
        let (object, acked) = (l.object, l.acked);
        if acked.is_none() {
            let code = error::COMMIT_BEFORE_FIRST_ACK;
            return Err(Fault::protocol(object, code, "commit before the first ack"));
        }
        let found = self.resources.surfaces.get(surface);
        let content = found.is_some_and(|s| match s.pending.attach {
            Some(attach) => attach.is_some(),
            None => s.current.buffer.is_some(),
        });
        match content {
            true => Ok(()),
            false => Err(Fault::protocol(object, error::NULL_BUFFER, "no buffer")),
        }
    }

    /// What was committed must cover the monitor as configured.
    pub fn lock_committed(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        let Some(l) = self.resources.lock_surface_of(surface) else {
            return Ok(());
        };
        let (object, acked) = (l.object, l.acked);
        let found = self.resources.surfaces.get(surface);
        match found.and_then(|s| s.current.size()) == acked {
            true => Ok(()),
            false => {
                let code = error::DIMENSIONS_MISMATCH;
                Err(Fault::protocol(object, code, "not the configured size"))
            }
        }
    }

    pub fn remove_lock_surface(&mut self, object: u32) {
        let surfaces = &mut self.resources.lock_surfaces;
        if let Some(at) = surfaces.iter().position(|l| l.object == object) {
            let surface = surfaces.remove(at).surface;
            if let Some(s) = self.resources.surfaces.get_mut(surface) {
                s.shown = false;
            }
            self.shared.changed = true;
        }
    }
}

impl Server {
    pub fn locked(&self) -> bool {
        self.shared.lock.covered()
    }

    /// The holder's surfaces, oldest first.
    pub(super) fn lock_surfaces(&self) -> impl Iterator<Item = (ClientId, &LockSurface)> {
        let holder = self.shared.lock.holder();
        let client = holder.and_then(|h| Some((h, self.clients.get(h.client)?)));
        client.into_iter().flat_map(|(holder, client)| {
            let all = client.resources.lock_surfaces.iter();
            let its = all.filter(move |l| l.lock == holder.object);
            its.map(move |l| (holder.client, l))
        })
    }

    /// Appends what covers the monitor of registry name `output`, lying at
    /// `bounds`, besides the blank.
    pub fn compose_lock(&self, output: u32, bounds: Rect, out: &mut Vec<Element>) {
        for (id, lock) in self.lock_surfaces().filter(|(_, l)| l.output == output) {
            if let Some(client) = self.client(id) {
                self.compose_tree(id, client, lock.surface, (bounds.loc.x, bounds.loc.y), out);
            }
        }
    }

    /// The lock surface, or subsurface of one, that takes input at `point`.
    pub fn lock_hit(&self, point: Point) -> Option<Hit> {
        let mut found = None;
        for (id, lock) in self.lock_surfaces() {
            // One whose monitor is gone is nowhere.
            let Some(output) = self.shared.outputs.get(lock.output) else {
                continue;
            };
            let at = output.info.position;
            let hit = self.client(id);
            found = hit
                .and_then(|c| self.hit_tree(id, c, lock.surface, at, point))
                .or(found);
        }
        found
    }

    /// The surface the keyboard belongs to while covered: the holder's lock
    /// surface on the focused monitor, else its first on any.
    pub(in crate::server) fn lock_keyboard(&self) -> Option<(ClientId, u32)> {
        let outputs = &self.shared.outputs;
        let there = || {
            self.lock_surfaces()
                .filter(|(_, l)| outputs.get(l.output).is_some())
        };
        let focused = self.shared.focused_output;
        let chosen = there().find(|(_, l)| Some(l.output) == focused);
        let (id, lock) = chosen.or_else(|| there().next())?;
        let surface = self.client(id)?.resources.surfaces.get(lock.surface)?;
        Some((id, surface.object))
    }

    /// Covers the screen with no locker yet.
    pub fn cover(&mut self) {
        self.shared.lock.cover();
        self.shared.changed = true;
    }

    /// Covers or uncovers the monitor as the lock now says.
    pub(in crate::server) fn settle_lock(&mut self, covered: bool) {
        for index in 0..self.clients.capacity() {
            let id = self.clients.handle_at(index);
            if let Some(client) = id.and_then(|id| self.clients.get_mut(id)) {
                client.resources.surfaces.curtain = covered;
            }
        }
        if covered != self.shared.lock.applied {
            self.shared.lock.applied = covered;
            self.shared.changed = true;
            if covered {
                self.take_the_seat();
            }
        }
    }

    /// The screen is being covered: the windows lose the pointer.
    fn take_the_seat(&mut self) {
        self.drag_abort();
        self.shared.seat.buttons.clear();
        self.pointer_to(None, None);
    }

    /// Tells the holder the screen is locked.
    pub(in crate::server) fn tell_locked(&mut self, who: Option<LockRef>) {
        let Some(who) = who else {
            return;
        };
        self.on_client(who.client, |cx| match cx.resources.data(who.object) {
            Data::SessionLock => cx.send(who.object, |out| lock_v1::ev::locked(out, who.object)),
            _ => Ok(()),
        });
    }

    /// A picture of monitor `monitor`, covered, has been drawn.
    pub fn lock_drawn(&mut self, monitor: u32) {
        let pictures = self.shared.composed;
        self.shared.lock.drawn(monitor, pictures);
    }

    /// A frame was shown on `monitor`, or on all.
    pub fn lock_frame(&mut self, monitor: Option<u32>) {
        self.shared.lock.frame(monitor);
    }

    /// The display of `monitor` answered for picture `picture`.
    pub fn lock_answered(&mut self, monitor: u32, picture: u32, shown: bool) {
        self.shared.lock.answered(monitor, picture.into(), shown);
        // Never shown: the cover has to be drawn again.
        self.shared.changed |= self.shared.lock.undrawn(monitor);
    }

    /// Whether the holder still waits for a picture of `monitor` covered.
    pub fn lock_undrawn(&self, monitor: u32) -> bool {
        self.shared.lock.undrawn(monitor)
    }

    /// Monitor `monitor` is gone, or shows nothing of ours any more.
    pub fn lock_left(&mut self, monitor: u32) {
        self.shared.lock.left(monitor);
    }

    /// Tells the holder the screen is locked, if each of `monitors` has shown
    /// it covered.
    pub fn lock_confirm(&mut self, monitors: impl Iterator<Item = u32>) {
        let told = self.shared.lock.confirm(monitors);
        self.tell_locked(told);
    }
}
