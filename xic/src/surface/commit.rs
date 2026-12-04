//! What `commit` does: apply, or cache for a synchronized subsurface, and
//! take along the cached state of children.

use super::{Effect, SurfaceId, Surfaces};

/// The buffer's size is not a multiple of the buffer scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSize;

impl Surfaces {
    fn size_fits(&self, id: SurfaceId) -> bool {
        let Some(s) = self.get(id) else {
            return true;
        };
        let cached = (s.cached.attach, s.cached.scale);
        let scale = s.pending.scale.or(cached.1).unwrap_or(s.current.scale);
        let attach = s.pending.attach.or(cached.0).unwrap_or(s.current.buffer);
        attach.is_none_or(|a| a.width % scale == 0 && a.height % scale == 0)
    }

    pub fn commit(&mut self, id: SurfaceId, out: &mut Vec<Effect>) -> Result<(), InvalidSize> {
        if !self.size_fits(id) {
            return Err(InvalidSize);
        }
        let synchronized = self.synchronized(id);
        let Some(s) = self.all.get_mut(id) else {
            return Ok(());
        };
        if synchronized {
            s.cached.absorb(&mut s.pending, out);
            s.has_cache = true;
        } else if s.has_cache {
            s.cached.absorb(&mut s.pending, out);
            self.apply_cache(id, out);
        } else {
            s.pending.apply(false, &mut s.current, out);
            self.took_effect(id, out);
        }
        Ok(())
    }

    pub(crate) fn apply_cache(&mut self, id: SurfaceId, out: &mut Vec<Effect>) {
        let Some(s) = self.all.get_mut(id) else {
            return;
        };
        if std::mem::take(&mut s.has_cache) {
            s.cached.apply(true, &mut s.current, out);
            self.took_effect(id, out);
        }
    }

    /// A surface's state changed: its children's order and positions change
    /// with it, and what they committed while waiting for it.
    fn took_effect(&mut self, id: SurfaceId, out: &mut Vec<Effect>) {
        let Some(s) = self.all.get_mut(id) else {
            return;
        };
        s.stack.clone_from(&s.next_stack);
        // Bounded by the depth of the tree.
        let mut index = 0;
        while let Some(&child) = self.get(id).and_then(|s| s.stack.get(index)) {
            index += 1;
            if child == id {
                continue;
            }
            if let Some(link) = self.all.get_mut(child).and_then(|c| c.link.as_mut()) {
                link.position = link.next_position;
            }
            self.apply_cache(child, out);
        }
    }
}
