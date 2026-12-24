//! The subsurface tree: parents and children, stacking order, positions and
//! synchronization. It stays acyclic and at most [`MAX_DEPTH`] deep.

use super::{Effect, Role, SurfaceId, Surfaces};

/// The most ancestors a surface may have: walks and recursions stay short
/// whatever a client builds.
pub const MAX_DEPTH: usize = 32;
/// The most subsurfaces one client may have at once: a commit or a change of
/// synchronization may visit a whole tree.
pub const MAX_SUBSURFACES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub parent: SurfaceId,
    pub sync: bool,
    /// Relative to the parent.
    pub position: (i32, i32),
    pub(crate) next_position: (i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeError {
    /// The surface has another role, or is a subsurface already.
    BadSurface,
    /// The parent is the surface itself or below it.
    BadParent,
    TooDeep,
    TooMany,
    /// Not a sibling or the parent.
    BadSibling,
}

impl Surfaces {
    pub fn root(&self, id: SurfaceId) -> SurfaceId {
        let mut at = id;
        for _ in 0..MAX_DEPTH {
            match self.get(at).and_then(|s| s.link) {
                Some(link) => at = link.parent,
                None => break,
            }
        }
        at
    }

    /// `id` itself or one of its ancestors is `of`.
    fn descends(&self, id: SurfaceId, of: SurfaceId) -> bool {
        let mut at = Some(id);
        for _ in 0..=MAX_DEPTH {
            match at {
                Some(found) if found == of => return true,
                Some(found) => at = self.get(found).and_then(|s| s.link).map(|l| l.parent),
                None => break,
            }
        }
        false
    }

    pub fn depth(&self, id: SurfaceId) -> usize {
        let mut at = id;
        let mut depth = 0;
        while let Some(link) = self.get(at).and_then(|s| s.link) {
            depth += 1;
            at = link.parent;
            if depth > MAX_DEPTH {
                break;
            }
        }
        depth
    }

    /// The most levels below `id`.
    fn height(&self, id: SurfaceId) -> usize {
        let children = self.get(id).map(|s| s.next_stack.as_slice());
        let below = children.unwrap_or_default().iter().filter(|&&c| c != id);
        below.map(|&c| self.height(c) + 1).max().unwrap_or(0)
    }

    /// Makes `child` a synchronized subsurface on top of `parent`'s others,
    /// from the parent's next state on.
    pub fn link(&mut self, child: SurfaceId, parent: SurfaceId) -> Result<(), TreeError> {
        let found = self.get(child).ok_or(TreeError::BadSurface)?;
        if found.sub_object || !matches!(found.role, Role::None | Role::Subsurface) {
            return Err(TreeError::BadSurface);
        }
        if self.get(parent).is_none() || self.descends(parent, child) {
            return Err(TreeError::BadParent);
        }
        if self.depth(parent) + 1 + self.height(child) > MAX_DEPTH {
            return Err(TreeError::TooDeep);
        }
        if self.linked >= MAX_SUBSURFACES {
            return Err(TreeError::TooMany);
        }
        self.linked += 1;
        if let Some(s) = self.all.get_mut(child) {
            s.role = Role::Subsurface;
            s.sub_object = true;
            s.link = Some(Link {
                parent,
                sync: true,
                position: (0, 0),
                next_position: (0, 0),
            });
        }
        if let Some(p) = self.all.get_mut(parent) {
            p.next_stack.push(child);
        }
        Ok(())
    }

    /// Takes a surface out from under its parent at once; it is unmapped.
    pub fn unlink(&mut self, child: SurfaceId, out: &mut Vec<Effect>) {
        let Some(s) = self.all.get_mut(child) else {
            return;
        };
        s.sub_object = false;
        let Some(link) = s.link.take() else {
            return;
        };
        self.linked -= 1;
        if std::mem::take(&mut s.has_cache) {
            s.cached.drop_held(out);
        }
        if let Some(p) = self.all.get_mut(link.parent) {
            p.stack.retain(|&c| c != child);
            p.next_stack.retain(|&c| c != child);
        }
        self.release_waiting(child, out);
    }

    pub(super) fn orphan_children(&mut self, parent: SurfaceId, out: &mut Vec<Effect>) {
        let mut index = 0;
        while let Some(&child) = self.get(parent).and_then(|p| p.next_stack.get(index)) {
            index += 1;
            let found = self.all.get_mut(child);
            if let Some(s) = found.filter(|s| s.link.is_some_and(|l| l.parent == parent)) {
                s.link = None;
                self.linked -= 1;
                self.release_waiting(child, out);
            }
        }
    }

    pub fn set_position(&mut self, child: SurfaceId, x: i32, y: i32) {
        if let Some(link) = self.all.get_mut(child).and_then(|s| s.link.as_mut()) {
            link.next_position = (x, y);
        }
    }

    /// Restacks `child` just above or below a sibling or the parent, from the
    /// parent's next state on.
    pub fn place(
        &mut self,
        child: SurfaceId,
        beside: SurfaceId,
        above: bool,
    ) -> Result<(), TreeError> {
        let Some(link) = self.get(child).and_then(|s| s.link) else {
            return Ok(());
        };
        let parent = self.all.get_mut(link.parent);
        let stack = &mut parent.ok_or(TreeError::BadSibling)?.next_stack;
        if beside == child || !stack.contains(&beside) {
            return Err(TreeError::BadSibling);
        }
        stack.retain(|&c| c != child);
        let at = stack.iter().position(|&c| c == beside).unwrap_or(0);
        stack.insert(at + usize::from(above), child);
        Ok(())
    }

    /// Synchronized itself or through an ancestor.
    pub fn synchronized(&self, id: SurfaceId) -> bool {
        let mut at = id;
        for _ in 0..=MAX_DEPTH {
            match self.get(at).and_then(|s| s.link) {
                Some(link) if link.sync => return true,
                Some(link) => at = link.parent,
                None => break,
            }
        }
        false
    }

    pub fn set_sync(&mut self, child: SurfaceId, sync: bool, out: &mut Vec<Effect>) {
        let Some(link) = self.all.get_mut(child).and_then(|s| s.link.as_mut()) else {
            return;
        };
        let was = std::mem::replace(&mut link.sync, sync);
        if was && !sync {
            self.release_waiting(child, out);
        }
    }

    /// Whatever in this subtree no longer waits for a parent takes effect.
    fn release_waiting(&mut self, id: SurfaceId, out: &mut Vec<Effect>) {
        if self.synchronized(id) {
            return;
        }
        self.apply_cache(id, out);
        let mut index = 0;
        while let Some(&child) = self.get(id).and_then(|s| s.next_stack.get(index)) {
            index += 1;
            if child != id {
                self.release_waiting(child, out);
            }
        }
    }

    /// Panics unless the tree is acyclic, shallow enough and agrees with the
    /// stacks. Allocates nothing.
    pub fn check_tree(&self) {
        for (id, s) in self.iter() {
            assert!(self.depth(id) <= MAX_DEPTH, "{id:?} too deep or in a cycle");
            let own = s.next_stack.iter().filter(|&&c| c == id).count();
            assert_eq!(own, 1, "{id:?} is not once in its own stack");
            for &c in s.next_stack.iter().filter(|&&c| c != id) {
                let parent = self.get(c).and_then(|c| c.link).map(|l| l.parent);
                assert_eq!(parent, Some(id), "{id:?} stacks {c:?}, not its child");
            }
            if let Some(link) = s.link {
                let p = self.get(link.parent).expect("parent is live");
                let listed = p.next_stack.iter().filter(|&&c| c == id).count();
                assert_eq!(listed, 1, "{id:?} is not once under its parent");
            }
        }
    }
}
