//! One client's commits that wait: for the GPU to be done with their
//! buffers, for a refresh, or for their time. Those of one surface take effect
//! in the order they were made. Nothing else the client asks waits for them,
//! but the few requests whose meaning a waiting commit can change
//! ([`Cx::settled`]): the client is then not read until it took effect.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use super::{Client, ClientId, Clocks, Cx, Fault, Resources, Server};
use crate::handlers;
use crate::shell::{Asked, XdgId};
use crate::surface::{Aside, Delta, SurfaceId, Surfaces};

/// The most commits of one surface that wait, and of all of a client: with so
/// many its requests are left unread, so that it slows down by itself.
const MOST_BEHIND: usize = 16;
const MOST_HELD: usize = 256;

/// The most descriptors all of them wait for. A buffer beyond that is shown
/// as it is.
const MOST_FENCES: usize = 1024;

/// What a commit waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waits {
    /// Its buffers to be ready.
    Fence,
    /// The surface's `fifo-v1` barrier to clear.
    Barrier,
    /// The time it names, which the display's refreshes turn into the time it
    /// may take effect.
    Time,
    /// Only the commits before it.
    Turn,
}

#[derive(Debug)]
struct Held {
    /// The `wl_surface` that committed.
    object: u32,
    surface: SurfaceId,
    aside: Aside,
    /// Each readable once a buffer is ready.
    fences: Vec<OwnedFd>,
    /// What its `xdg_surface` had asked for by then, and acknowledged.
    asked: Option<(XdgId, Asked, u64)>,
}

#[derive(Debug, Default)]
pub struct Queue {
    /// Oldest first.
    held: Vec<Held>,
    /// Done with, for their lists' memory.
    spare: Vec<Held>,
    /// What the commit being looked at waits for.
    fresh: Vec<OwnedFd>,
    /// What synchronized subsurfaces committed waits for: the commit that
    /// brings that into effect takes these along.
    cached: Vec<(SurfaceId, OwnedFd)>,
    /// The client is not read until a commit took effect, or until a buffer
    /// among `cached` is ready.
    pub(super) stalled: bool,
    for_cached: bool,
    /// The request to be read next has been read and traced once.
    pub(super) again: bool,
}

impl Queue {
    /// Whether commits of `surface` wait.
    fn has(&self, surface: SurfaceId) -> bool {
        self.held.iter().any(|h| h.surface == surface)
    }

    /// The oldest waiting commit of each surface that has any.
    fn first(&self) -> impl Iterator<Item = (usize, &Held)> {
        let all = self.held.iter().enumerate();
        all.filter(|&(at, h)| !self.held[..at].iter().any(|o| o.surface == h.surface))
    }

    /// Whether the client may not add to them for now.
    pub(super) fn full(&self) -> bool {
        let behind = |of| self.held.iter().filter(|h| h.surface == of).count();
        self.held.len() >= MOST_HELD || self.held.iter().any(|h| behind(h.surface) >= MOST_BEHIND)
    }

    /// The client is read again, if it may be.
    pub(super) fn go_on(&mut self) {
        self.stalled = self.full();
        self.for_cached = false;
    }

    /// The commit being looked at waits for `fence`.
    pub fn wait_for(&mut self, fence: OwnedFd) {
        let held = self.held.iter().map(|h| h.fences.len()).sum::<usize>();
        if held + self.cached.len() + self.fresh.len() < MOST_FENCES {
            self.fresh.push(fence);
        }
    }

    /// The commit being looked at is a synchronized subsurface's: what it
    /// waits for, whoever takes it along will. `anew`: it attaches, so what
    /// was there before is never shown.
    pub fn leave_to_parent(&mut self, surface: SurfaceId, anew: bool) {
        if anew {
            self.cached.retain(|(of, _)| *of != surface);
        }
        let fresh = self.fresh.drain(..);
        self.cached.extend(fresh.map(|fence| (surface, fence)));
    }

    /// Whether what `surface` committed waits for its parent and the GPU.
    pub fn left(&self, surface: SurfaceId) -> bool {
        self.cached.iter().any(|(of, _)| *of == surface)
    }

    /// Fences of what waits for no parent any more are done with.
    pub fn forget_uncached(&mut self, surfaces: &Surfaces) {
        let cached = |of| surfaces.get(of).is_some_and(|s| s.has_cache);
        self.cached.retain(|(of, _)| cached(*of));
    }

    fn take_along(&mut self, root: SurfaceId, surfaces: &Surfaces) {
        let mine = |&mut (of, _): &mut (SurfaceId, _)| surfaces.takes_along(root, of);
        let taken = self.cached.extract_if(.., mine);
        self.fresh.extend(taken.map(|(_, fence)| fence));
    }
}

impl Resources {
    /// What a commit `of` a surface waits for besides those before it;
    /// `fenced` says whether its buffers are not ready.
    fn waits(
        &self,
        (surface, of): (SurfaceId, &Delta),
        fenced: bool,
        (clocks, now): (&Clocks, Duration),
    ) -> Option<Waits> {
        let surfaces = &self.surfaces;
        // Out of sight, no time brings it on.
        let early = |target| {
            let due = clocks.release_at(surfaces.output_of(surface), target);
            surfaces.parked(surface, of) || due > now
        };
        match surfaces.timed(surface, of) {
            _ if surfaces.barred(surface, of) => Some(Waits::Barrier),
            Some(target) if early(target) => Some(Waits::Time),
            _ => fenced.then_some(Waits::Fence),
        }
    }

    /// The place in the queue of a commit that waits for nothing more.
    fn ready(&self, clocks: &Clocks, now: Duration) -> Option<usize> {
        let mut first = self.queue.first();
        let free = first.find(|(_, h)| {
            let of = h.aside.own();
            let fenced = !h.fences.is_empty();
            of.is_none_or(|of| self.waits((h.surface, of), fenced, (clocks, now)).is_none())
        });
        free.map(|(at, _)| at)
    }

    /// When the first commit waiting for its time is due.
    fn due(&self, clocks: &Clocks) -> Option<Duration> {
        let surfaces = &self.surfaces;
        let due = self.queue.first().filter_map(|(_, h)| {
            let of = h.aside.own()?;
            let waits = surfaces.barred(h.surface, of) || surfaces.parked(h.surface, of);
            let target = surfaces.timed(h.surface, of).filter(|_| !waits)?;
            // One due already waits for its buffer, or is seen to this turn.
            let fenced = !h.fences.is_empty();
            let due = clocks.release_at(surfaces.output_of(h.surface), target);
            (!fenced).then_some(due)
        });
        due.min()
    }
}

impl Cx<'_> {
    /// What the commit being made of `surface` has to wait for; the fences of
    /// what it takes along are with its own.
    pub(crate) fn has_to_wait(&mut self, surface: SurfaceId) -> Option<Waits> {
        let resources = &mut *self.resources;
        resources.queue.take_along(surface, &resources.surfaces);
        let of = &resources.surfaces.get(surface)?.pending;
        let fenced = !resources.queue.fresh.is_empty();
        let time = (&self.shared.clocks, self.shared.now);
        let waits = resources.waits((surface, of), fenced, time);
        waits.or_else(|| resources.queue.has(surface).then_some(Waits::Turn))
    }

    /// Sets the commit being made of `surface`, the object `object`, aside
    /// until it need not wait.
    pub(crate) fn hold_commit(&mut self, object: u32, surface: SurfaceId) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        let queue = &mut resources.queue;
        let mut held = queue.spare.pop().unwrap_or_else(|| Held {
            object,
            surface,
            aside: Aside::default(),
            fences: Vec::new(),
            asked: None,
        });
        (held.object, held.surface) = (object, surface);
        std::mem::swap(&mut held.fences, &mut queue.fresh);
        let xdg = resources.shell.of_surface(surface);
        let asked = xdg.and_then(|xdg| Some((xdg, resources.shell.get_mut(xdg)?)));
        held.asked = asked.map(|(xdg, x)| (xdg, x.asked.take(), x.serials.acks()));
        let effects = &mut resources.effects;
        resources
            .surfaces
            .set_aside(surface, &mut held.aside, effects);
        queue.held.push(held);
        queue.stalled |= queue.full();
        self.settle_surfaces()
    }

    /// The commit in place `at` of the queue takes effect.
    fn apply_held(&mut self, at: usize) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        let mut held = resources.queue.held.remove(at);
        held.fences.clear();
        let effects = &mut resources.effects;
        resources.surfaces.bring(&mut held.aside, effects);
        self.trade_asked(&mut held);
        let acks = held.asked.map(|(_, _, acks)| acks);
        let done = handlers::wl_surface::apply(self, (held.object, held.surface), acks);
        self.trade_asked(&mut held);
        self.resources.surfaces.put_back(&mut held.aside);
        self.resources.queue.spare.push(held);
        done
    }

    /// The same for what its window asked for.
    fn trade_asked(&mut self, held: &mut Held) {
        if let Some((xdg, asked, _)) = &mut held.asked
            && let Some(x) = self.resources.shell.get_mut(*xdg)
        {
            std::mem::swap(&mut x.asked, asked);
        }
    }

    /// Commits of `surface` that wait never take effect: it is gone, or what
    /// it was used as is.
    pub(crate) fn forget_commits(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        let queue = &mut resources.queue;
        queue.cached.retain(|(of, _)| *of != surface);
        for mut held in queue.held.extract_if(.., |h| h.surface == surface) {
            held.aside.give_up(&mut resources.effects);
            held.fences.clear();
            queue.spare.push(held);
        }
        self.settle_surfaces()
    }

    /// Whether a request that means something else before a waiting commit of
    /// `surface` than after it may be answered now. If not, it is read again
    /// once that took effect: ask before anything is done.
    pub fn settled(&self, surface: SurfaceId) -> Result<(), Fault> {
        match self.resources.queue.has(surface) {
            true => Err(Fault::Later),
            false => Ok(()),
        }
    }

    /// The same for the whole tree `surface` is in.
    pub fn tree_settled(&self, surface: SurfaceId) -> Result<(), Fault> {
        let surfaces = &self.resources.surfaces;
        let root = surfaces.root(surface);
        let mut held = self.resources.queue.held.iter();
        match held.any(|h| surfaces.root(h.surface) == root) {
            true => Err(Fault::Later),
            false => Ok(()),
        }
    }

    /// The same for a request that brings what subsurfaces in that tree
    /// committed into effect with no commit of a parent: their buffers have
    /// to be ready, too.
    pub fn tree_drawn(&mut self, surface: SurfaceId) -> Result<(), Fault> {
        self.tree_settled(surface)?;
        let surfaces = &self.resources.surfaces;
        let root = surfaces.root(surface);
        let queue = &mut self.resources.queue;
        let mut cached = queue.cached.iter();
        queue.for_cached = cached.any(|&(of, _)| surfaces.root(of) == root);
        match queue.for_cached {
            true => Err(Fault::Later),
            false => Ok(()),
        }
    }
}

impl Client {
    /// How many of its commits wait.
    pub fn waiting(&self) -> usize {
        self.resources.queue.held.len()
    }

    /// How many buffers they and its subsurfaces still wait for.
    pub fn fences(&self) -> usize {
        let queue = &self.resources.queue;
        queue.held.iter().map(|h| h.fences.len()).sum::<usize>() + queue.cached.len()
    }

    /// Whether its requests are left unread until one took effect.
    pub fn stalled(&self) -> bool {
        self.resources.queue.stalled
    }

    /// What is to be watched for its waiting commits, each with the
    /// `wl_surface`: one of each surface, the next once that is ready.
    pub fn held_fences(&self) -> impl Iterator<Item = (u32, BorrowedFd<'_>)> {
        let Resources {
            queue, surfaces, ..
        } = &self.resources;
        let first = queue.first();
        let held = first.filter_map(|(_, h)| Some((h.object, h.fences.last()?.as_fd())));
        // One after the other: all of them have to be ready.
        let cached = queue.cached.first().filter(|_| queue.for_cached);
        held.chain(cached.and_then(|(of, fence)| {
            let object = surfaces.get(*of)?.object;
            Some((object, fence.as_fd()))
        }))
    }
}

impl Server {
    /// A buffer the first waiting commit of `surface` waited for is ready: it
    /// takes effect, unless it has to wait for something else. Or one of a
    /// synchronized subsurface, that a request waits for.
    pub fn resume(&mut self, id: ClientId, surface: u32) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        let Resources {
            queue, surfaces, ..
        } = &mut client.resources;
        if let Some(held) = queue.held.iter_mut().find(|h| h.object == surface) {
            held.fences.pop();
            self.take_effect(id);
            return;
        }
        let of = |of| surfaces.get(of).is_some_and(|s| s.object == surface);
        if let Some(at) = queue.cached.iter().position(|&(s, _)| of(s)) {
            queue.cached.remove(at);
            self.dispatch(id);
        }
    }

    /// Has the commits of a client that wait for nothing more take effect,
    /// and what it sent run that waited for them; whether there were any.
    fn take_effect(&mut self, id: ClientId) -> bool {
        let mut any = false;
        while let Some(client) = self.clients.get_mut(id)
            && let Some(at) = client.resources.ready(&self.shared.clocks, self.shared.now)
        {
            any = true;
            client.resources.asked = true;
            let applied = client.with_cx(id, &mut self.shared, |cx| cx.apply_held(at));
            if let Err(fault) = applied {
                self.fail(id, fault);
                return any;
            }
        }
        if any && self.clients.get(id).is_some_and(Client::stalled) {
            self.dispatch(id);
        }
        any
    }

    /// When the first commit waiting for its time is due.
    pub fn commit_deadline(&self) -> Option<Duration> {
        let clocks = &self.shared.clocks;
        let due = self.clients().filter_map(|(_, c)| c.resources.due(clocks));
        due.min()
    }

    /// Has the commits take effect that waited for a barrier that stands no
    /// more, or for a time that has come; whether there were any.
    pub fn release_waits(&mut self) -> bool {
        let mut any = false;
        for index in 0..self.clients.capacity() {
            if let Some(id) = self.clients.handle_at(index) {
                any |= self.take_effect(id);
            }
        }
        any
    }
}
