//! Commits that wait for the GPU, each for its own buffers and for those of
//! the subsurfaces it takes along.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::time::Duration;

use client::{Seen, pool_file};
use sharing::{Sharing, sharing};
use wire::proto::{wl_subsurface, wl_surface};
use xic::backend::fence::Fake;
use xic::surface::dmabuf::XRGB;

struct Drawing {
    s: Sharing,
    fences: Fake,
    root: u32,
    child: u32,
    sub: u32,
}

/// A surface in sight with a synchronized subsurface, both with content.
fn drawing() -> Drawing {
    let (mut s, fences) = (sharing(4), Fake::default());
    s.server.use_fences(fences.clone());
    let graphics = s.graphics;
    let (root, _) = s.client.window(graphics);
    let child = s.client.surface(graphics);
    let sub = s.client.subsurface(graphics, child, root);
    let buffer = s.client.buffer(graphics);
    s.client.attach(child, Some(buffer));
    s.client.commit(child);
    s.client.commit(root);
    s.client.show(&mut s.server, root, true);
    s.client.seen.clear();
    Drawing {
        s,
        fences,
        root,
        child,
        sub,
    }
}

impl Drawing {
    /// Commits a buffer still being written; the file that ends that, and the
    /// callback that tells once it is in effect.
    fn unfinished(&mut self, surface: u32) -> (OwnedFd, u32) {
        let file = pool_file(1024);
        self.fences.start(&file).unwrap();
        let params = self.s.params();
        self.s.plane(params, 0, file.try_clone().unwrap(), 64, 0);
        let buffer = self.s.immediately(params, (16, 16), XRGB, 0);
        self.s.client.attach(surface, Some(buffer));
        let callback = self.s.client.frame(surface);
        self.s.client.commit(surface);
        (file, callback)
    }

    fn waiting(&mut self) -> usize {
        self.s.client.pump(&mut self.s.server);
        assert_eq!(self.s.client.error(), None);
        self.s.client.waiting(&self.s.server)
    }

    /// Whether what `callback` was committed with is in effect: a refresh
    /// then answers it.
    fn shown(&mut self, callback: u32) -> bool {
        self.s.server.frame();
        self.s.client.pump(&mut self.s.server);
        self.s.client.seen.contains(&Seen::Done(callback))
    }

    fn no_spinning(&mut self) {
        let turns = self.s.server.turn(Some(Duration::ZERO)).unwrap();
        assert_eq!(turns, 0, "no spinning");
    }
}

#[test]
fn of_two_surfaces_the_one_done_first_goes_first() {
    let mut d = drawing();
    let graphics = d.s.graphics;
    let (other, _) = d.s.client.window(graphics);
    d.s.client.show(&mut d.s.server, other, true);
    let (slow, first) = d.unfinished(d.root);
    let (quick, second) = d.unfinished(other);
    assert_eq!(d.waiting(), 2);
    d.no_spinning();
    d.fences.finish(&quick).unwrap();
    assert_eq!(d.waiting(), 1);
    assert!(d.shown(second) && !d.shown(first));
    d.fences.finish(&slow).unwrap();
    assert_eq!(d.waiting(), 0);
    assert!(d.shown(first));
}

#[test]
fn a_parents_commit_waits_for_the_buffer_of_its_synchronized_subsurface() {
    let mut d = drawing();
    let (file, callback) = d.unfinished(d.child);
    assert_eq!(d.waiting(), 0, "it waits for its parent anyway");
    d.s.client.commit(d.root);
    assert_eq!(d.waiting(), 1);
    assert!(!d.shown(callback));
    d.fences.finish(&file).unwrap();
    assert_eq!(d.waiting(), 0);
    assert!(d.shown(callback));
}

#[test]
fn a_buffer_replaced_before_the_parent_commits_is_not_waited_for() {
    let mut d = drawing();
    let _never = d.unfinished(d.child);
    let (graphics, child) = (d.s.graphics, d.child);
    let ready = d.s.client.buffer(graphics);
    d.s.client.attach(child, Some(ready));
    let callback = d.s.client.frame(child);
    d.s.client.commit(child);
    d.s.client.commit(d.root);
    assert_eq!(d.waiting(), 0);
    assert!(d.shown(callback));
}

/// Going its own way brings what it had committed into effect at once: not
/// before that is drawn.
#[test]
fn a_subsurface_goes_its_own_way_only_once_its_buffer_is_ready() {
    let mut d = drawing();
    let (file, callback) = d.unfinished(d.child);
    let sub = d.sub;
    d.s.client
        .send(|out| wl_subsurface::req::set_desync(out, sub));
    let after = d.s.client.sync();
    assert_eq!(d.waiting(), 0);
    assert!(!d.shown(callback), "half drawn");
    assert!(!d.s.client.seen.contains(&Seen::Done(after)));
    d.no_spinning();
    d.fences.finish(&file).unwrap();
    assert_eq!(d.waiting(), 0);
    assert!(d.s.client.seen.contains(&Seen::Done(after)));
    assert!(d.shown(callback));
}

/// With its parent gone nobody sees it: nothing is waited for, and nothing
/// left behind.
#[test]
fn a_parent_destroyed_leaves_no_fence_of_those_below_it() {
    let mut d = drawing();
    let (_never, _) = d.unfinished(d.child);
    let root = d.root;
    d.s.client.send(|out| wl_surface::req::destroy(out, root));
    let after = d.s.client.sync();
    assert_eq!(d.waiting(), 0);
    assert!(d.s.client.seen.contains(&Seen::Done(after)));
    let client = d.s.server.server().client(d.s.client.id).unwrap();
    assert_eq!(client.fences(), 0);
}
