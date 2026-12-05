//! What `commit` does: apply, or cache for a synchronized subsurface, and
//! take along the cached state of children.

use super::{Effect, SurfaceId, Surfaces, Transform};

/// Why a commit is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitError {
    /// The buffer's size is not a multiple of the buffer scale.
    InvalidSize,
    /// A viewport crop that is no whole number of pixels, without a size to
    /// scale it to.
    FractionalCrop,
    /// The crop reaches outside the buffer.
    CropOutside,
}

impl Surfaces {
    /// Checks the state the commit would lead to.
    fn admits(&self, id: SurfaceId) -> Result<(), CommitError> {
        let Some(s) = self.get(id) else {
            return Ok(());
        };
        let (pending, cached, now) = (&s.pending, &s.cached, &s.current);
        let scale = pending.scale.or(cached.scale).unwrap_or(now.scale);
        let attach = pending.attach.or(cached.attach).unwrap_or(now.buffer);
        if attach.is_some_and(|a| a.width % scale != 0 || a.height % scale != 0) {
            return Err(CommitError::InvalidSize);
        }
        let source = pending.source.or(cached.source).unwrap_or(now.source);
        let destination = pending.destination.or(cached.destination);
        let destination = destination.unwrap_or(now.destination);
        let Some([x, y, w, h]) = source else {
            return Ok(());
        };
        if destination.is_none() && (w % 256 != 0 || h % 256 != 0) {
            return Err(CommitError::FractionalCrop);
        }
        let within = |from: i32, length: i32, pixels: i32| {
            i64::from(from) + i64::from(length) <= i64::from(pixels / scale) * 256
        };
        // The crop is of the picture with the transform undone.
        let turn = pending.transform.or(cached.transform);
        let turn = Transform::from_wire(turn.unwrap_or(now.transform));
        match attach.map(|a| turn.turned((a.width, a.height))) {
            Some((width, height)) if !within(x, w, width) || !within(y, h, height) => {
                Err(CommitError::CropOutside)
            }
            _ => Ok(()),
        }
    }

    pub fn commit(&mut self, id: SurfaceId, out: &mut Vec<Effect>) -> Result<(), CommitError> {
        self.admits(id)?;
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
