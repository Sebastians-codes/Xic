//! Rectangles, regions built from them, and bounded damage lists.

/// The most rectangle operations a region keeps; a client asking for more is
/// refused.
pub const MAX_OPS: usize = 256;
/// Past this many, damage collapses into its bounding box.
pub const MAX_DAMAGE: usize = 16;
/// The most rectangles a region is cut into before its shape is given up.
pub const MAX_PIECES: usize = 512;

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

    /// The part both cover.
    pub fn overlap(&self, other: &Rect) -> Option<Rect> {
        let end = |from: i32, len: i32| from.saturating_add(len.max(0));
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = end(self.x, self.width).min(end(other.x, other.width));
        let bottom = end(self.y, self.height).min(end(other.y, other.height));
        (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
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

    /// Fills `out` with rectangles that cover exactly what was added to a
    /// region of nothing and not taken away since, none over another. Past
    /// `MAX_PIECES` it gives up the shape for the rectangle around all.
    pub fn pieces(&self, out: &mut Vec<Rect>) {
        out.clear();
        for &(add, rect) in &self.ops {
            subtract(out, rect);
            if add {
                out.push(rect);
            }
        }
        if out.len() > MAX_PIECES {
            let all = out.iter().fold(out[0], |all, r| all.union(r));
            out.clear();
            out.push(all);
        }
    }

    /// Whether all of `rect` is in it, as far as its latest rectangles tell
    /// one by one: not where only several together cover it.
    pub fn holds(&self, rect: Rect) -> bool {
        for &(add, one) in self.ops.iter().rev() {
            match one.overlap(&rect) {
                None => {}
                Some(both) if both == rect => return add,
                Some(_) if !add => return false,
                Some(_) => {}
            }
        }
        self.everything
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let last = self.ops.iter().rev().find(|(_, r)| r.contains(x, y));
        last.map_or(self.everything, |&(add, _)| add)
    }
}

/// Takes `hole` out of every piece, which leaves up to four of each.
fn subtract(pieces: &mut Vec<Rect>, hole: Rect) {
    let mut index = 0;
    let mut end = pieces.len();
    while index < end {
        let piece = pieces[index];
        let Some(cut) = piece.overlap(&hole) else {
            index += 1;
            continue;
        };
        let far = |from: i32, length: i32| from.saturating_add(length);
        let (right, bottom) = (far(piece.x, piece.width), far(piece.y, piece.height));
        let (cut_right, cut_bottom) = (far(cut.x, cut.width), far(cut.y, cut.height));
        let left = [
            Rect::new(piece.x, piece.y, piece.width, cut.y - piece.y),
            Rect::new(piece.x, cut_bottom, piece.width, bottom - cut_bottom),
            Rect::new(piece.x, cut.y, cut.x - piece.x, cut.height),
            Rect::new(cut_right, cut.y, right - cut_right, cut.height),
        ];
        pieces.swap_remove(index);
        // What was swapped in from the end is yet to be looked at.
        if pieces.len() < end {
            end = pieces.len();
        }
        pieces.extend(left.into_iter().filter(|r| !r.is_empty()));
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
    fn pieces_cover_exactly_the_region_and_none_covers_another() {
        let mut region = Region::default();
        let ops = [
            (true, Rect::new(0, 0, 10, 10)),
            (true, Rect::new(5, 5, 10, 10)),
            (false, Rect::new(3, 3, 4, 4)),
            (true, Rect::new(4, 4, 1, 1)),
            (false, Rect::new(12, -5, 20, 30)),
        ];
        for (add, rect) in ops {
            assert!(region.apply(add, rect));
        }
        let mut pieces = Vec::new();
        region.pieces(&mut pieces);
        for y in -2..18 {
            for x in -2..18 {
                let found = pieces.iter().filter(|r| r.contains(x, y)).count();
                assert_eq!(found, usize::from(region.contains(x, y)), "{x},{y}");
            }
        }
    }

    #[test]
    fn a_region_cut_too_fine_becomes_the_rectangle_around_it() {
        let mut region = Region::default();
        assert!(region.apply(true, Rect::new(0, 0, 1000, 1000)));
        for i in 0..MAX_OPS as i32 - 1 {
            assert!(region.apply(false, Rect::new(i * 3 + 1, i * 3 + 1, 1, 1)));
        }
        let mut pieces = Vec::new();
        region.pieces(&mut pieces);
        assert_eq!(pieces, [Rect::new(0, 0, 1000, 1000)]);
    }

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
    fn holds_accepts_a_rectangle_within_one_and_rejects_what_may_have_a_hole() {
        let mut region = Region::default();
        let inner = Rect::new(2, 2, 6, 6);
        assert!(!region.holds(inner), "nothing in it");
        assert!(region.apply(true, Rect::new(0, 0, 10, 10)));
        assert!(region.holds(inner) && region.holds(Rect::new(0, 0, 10, 10)));
        assert!(!region.holds(Rect::new(5, 0, 6, 10)), "past its edge");
        assert!(region.apply(false, Rect::new(7, 7, 1, 1)));
        assert!(!region.holds(inner), "a hole");
        assert!(region.holds(Rect::new(0, 0, 5, 5)), "beside the hole");
        assert!(region.apply(true, Rect::new(1, 1, 8, 8)));
        assert!(region.holds(inner), "filled again");
        assert!(Region::everything().holds(inner));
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
