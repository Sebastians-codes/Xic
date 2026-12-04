//! Rectangles, regions built from them, and bounded damage lists.

/// The most rectangle operations a region keeps; a client asking for more is
/// refused.
pub const MAX_OPS: usize = 256;
/// Past this many, damage collapses into its bounding box.
pub const MAX_DAMAGE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let within = |at: i32, from: i32, len: i32| {
            at >= from && i64::from(at) < i64::from(from) + i64::from(len)
        };
        within(x, self.x, self.width) && within(y, self.y, self.height)
    }

    /// The smallest rectangle holding both, as far as `i32` reaches.
    pub fn union(&self, other: &Rect) -> Rect {
        let end = |from: i32, len: i32| i64::from(from) + i64::from(len);
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = end(self.x, self.width).max(end(other.x, other.width));
        let bottom = end(self.y, self.height).max(end(other.y, other.height));
        let span = |to: i64, from: i32| i32::try_from(to - i64::from(from)).unwrap_or(i32::MAX);
        Rect::new(x, y, span(right, x), span(bottom, y))
    }
}

/// Starts as everything or nothing; rectangles are then added and taken away,
/// the latest winning.
#[derive(Debug, PartialEq, Eq, Default)]
pub struct Region {
    pub everything: bool,
    ops: Vec<(bool, Rect)>,
}

impl Clone for Region {
    fn clone(&self) -> Self {
        Region {
            everything: self.everything,
            ops: self.ops.clone(),
        }
    }

    /// Keeps the allocation: regions are copied on every `set_*_region`.
    fn clone_from(&mut self, source: &Self) {
        self.everything = source.everything;
        self.ops.clone_from(&source.ops);
    }
}

impl Region {
    pub fn everything() -> Self {
        Region {
            everything: true,
            ops: Vec::new(),
        }
    }

    pub fn reset(&mut self, everything: bool) {
        self.everything = everything;
        self.ops.clear();
    }

    /// False when the region holds as many operations as it may.
    #[must_use]
    pub fn apply(&mut self, add: bool, rect: Rect) -> bool {
        if rect.is_empty() {
            return true;
        }
        let room = self.ops.len() < MAX_OPS;
        if room {
            self.ops.push((add, rect));
        }
        room
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let last = self.ops.iter().rev().find(|(_, r)| r.contains(x, y));
        last.map_or(self.everything, |&(add, _)| add)
    }
}

pub fn add_damage(damage: &mut Vec<Rect>, rect: Rect) {
    if rect.is_empty() {
        return;
    }
    if damage.len() < MAX_DAMAGE {
        damage.push(rect);
        return;
    }
    let all = damage.iter().fold(rect, |all, r| all.union(r));
    damage.clear();
    damage.push(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_operation_wins() {
        let mut region = Region::default();
        assert!(region.apply(true, Rect::new(0, 0, 10, 10)));
        assert!(region.apply(false, Rect::new(5, 0, 5, 10)));
        assert!(region.contains(4, 9));
        assert!(!region.contains(5, 9));
        assert!(!region.contains(10, 0));
        assert!(Region::everything().contains(i32::MIN, i32::MAX));
    }

    #[test]
    fn accepts_operations_up_to_the_most_and_rejects_more() {
        let mut region = Region::default();
        for _ in 0..MAX_OPS {
            assert!(region.apply(true, Rect::new(0, 0, 1, 1)));
        }
        assert!(!region.apply(true, Rect::new(0, 0, 1, 1)));
        assert!(region.apply(true, Rect::new(0, 0, 0, 1)), "nothing to keep");
    }

    #[test]
    fn damage_stays_bounded_and_covers_everything_added() {
        let mut damage = Vec::new();
        for i in 0..100 {
            add_damage(&mut damage, Rect::new(i, 0, 1, 1));
            assert!(damage.len() <= MAX_DAMAGE);
            assert!(damage.iter().any(|r| r.contains(0, 0) && r.contains(0, 0)));
        }
        assert!((0..100).all(|x| damage.iter().any(|r| r.contains(x, 0))));
    }

    #[test]
    fn extreme_rectangles_do_not_overflow() {
        let far = Rect::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX);
        let near = Rect::new(i32::MIN, i32::MIN, 1, 1);
        assert_eq!(far.union(&near).width, i32::MAX);
        assert!(far.contains(i32::MAX, i32::MAX));
    }
}
