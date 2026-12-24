//! A commit that waits. What it asked for, of its surface and of the
//! synchronized ones below that had committed for it, is set aside until it
//! takes effect; what is asked for meanwhile gathers for the next as ever.
//! It takes effect by changing places with that for as long as any commit
//! takes. Pure.

use super::{Delta, Effect, SurfaceId, Surfaces};

/// One surface's share.
#[derive(Debug)]
struct Part {
    surface: SurfaceId,
    /// The committed surface's own state, or what one below had cached.
    delta: Delta,
    /// Whether there was a cache, and whether there is one in `delta` now.
    takes: bool,
    cached: bool,
    /// The place under its parent, and the order of those under it.
    position: (i32, i32),
    stack: Vec<SurfaceId>,
}

/// Kept for the next commit once this one is done, with its lists' memory.
#[derive(Debug, Default)]
pub struct Aside {
    parts: Vec<Part>,
    used: usize,
}

impl Aside {
    fn add(&mut self, surface: SurfaceId) -> &mut Part {
        if self.used == self.parts.len() {
            self.parts.push(Part {
                surface,
                delta: Delta::default(),
                takes: false,
                cached: false,
                position: (0, 0),
                stack: Vec::new(),
            });
        }
        self.used += 1;
        let part = &mut self.parts[self.used - 1];
        part.surface = surface;
        part.stack.clear();
        part
    }

    /// What the committed surface itself asked for.
    pub fn own(&self) -> Option<&Delta> {
        self.parts[..self.used].first().map(|p| &p.delta)
    }

    /// Gives it all up: it never takes effect.
    pub fn give_up(&mut self, out: &mut Vec<Effect>) {
        for part in &mut self.parts[..self.used] {
            part.delta.drop_held(out);
            part.delta = Delta::default();
        }
        self.used = 0;
    }
}

impl Surfaces {
    /// Whether a commit of `root` brings into effect what `below` committed
    /// for it.
    pub fn takes_along(&self, root: SurfaceId, below: SurfaceId) -> bool {
        let mut at = below;
        for _ in 0..super::MAX_DEPTH {
            let Some(s) = self.get(at).filter(|s| s.has_cache) else {
                return false;
            };
            match s.link {
                Some(link) if link.parent == root => return true,
                Some(link) => at = link.parent,
                None => return false,
            }
        }
        false
    }

    /// Sets a commit of `root` aside, into one that is empty.
    pub fn set_aside(&mut self, root: SurfaceId, aside: &mut Aside, out: &mut Vec<Effect>) {
        aside.used = 0;
        let Some(s) = self.all.get_mut(root) else {
            return;
        };
        let own = aside.add(root);
        std::mem::swap(&mut s.pending, &mut own.delta);
        own.delta.keep(out);
        own.stack.clone_from(&s.next_stack);
        let mut at = 0;
        while at < aside.used {
            let mut index = 0;
            while let Some(&child) = aside.parts[at].stack.get(index) {
                index += 1;
                let Some(s) = self.all.get_mut(child) else {
                    continue;
                };
                let Some(link) = s.link.filter(|_| child != aside.parts[at].surface) else {
                    continue;
                };
                let part = aside.add(child);
                part.position = link.next_position;
                part.takes = std::mem::take(&mut s.has_cache);
                part.cached = part.takes;
                if part.takes {
                    std::mem::swap(&mut s.cached, &mut part.delta);
                    part.stack.clone_from(&s.next_stack);
                }
            }
            at += 1;
        }
    }

    /// Has what was set aside change places with what was asked for since.
    /// Committing its surface then takes it into effect. What is gone of
    /// the surfaces meanwhile is left out.
    pub fn bring(&mut self, aside: &mut Aside, out: &mut Vec<Effect>) {
        for at in 0..aside.used {
            let part = &mut aside.parts[at];
            let of = part.surface;
            let under = |c: SurfaceId| self.get(c).and_then(|s| s.link).map(|l| l.parent);
            part.stack.retain(|&c| c == of || under(c) == Some(of));
            if self.get(of).is_none_or(|s| at > 0 && s.link.is_none()) {
                part.delta.drop_held(out);
                part.delta = Delta::default();
                part.cached = false;
            }
        }
        self.exchange(aside);
        for part in &aside.parts[..aside.used] {
            // They have drawn what they were told to.
            if let Some(s) = self.all.get_mut(part.surface).filter(|_| part.takes) {
                s.told = false;
            }
        }
    }

    /// Puts what was asked for since back in its place, after the commit.
    pub fn put_back(&mut self, aside: &mut Aside) {
        self.exchange(aside);
        aside.used = 0;
    }

    fn exchange(&mut self, aside: &mut Aside) {
        for (at, part) in aside.parts[..aside.used].iter_mut().enumerate() {
            let Some(s) = self.all.get_mut(part.surface) else {
                continue;
            };
            if at == 0 {
                std::mem::swap(&mut s.pending, &mut part.delta);
                std::mem::swap(&mut s.next_stack, &mut part.stack);
                continue;
            }
            let Some(link) = s.link.as_mut() else {
                continue;
            };
            std::mem::swap(&mut link.next_position, &mut part.position);
            // What it committed since is not for this commit.
            std::mem::swap(&mut s.has_cache, &mut part.cached);
            if part.takes {
                std::mem::swap(&mut s.cached, &mut part.delta);
                std::mem::swap(&mut s.next_stack, &mut part.stack);
            }
        }
    }
}

#[cfg(test)]
mod tests;
