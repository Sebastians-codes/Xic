//! Commits, caching and the subsurface tree.

use super::*;
use crate::surface::shm::{Layout, Shm, XRGB8888};

/// Surfaces with buffers to attach.
struct Client {
    surfaces: Surfaces,
    shm: Shm<()>,
    out: Vec<Effect>,
}

impl Client {
    fn new() -> Self {
        Client {
            surfaces: Surfaces::default(),
            shm: Shm::default(),
            out: Vec::new(),
        }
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
        let buffer = self.shm.create_buffer(pool, layout, object).unwrap();
        Attached {
            buffer,
            width: 4,
            height: 4,
            release: None,
        }
    }

    fn attach(&mut self, id: SurfaceId, buffer: Option<Attached>) {
        self.surfaces.get_mut(id).unwrap().pending.attach = Some(buffer);
    }

    fn frame(&mut self, id: SurfaceId, callback: u32) {
        let surface = self.surfaces.get_mut(id).unwrap();
        surface.pending.frames.push(callback);
    }

    /// Commits and returns the objects released by it.
    fn commit(&mut self, id: SurfaceId) -> Vec<u32> {
        self.surfaces.commit(id, &mut self.out).unwrap();
        self.released()
    }

    fn released(&mut self) -> Vec<u32> {
        let effects = std::mem::take(&mut self.out);
        let released = effects.into_iter().filter_map(|e| match e {
            Effect::Hold(b) => {
                self.shm.hold(b);
                None
            }
            Effect::Drop(b, _) => self.shm.release(b),
            Effect::Discard(_) | Effect::Unseen(_) => None,
        });
        released.collect()
    }

    /// A shown surface with content.
    fn window(&mut self, object: u32) -> SurfaceId {
        let id = self.surfaces.create();
        let buffer = self.buffer(object);
        self.attach(id, Some(buffer));
        self.commit(id);
        self.surfaces.get_mut(id).unwrap().shown = true;
        id
    }

    /// A subsurface of `parent` with content, mapped by a parent commit.
    fn sub(&mut self, parent: SurfaceId, object: u32) -> SurfaceId {
        let id = self.surfaces.create();
        self.surfaces.link(id, parent).unwrap();
        let buffer = self.buffer(object);
        self.attach(id, Some(buffer));
        self.commit(id);
        self.commit(parent);
        id
    }

    fn due(&mut self) -> Vec<u32> {
        let mut due = Vec::new();
        self.surfaces.take_frames(&mut due, Some(&mut Vec::new()));
        self.surfaces.check_tree();
        due
    }
}

#[test]
fn nothing_takes_effect_before_commit() {
    let mut c = Client::new();
    let id = c.surfaces.create();
    let buffer = c.buffer(1);
    c.attach(id, Some(buffer));
    assert!(!c.surfaces.mapped(id));
    c.commit(id);
    assert!(c.surfaces.mapped(id));
}

#[test]
fn a_replaced_buffer_is_released() {
    let mut c = Client::new();
    let id = c.window(1);
    let second = c.buffer(2);
    c.attach(id, Some(second));
    assert_eq!(c.commit(id), [1]);
    c.attach(id, None);
    assert_eq!(c.commit(id), [2]);
}

#[test]
fn the_buffer_in_use_is_not_released_by_committing_it_again() {
    let mut c = Client::new();
    let id = c.surfaces.create();
    let buffer = c.buffer(1);
    c.attach(id, Some(buffer));
    assert_eq!(c.commit(id), []);
    c.attach(id, Some(buffer));
    assert_eq!(c.commit(id), []);
}

#[test]
fn a_buffer_on_two_surfaces_waits_for_both() {
    let mut c = Client::new();
    let (a, b) = (c.surfaces.create(), c.surfaces.create());
    let buffer = c.buffer(1);
    for id in [a, b] {
        c.attach(id, Some(buffer));
        c.commit(id);
    }
    c.attach(a, None);
    assert_eq!(c.commit(a), []);
    c.surfaces.destroy(b, &mut c.out);
    assert_eq!(c.released(), [1]);
}

#[test]
fn frames_fire_for_visible_surfaces_only() {
    let mut c = Client::new();
    let id = c.window(1);
    c.frame(id, 7);
    c.commit(id);
    c.surfaces.get_mut(id).unwrap().shown = false;
    assert_eq!(c.due(), []);
    c.surfaces.get_mut(id).unwrap().shown = true;
    assert_eq!(c.due(), [7]);
    assert_eq!(c.due(), [], "once");
}

#[test]
fn an_unmapped_surface_gets_no_frames() {
    let mut c = Client::new();
    let id = c.surfaces.create();
    c.surfaces.get_mut(id).unwrap().shown = true;
    c.frame(id, 7);
    c.commit(id);
    assert_eq!(c.due(), []);
}

#[test]
fn a_synchronized_child_waits_for_its_parent() {
    let mut c = Client::new();
    let parent = c.window(1);
    let child = c.sub(parent, 2);
    c.frame(child, 7);
    let next = c.buffer(3);
    c.attach(child, Some(next));
    assert_eq!(c.commit(child), []);
    assert_eq!(c.due(), []);
    assert_eq!(c.commit(parent), [2]);
    assert_eq!(c.due(), [7]);
}

#[test]
fn a_cached_buffer_replaced_before_the_parent_commits_is_released() {
    let mut c = Client::new();
    let parent = c.window(1);
    let child = c.sub(parent, 2);
    for object in [3, 4] {
        let buffer = c.buffer(object);
        c.attach(child, Some(buffer));
        let released = c.commit(child);
        assert_eq!(released, if object == 4 { vec![3] } else { vec![] });
    }
}

/// The one below no longer waits for anybody once its parent goes its own way
/// or is gone.
#[test]
fn a_parent_taken_out_applies_what_was_waiting_below_it() {
    for destroyed in [false, true] {
        let mut c = Client::new();
        let (root, child, below) = (c.window(1), c.surfaces.create(), c.surfaces.create());
        c.surfaces.link(child, root).unwrap();
        c.surfaces.link(below, child).unwrap();
        c.surfaces.set_sync(below, false, &mut c.out);
        let buffer = c.buffer(2);
        c.attach(below, Some(buffer));
        c.commit(below);
        let shown = |c: &Client| c.surfaces.get(below).unwrap().current.buffer.is_some();
        assert!(!shown(&c), "it waits for the root");
        match destroyed {
            true => c.surfaces.destroy(child, &mut c.out),
            false => c.surfaces.unlink(child, &mut c.out),
        }
        assert!(shown(&c), "destroyed: {destroyed}");
        assert_eq!(c.released(), []);
    }
}

#[test]
fn desync_applies_what_was_waiting_also_below() {
    let mut c = Client::new();
    let parent = c.window(1);
    let child = c.sub(parent, 2);
    let grandchild = c.sub(child, 3);
    c.commit(parent);
    c.surfaces.set_sync(grandchild, false, &mut c.out);
    c.frame(grandchild, 7);
    c.commit(grandchild);
    assert_eq!(c.due(), [], "its parent is still synchronized");
    c.surfaces.set_sync(child, false, &mut c.out);
    c.released();
    assert_eq!(c.due(), [7]);
}

#[test]
fn a_child_follows_its_parents_visibility() {
    let mut c = Client::new();
    let parent = c.window(1);
    let child = c.sub(parent, 2);
    assert!(c.surfaces.visible(child));
    c.surfaces.get_mut(parent).unwrap().shown = false;
    assert!(!c.surfaces.visible(child));
    c.surfaces.get_mut(parent).unwrap().shown = true;
    c.attach(parent, None);
    c.commit(parent);
    assert!(!c.surfaces.mapped(child));
}

#[test]
fn position_and_order_take_effect_with_the_parent() {
    let mut c = Client::new();
    let parent = c.window(1);
    let a = c.sub(parent, 2);
    let b = c.sub(parent, 3);
    c.surfaces.set_position(a, 5, 6);
    c.surfaces.place(a, parent, false).unwrap();
    assert_eq!(c.surfaces.get(parent).unwrap().stack, [parent, a, b]);
    c.commit(parent);
    assert_eq!(c.surfaces.get(parent).unwrap().stack, [a, parent, b]);
    assert_eq!(c.surfaces.get(a).unwrap().link.unwrap().position, (5, 6));
}

#[test]
fn accepts_a_tree_and_rejects_cycles() {
    let mut c = Client::new();
    let [a, b, d] = [(); 3].map(|()| c.surfaces.create());
    assert_eq!(c.surfaces.link(b, a), Ok(()));
    assert_eq!(c.surfaces.link(d, b), Ok(()));
    assert_eq!(c.surfaces.link(a, a), Err(TreeError::BadParent));
    assert_eq!(c.surfaces.link(a, d), Err(TreeError::BadParent));
    c.due();
}

#[test]
fn accepts_a_surface_again_after_unlinking_and_rejects_a_second_link() {
    let mut c = Client::new();
    let [a, b, d] = [(); 3].map(|()| c.surfaces.create());
    c.surfaces.link(b, a).unwrap();
    assert_eq!(c.surfaces.link(b, d), Err(TreeError::BadSurface));
    c.surfaces.unlink(b, &mut c.out);
    assert_eq!(c.surfaces.link(b, d), Ok(()));
    c.surfaces.get_mut(a).unwrap().role = Role::Cursor;
    assert_eq!(c.surfaces.link(a, d), Err(TreeError::BadSurface));
}

#[test]
fn accepts_the_deepest_tree_and_rejects_deeper() {
    let mut c = Client::new();
    let chain: Vec<_> = (0..=MAX_DEPTH).map(|_| c.surfaces.create()).collect();
    for pair in chain.windows(2) {
        assert_eq!(c.surfaces.link(pair[1], pair[0]), Ok(()));
    }
    let more = c.surfaces.create();
    let tip = chain[MAX_DEPTH];
    assert_eq!(c.surfaces.link(more, tip), Err(TreeError::TooDeep));
    let root = chain[0];
    assert_eq!(c.surfaces.link(root, more), Err(TreeError::TooDeep));
    c.due();
}

#[test]
fn each_change_of_content_counts_and_says_what_it_damaged() {
    let mut c = Client::new();
    let id = c.window(1);
    let first = c.surfaces.get(id).unwrap().current.version;
    c.commit(id);
    assert_eq!(
        c.surfaces.get(id).unwrap().current.version,
        first,
        "nothing changed"
    );
    let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
    pending.damage.push(Rect::new(0, 0, 2, 2));
    pending.buffer_damage.push(Rect::new(10, 10, 3, 3));
    pending.scale = Some(2);
    c.commit(id);
    let current = &c.surfaces.get(id).unwrap().current;
    assert_eq!(current.version, first + 1);
    assert_eq!(current.recent[0], Rect::new(0, 0, 7, 7));
    assert_eq!(current.recent[1], EVERYTHING, "attached without saying");
}

#[test]
fn a_fade_counts_as_a_change_and_damages_no_content() {
    let mut c = Client::new();
    let id = c.window(1);
    let first = c.surfaces.get(id).unwrap().current.version;
    let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
    pending.feedback.push(9);
    c.commit(id);
    c.surfaces.get_mut(id).unwrap().pending.opacity = Some(0.5);
    c.surfaces.commit(id, &mut c.out).unwrap();
    assert!(matches!(c.out[..], [Effect::Unseen(9)]), "{:?}", c.out);
    let current = &c.surfaces.get(id).unwrap().current;
    assert_eq!((current.version, current.recent[0]), (first + 1, NOTHING));
    // What is drawn along with it is damage as ever.
    let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
    pending.opacity = Some(1.0);
    pending.damage.push(Rect::new(1, 1, 2, 2));
    c.commit(id);
    let current = &c.surfaces.get(id).unwrap().current;
    assert_eq!(current.recent[0], Rect::new(1, 1, 2, 2));
}

#[test]
fn buffer_damage_under_a_viewport_damages_the_whole_surface() {
    let mut c = Client::new();
    let id = c.window(1);
    c.surfaces.get_mut(id).unwrap().pending.destination = Some(Some((400, 400)));
    c.commit(id);
    // Where these buffer pixels show depends on the crop and the stretch.
    let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
    pending.buffer_damage.push(Rect::new(2, 2, 1, 1));
    c.commit(id);
    let current = &c.surfaces.get(id).unwrap().current;
    assert_eq!(current.recent[0], EVERYTHING);
}

#[test]
fn accepts_the_most_subsurfaces_and_rejects_more() {
    let mut c = Client::new();
    let parent = c.surfaces.create();
    let children: Vec<_> = (0..=MAX_SUBSURFACES).map(|_| c.surfaces.create()).collect();
    for &child in &children[..MAX_SUBSURFACES] {
        assert_eq!(c.surfaces.link(child, parent), Ok(()));
    }
    let last = children[MAX_SUBSURFACES];
    assert_eq!(c.surfaces.link(last, parent), Err(TreeError::TooMany));
    c.surfaces.unlink(children[0], &mut c.out);
    assert_eq!(c.surfaces.link(last, parent), Ok(()));
    c.surfaces.destroy(parent, &mut c.out);
    let other = c.surfaces.create();
    let freed = children[1];
    c.surfaces.get_mut(freed).unwrap().sub_object = false;
    assert_eq!(c.surfaces.link(freed, other), Ok(()), "all orphaned");
    c.due();
}

#[test]
fn only_siblings_and_the_parent_can_be_restacked_against() {
    let mut c = Client::new();
    let [parent, a, b, stranger] = [(); 4].map(|()| c.surfaces.create());
    c.surfaces.link(a, parent).unwrap();
    c.surfaces.link(b, parent).unwrap();
    assert_eq!(c.surfaces.place(a, b, true), Ok(()));
    for beside in [stranger, a] {
        let refused = c.surfaces.place(a, beside, true);
        assert_eq!(refused, Err(TreeError::BadSibling));
    }
}

#[test]
fn destroying_a_parent_leaves_children_unmapped() {
    let mut c = Client::new();
    let parent = c.window(1);
    let child = c.sub(parent, 2);
    c.surfaces.destroy(parent, &mut c.out);
    assert_eq!(c.released(), [1]);
    assert!(!c.surfaces.mapped(child));
    c.due();
}

#[test]
fn accepts_a_size_the_scale_divides_and_rejects_others() {
    let mut c = Client::new();
    let id = c.window(1);
    c.surfaces.get_mut(id).unwrap().pending.scale = Some(2);
    assert_eq!(c.surfaces.commit(id, &mut c.out), Ok(()));
    c.surfaces.get_mut(id).unwrap().pending.scale = Some(3);
    assert!(c.surfaces.commit(id, &mut c.out).is_err());
}

#[test]
fn a_viewport_crop_must_be_whole_or_scaled_and_inside_the_buffer() {
    let mut c = Client::new();
    let id = c.window(1);
    let mut crop = |source: [i32; 4], destination| {
        let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
        pending.source = Some(Some(source));
        pending.destination = Some(destination);
        c.surfaces.commit(id, &mut c.out)
    };
    // The buffer is 4x4.
    assert_eq!(crop([256, 256, 768, 768], None), Ok(()));
    assert_eq!(crop([0, 0, 384, 512], Some((9, 9))), Ok(()));
    assert_eq!(
        crop([0, 0, 384, 512], None),
        Err(CommitError::FractionalCrop)
    );
    assert_eq!(
        crop([512, 0, 768, 256], None),
        Err(CommitError::CropOutside)
    );
    assert_eq!(c.surfaces.get(id).unwrap().current.size(), Some((9, 9)));
}

#[test]
fn damage_named_in_a_turned_buffer_is_damaged_where_it_shows() {
    let mut c = Client::new();
    let id = c.window(1);
    // A quarter counter-clockwise: the surface's right edge is the buffer's
    // top.
    c.surfaces.get_mut(id).unwrap().pending.transform = Some(1);
    c.commit(id);
    let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
    pending.buffer_damage.push(Rect::new(0, 0, 1, 2));
    c.commit(id);
    let current = &c.surfaces.get(id).unwrap().current;
    assert_eq!(current.recent[0], Rect::new(2, 0, 2, 1));
}

#[test]
fn accepts_a_crop_that_fits_the_turned_buffer_and_rejects_it_unturned() {
    let mut c = Client::new();
    let id = c.window(1);
    let mut flat = c.buffer(2);
    flat.height = 2;
    for (transform, fits) in [(1, true), (0, false)] {
        c.attach(id, Some(flat));
        let pending = &mut c.surfaces.get_mut(id).unwrap().pending;
        pending.transform = Some(transform);
        // Two wide and four high.
        pending.source = Some(Some([0, 0, 512, 1024]));
        let committed = c.surfaces.commit(id, &mut c.out);
        assert_eq!(committed.is_ok(), fits, "{transform}");
        c.released();
    }
}

#[test]
fn each_shown_names_visible_surfaces_with_content_and_their_versions() {
    let mut c = Client::new();
    let id = c.window(1);
    let version = c.surfaces.get(id).unwrap().current.version;
    let mut seen = Vec::new();
    c.surfaces.each_shown(|s, v, size| seen.push((s, v, size)));
    assert_eq!(seen, [(id, version, (4, 4))]);
}

#[test]
fn each_shown_leaves_out_hidden_and_empty_surfaces() {
    let mut c = Client::new();
    let hidden = c.window(1);
    c.surfaces.get_mut(hidden).unwrap().shown = false;
    let empty = c.surfaces.create();
    c.commit(empty);
    c.surfaces.get_mut(empty).unwrap().shown = true;
    let mut seen = Vec::new();
    c.surfaces.each_shown(|s, _, _| seen.push(s));
    assert!(seen.is_empty(), "{seen:?}");
}
