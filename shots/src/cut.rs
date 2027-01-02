//! The cheapest way to part places that hang together into two sides: Boykov's and Kolmogorov's way to
//! find a minimum cut, which is quick where most places know at once which side they are on. Pure.

/// How each place hangs together with up to eight others. Those lie across from each other: what is the
/// `nth` of one has that one as its `7 - nth`.
pub struct Ties {
    /// Which others there are, or [`NONE`].
    pub beside: Vec<[u32; 8]>,
    /// What it costs to part it from each.
    pub costs: Vec<[i32; 8]>,
    /// How much more it is of the one side (more than 0) or of the other.
    pub leans: Vec<i32>,
}

pub const NONE: u32 = u32::MAX;

/// What of it hangs on which root: nothing, the first side or the second.
const FREE: u8 = 0;
const FIRST: u8 = 1;
const SECOND: u8 = 2;

/// What a place hangs on, if not on one beside it.
const ROOT: u8 = 8;
const LOST: u8 = 9;
const NOTHING: u8 = 10;

struct Cut {
    ties: Ties,
    side: Vec<u8>,
    on: Vec<u8>,
    /// How far from its root it was thought to be, and when.
    far: Vec<u32>,
    told: Vec<u32>,
    now: u32,
    /// Those that may still grow, and those that lost what they hang on.
    ahead: std::collections::VecDeque<u32>,
    is_ahead: Vec<bool>,
    lost: Vec<u32>,
}

/// Which places are on the first side.
pub fn cut(ties: Ties) -> Vec<bool> {
    let many = ties.leans.len();
    let side: Vec<u8> = ties
        .leans
        .iter()
        .map(|leans| match leans {
            1.. => FIRST,
            0 => FREE,
            _ => SECOND,
        })
        .collect();
    let on = side.iter().map(|side| if *side == FREE { NOTHING } else { ROOT }).collect();
    let mut cut = Cut {
        ahead: (0..many as u32).filter(|nth| side[*nth as usize] != FREE).collect(),
        is_ahead: side.iter().map(|side| *side != FREE).collect(),
        on,
        side,
        far: vec![1; many],
        told: vec![0; many],
        now: 0,
        lost: Vec::new(),
        ties,
    };
    while let Some(nth) = cut.ahead.front().copied() {
        match cut.grown(nth) {
            Some((from, slot)) => {
                cut.now += 1;
                cut.flow(from, slot);
                while let Some(nth) = cut.lost.pop() {
                    cut.adopt(nth);
                }
            }
            None => {
                cut.ahead.pop_front();
                cut.is_ahead[nth as usize] = false;
            }
        }
    }
    cut.side.iter().map(|side| *side == FIRST).collect()
}

impl Cut {
    fn has_ahead(&mut self, nth: u32) {
        if !self.is_ahead[nth as usize] {
            self.is_ahead[nth as usize] = true;
            self.ahead.push_back(nth);
        }
    }

    /// What still goes from a place to the one in a slot, seen from a side: to what is of the second one
    /// it goes the other way.
    fn room(&self, nth: u32, slot: usize, side: u8) -> i32 {
        match side {
            FIRST => self.ties.costs[nth as usize][slot],
            _ => {
                let other = self.ties.beside[nth as usize][slot];
                self.ties.costs[other as usize][7 - slot]
            }
        }
    }

    /// Has a side grow around a place. Answers where it meets the other one: a place of the first and
    /// the slot of the one of the second.
    fn grown(&mut self, nth: u32) -> Option<(u32, usize)> {
        let at = nth as usize;
        let side = self.side[at];
        if side == FREE {
            return None;
        }
        for slot in 0..8 {
            let other = self.ties.beside[at][slot];
            if other == NONE || self.room(nth, slot, side) <= 0 {
                continue;
            }
            let to = other as usize;
            if self.side[to] == FREE {
                (self.side[to], self.on[to]) = (side, 7 - slot as u8);
                (self.far[to], self.told[to]) = (self.far[at] + 1, self.told[at]);
                self.has_ahead(other);
            } else if self.side[to] != side {
                return Some(if side == FIRST { (nth, slot) } else { (other, 7 - slot) });
            } else if self.told[to] <= self.told[at] && self.far[to] > self.far[at] + 1 {
                // it gets nearer to its root this way
                (self.on[to], self.far[to], self.told[to]) =
                    (7 - slot as u8, self.far[at] + 1, self.told[at]);
            }
        }
        None
    }

    /// Lets as much through as goes, from root to root over a place and the one in its slot.
    fn flow(&mut self, from: u32, slot: usize) {
        let to = self.ties.beside[from as usize][slot];
        let mut most = self.ties.costs[from as usize][slot];
        for (start, side) in [(from, FIRST), (to, SECOND)] {
            let mut at = start;
            loop {
                let on = self.on[at as usize];
                if on == ROOT {
                    most = most.min(self.ties.leans[at as usize].abs());
                    break;
                }
                let up = self.ties.beside[at as usize][on as usize];
                most = most.min(self.room(up, 7 - on as usize, side));
                at = up;
            }
        }
        self.ties.costs[from as usize][slot] -= most;
        self.ties.costs[to as usize][7 - slot] += most;
        for (start, side) in [(from, FIRST), (to, SECOND)] {
            let mut at = start;
            loop {
                let here = at as usize;
                let on = self.on[here];
                if on == ROOT {
                    self.ties.leans[here] -= if side == FIRST { most } else { -most };
                    if self.ties.leans[here] == 0 {
                        self.on[here] = LOST;
                        self.lost.push(at);
                    }
                    break;
                }
                let up = self.ties.beside[here][on as usize];
                let (down, back) = (7 - on as usize, on as usize);
                let (less, more) = match side {
                    FIRST => ((up as usize, down), (here, back)),
                    _ => ((here, back), (up as usize, down)),
                };
                self.ties.costs[less.0][less.1] -= most;
                self.ties.costs[more.0][more.1] += most;
                if self.ties.costs[less.0][less.1] == 0 {
                    self.on[here] = LOST;
                    self.lost.push(at);
                }
                at = up;
            }
        }
    }

    /// How far it is to the root of a place. `None` if it hangs on nothing any more.
    fn steps_up(&mut self, from: u32) -> Option<u32> {
        let (mut at, mut steps) = (from, 0);
        let all = loop {
            let here = at as usize;
            if self.told[here] == self.now && self.on[here] < LOST {
                break steps + self.far[here];
            }
            steps += 1;
            match self.on[here] {
                ROOT => {
                    (self.told[here], self.far[here]) = (self.now, 1);
                    break steps;
                }
                LOST | NOTHING => return None,
                on => at = self.ties.beside[here][on as usize],
            }
        };
        let (mut at, mut far) = (from, all);
        while self.told[at as usize] != self.now {
            (self.told[at as usize], self.far[at as usize]) = (self.now, far);
            far -= 1;
            at = self.ties.beside[at as usize][self.on[at as usize] as usize];
        }
        Some(all)
    }

    /// Finds something else of its side a place can hang on, or else has it be free.
    fn adopt(&mut self, nth: u32) {
        let at = nth as usize;
        let side = self.side[at];
        let mut best = (u32::MAX, NOTHING);
        for slot in 0..8 {
            let other = self.ties.beside[at][slot];
            if other == NONE
                || self.side[other as usize] != side
                || self.room(other, 7 - slot, side) <= 0
            {
                continue;
            }
            if let Some(far) = self.steps_up(other)
                && far < best.0
            {
                best = (far, slot as u8);
            }
        }
        if best.1 != NOTHING {
            (self.on[at], self.far[at], self.told[at]) = (best.1, best.0 + 1, self.now);
            return;
        }
        for slot in 0..8 {
            let other = self.ties.beside[at][slot];
            if other == NONE || self.side[other as usize] != side {
                continue;
            }
            if self.room(other, 7 - slot, side) > 0 {
                self.has_ahead(other);
            }
            let on = self.on[other as usize];
            if on < ROOT && self.ties.beside[other as usize][on as usize] == nth {
                self.on[other as usize] = LOST;
                self.lost.push(other);
            }
        }
        (self.side[at], self.on[at]) = (FREE, NOTHING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places in rows, each with the eight around it.
    fn grid(w: usize, h: usize, leans: Vec<i32>, cost: impl Fn(usize, usize) -> i32) -> Ties {
        let around = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
        let mut ties = Ties { beside: Vec::new(), costs: Vec::new(), leans };
        for nth in 0..w * h {
            let (x, y) = ((nth % w) as i32, (nth / w) as i32);
            let (mut beside, mut costs) = ([NONE; 8], [0; 8]);
            for (slot, (dx, dy)) in around.into_iter().enumerate() {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                    let other = y as usize * w + x as usize;
                    (beside[slot], costs[slot]) = (other as u32, cost(nth, other));
                }
            }
            ties.beside.push(beside);
            ties.costs.push(costs);
        }
        ties
    }

    fn price(ties: &Ties, sides: &[bool]) -> i64 {
        let mut all = 0;
        for (nth, own) in sides.iter().enumerate() {
            let leans = i64::from(ties.leans[nth]);
            all += if *own { -leans.min(0) } else { leans.max(0) };
            for (other, cost) in ties.beside[nth].iter().zip(ties.costs[nth]) {
                if *other != NONE && *own && !sides[*other as usize] {
                    all += i64::from(cost);
                }
            }
        }
        all
    }

    #[test]
    fn no_other_way_to_part_them_is_cheaper() {
        let mut seed = 7u32;
        let mut next = move |most: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 12) % most
        };
        for _ in 0..60 {
            let (w, h) = (4, 3);
            let leans: Vec<i32> = (0..w * h).map(|_| next(41) as i32 - 20).collect();
            let costs: Vec<i32> = (0..(w * h) * (w * h)).map(|_| next(9) as i32).collect();
            let cost = |a: usize, b: usize| costs[a.min(b) * w * h + a.max(b)];
            let (ties, found) = (grid(w, h, leans.clone(), cost), cut(grid(w, h, leans, cost)));
            let least = (0..1u32 << (w * h))
                .map(|of| (0..w * h).map(|nth| of >> nth & 1 == 1).collect::<Vec<_>>())
                .map(|sides| price(&ties, &sides))
                .min();
            assert_eq!(Some(price(&ties, &found)), least);
        }
    }
}
