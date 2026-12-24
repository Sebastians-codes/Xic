use super::*;
use crate::surface::Attached;
use crate::surface::shm::{Layout, Shm, XRGB8888};

/// A window with a synchronized subsurface, both in effect.
struct Tree {
    surfaces: Surfaces,
    shm: Shm<()>,
    root: SurfaceId,
    child: SurfaceId,
    out: Vec<Effect>,
}

impl Tree {
    fn new() -> Self {
        let mut surfaces = Surfaces::default();
        let (root, child) = (surfaces.create(), surfaces.create());
        surfaces.link(child, root).unwrap();
        let mut tree = Tree {
            surfaces,
            shm: Shm::default(),
            root,
            child,
            out: Vec::new(),
        };
        tree.commit(child);
        tree.commit(root);
        tree
    }

    fn buffer(&mut self, object: u32) -> Attached {
        let pool = self.shm.add_pool((), 64).unwrap();
        let layout = Layout {
            offset: 0,
            width: 4,
            height: 4,
            stride: 16,
            format: XRGB8888,
        };
        Attached {
            buffer: self.shm.create_buffer(pool, layout, object).unwrap(),
            width: 4,
            height: 4,
            release: None,
        }
    }

    fn pending(&mut self, id: SurfaceId) -> &mut Delta {
        &mut self.surfaces.get_mut(id).unwrap().pending
    }

    fn commit(&mut self, id: SurfaceId) {
        self.surfaces.commit(id, &mut self.out).unwrap();
    }

    /// A commit of the window that waits.
    fn hold(&mut self) -> Aside {
        let mut aside = Aside::default();
        self.surfaces
            .set_aside(self.root, &mut aside, &mut self.out);
        aside
    }

    fn apply(&mut self, mut aside: Aside) -> Aside {
        self.surfaces.bring(&mut aside, &mut self.out);
        self.commit(self.root);
        self.surfaces.put_back(&mut aside);
        self.surfaces.check_tree();
        aside
    }

    /// The buffers given back to the client by what was done so far.
    fn released(&mut self) -> Vec<u32> {
        let effects = std::mem::take(&mut self.out).into_iter();
        let freed = effects.filter_map(|e| match e {
            Effect::Hold(b) => {
                self.shm.hold(b);
                None
            }
            Effect::Drop(b, _) => self.shm.release(b),
            Effect::Discard(_) | Effect::Unseen(_) => None,
        });
        freed.collect()
    }

    /// What tells one commit from another here: the opacity in effect.
    fn shows(&self, id: SurfaceId) -> f32 {
        self.surfaces.get(id).unwrap().current.opacity
    }

    fn place(&self) -> (i32, i32) {
        let link = self.surfaces.get(self.child).unwrap().link;
        link.unwrap().position
    }
}

#[test]
fn what_waits_takes_effect_alone_and_what_came_after_is_still_to_be_committed() {
    let mut t = Tree::new();
    let root = t.root;
    t.pending(root).opacity = Some(0.5);
    t.pending(root).frames.push(7);
    let first = t.hold();
    t.pending(root).opacity = Some(0.25);
    assert_eq!(t.shows(root), 1.0, "it waits");
    t.apply(first);
    assert_eq!(t.shows(root), 0.5);
    assert_eq!(t.surfaces.get(root).unwrap().current.frames, [7]);
    t.commit(root);
    assert_eq!(t.shows(root), 0.25);
}

#[test]
fn it_takes_along_what_the_subsurface_had_committed_by_then_and_no_later() {
    let mut t = Tree::new();
    let (root, child) = (t.root, t.child);
    t.pending(child).opacity = Some(0.5);
    t.surfaces.set_position(child, 10, 10);
    assert!(!t.surfaces.takes_along(root, child), "not committed");
    t.commit(child);
    assert!(t.surfaces.takes_along(root, child));
    let first = t.hold();
    assert!(!t.surfaces.takes_along(root, child), "the first has it");
    t.pending(child).opacity = Some(0.25);
    t.surfaces.set_position(child, 20, 20);
    t.commit(child);
    let second = t.hold();
    t.apply(first);
    assert_eq!((t.shows(child), t.place()), (0.5, (10, 10)));
    t.apply(second);
    assert_eq!((t.shows(child), t.place()), (0.25, (20, 20)));
}

#[test]
fn a_subsurface_with_nothing_committed_by_then_keeps_what_it_commits_later() {
    let mut t = Tree::new();
    let (root, child) = (t.root, t.child);
    let first = t.hold();
    t.pending(child).opacity = Some(0.5);
    t.commit(child);
    t.apply(first);
    assert_eq!(t.shows(child), 1.0, "it was for the next");
    assert!(t.surfaces.takes_along(root, child));
    t.commit(root);
    assert_eq!(t.shows(child), 0.5);
}

#[test]
fn a_subsurface_made_or_restacked_after_it_waits_for_the_next() {
    let mut t = Tree::new();
    let (root, child) = (t.root, t.child);
    let first = t.hold();
    let late = t.surfaces.create();
    t.surfaces.link(late, root).unwrap();
    t.surfaces.place(late, child, false).unwrap();
    let first = t.apply(first);
    assert_eq!(t.surfaces.get(root).unwrap().stack, [root, child]);
    assert_eq!(first.used, 0, "free for another");
    t.commit(root);
    assert_eq!(t.surfaces.get(root).unwrap().stack, [root, late, child]);
}

#[test]
fn its_buffer_is_kept_while_it_waits_and_given_back_once_replaced() {
    let mut t = Tree::new();
    let root = t.root;
    for object in [1, 2] {
        let buffer = t.buffer(object);
        t.pending(root).attach = Some(Some(buffer));
        let aside = t.hold();
        assert_eq!(t.released(), []);
        t.apply(aside);
        let before = if object == 1 { vec![] } else { vec![1] };
        assert_eq!(t.released(), before);
    }
    t.pending(root).attach = Some(None);
    t.commit(root);
    assert_eq!(t.released(), [2]);
}

#[test]
fn given_up_its_buffers_and_callbacks_go_back() {
    let mut t = Tree::new();
    let (root, child) = (t.root, t.child);
    for (id, object) in [(child, 1), (root, 2)] {
        let buffer = t.buffer(object);
        t.pending(id).attach = Some(Some(buffer));
        t.pending(id).frames.push(object);
        t.pending(id).scale = Some(2);
    }
    t.commit(child);
    let mut aside = t.hold();
    aside.give_up(&mut t.out);
    let discarded = t.out.iter().filter(|e| matches!(e, Effect::Discard(_)));
    assert_eq!(discarded.count(), 2);
    let mut released = t.released();
    released.sort_unstable();
    assert_eq!(released, [1, 2]);
    // Nothing of it is left for whoever takes its place.
    t.surfaces.set_aside(root, &mut aside, &mut t.out);
    t.apply(aside);
    assert_eq!(t.surfaces.get(root).unwrap().current.scale, 1);
}

#[test]
fn a_subsurface_gone_meanwhile_is_left_out_and_its_buffer_given_back() {
    let mut t = Tree::new();
    let (root, child) = (t.root, t.child);
    let buffer = t.buffer(1);
    t.pending(child).attach = Some(Some(buffer));
    t.commit(child);
    t.pending(root).opacity = Some(0.5);
    let aside = t.hold();
    assert_eq!(t.released(), []);
    t.surfaces.destroy(child, &mut t.out);
    t.apply(aside);
    assert_eq!((t.shows(root), t.released()), (0.5, vec![1]));
    assert_eq!(t.surfaces.get(root).unwrap().stack, [root]);
}
