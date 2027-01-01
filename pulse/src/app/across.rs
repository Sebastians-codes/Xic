//! The day from side to side. Where nobody recorded for long, as the machine slept or was off,
//! that time is folded: it takes little room, and the rest of the day has it. Pure: times and
//! places in, the other one out.

/// A hole of at least so many seconds is folded, and how many are at most.
const HOLE: f64 = 1800.0;
const MOST: usize = 3;
/// How wide one is then, in units: there is room in it to say what it is.
const FOLD: f32 = 24.0;

/// Some of the day: the times it goes between, and the places those have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub times: [f64; 2],
    pub places: [f32; 2],
    pub folded: bool,
}

#[derive(Clone, Debug)]
pub struct Across {
    /// One after the other, and never none.
    pieces: Vec<Piece>,
}

impl Across {
    /// The time `from` one `to` another between two places, with those `holes` in it.
    pub fn new(
        places: [f32; 2],
        [from, to]: [f64; 2],
        holes: impl Iterator<Item = [f64; 2]>,
    ) -> Self {
        let [left, right] = places;
        let (wide, long) = (right - left, to - from);
        let whole = |hole: &[f64; 2]| {
            let long_enough = hole[1] - hole[0] >= HOLE;
            long_enough && ((hole[1] - hole[0]) / long) as f32 * wide > FOLD
        };
        let mut holes: Vec<[f64; 2]> = holes.filter(whole).collect();
        holes.sort_by(|a, b| (b[1] - b[0]).total_cmp(&(a[1] - a[0])));
        holes.truncate(MOST.min((wide * 0.4 / FOLD) as usize));
        holes.sort_by(|a, b| a[0].total_cmp(&b[0]));

        let folded: f64 = holes.iter().map(|hole| hole[1] - hole[0]).sum();
        let pace = f64::from(wide - FOLD * holes.len() as f32) / (long - folded).max(1.0);
        let mut pieces = Vec::new();
        let (mut time, mut place) = (from, left);
        for [begin, end] in holes {
            let at = place + ((begin - time) * pace) as f32;
            pieces.push(Piece { times: [time, begin], places: [place, at], folded: false });
            pieces.push(Piece { times: [begin, end], places: [at, at + FOLD], folded: true });
            (time, place) = (end, at + FOLD);
        }
        pieces.push(Piece { times: [time, to], places: [place, right], folded: false });
        Self { pieces }
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub fn ends(&self) -> [f32; 2] {
        [self.pieces[0].places[0], self.pieces[self.pieces.len() - 1].places[1]]
    }

    /// Units a second, where nothing is folded.
    pub fn pace(&self) -> f64 {
        let open = self.pieces.iter().filter(|piece| !piece.folded);
        let (wide, long) = open.fold((0.0, 0.0), |(wide, long), piece| {
            let ([left, right], [from, to]) = (piece.places, piece.times);
            (wide + f64::from(right - left), long + to - from)
        });
        wide / f64::max(long, 1.0)
    }

    /// A time before it or after is beyond its ends.
    pub fn x(&self, at: f64) -> f32 {
        let last = self.pieces.len() - 1;
        let nth = self.pieces.iter().position(|piece| at < piece.times[1]).unwrap_or(last);
        let Piece { times: [from, to], places: [left, right], .. } = self.pieces[nth];
        left + ((at - from) / (to - from).max(1e-3)) as f32 * (right - left)
    }

    /// The time at a place, which is never beyond the ends.
    pub fn at(&self, x: f32) -> f64 {
        let last = self.pieces.len() - 1;
        let nth = self.pieces.iter().position(|piece| x < piece.places[1]).unwrap_or(last);
        let Piece { times: [from, to], places: [left, right], .. } = self.pieces[nth];
        let part = ((x - left) / (right - left).max(1e-3)).clamp(0.0, 1.0);
        from + (to - from) * f64::from(part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: f64 = 3600.0;

    #[test]
    fn a_night_takes_little_room_and_all_else_goes_on_evenly() {
        // ten hours, of which the machine slept six, and was away for five minutes
        let holes = [[2.0 * HOUR, 8.0 * HOUR], [9.0 * HOUR, 9.0 * HOUR + 300.0]];
        let across = Across::new([20.0, 220.0], [0.0, 10.0 * HOUR], holes.into_iter());
        let folded: Vec<bool> = across.pieces().iter().map(|piece| piece.folded).collect();
        assert_eq!(folded, [false, true, false]);
        assert_eq!(across.ends(), [20.0, 220.0]);
        assert_eq!(across.x(8.0 * HOUR) - across.x(2.0 * HOUR), FOLD);
        // four hours have what is left
        let hour = across.x(HOUR) - across.x(0.0);
        assert!((hour - 44.0).abs() < 1e-3, "{hour}");
        assert!((across.pace() * HOUR - 44.0).abs() < 1e-3);
        assert!((across.x(10.0 * HOUR) - across.x(9.0 * HOUR) - hour).abs() < 1e-3);
        for at in [0.0, 0.5, 1.9, 2.1, 5.0, 7.9, 8.1, 9.99].map(|hours| hours * HOUR) {
            assert!((across.at(across.x(at)) - at).abs() < 5.0, "{at}");
        }
        assert_eq!([across.at(-5.0), across.at(999.0)], [0.0, 10.0 * HOUR]);
    }

    #[test]
    fn what_would_have_less_room_than_a_fold_is_none() {
        let hole = || [[HOUR, 2.0 * HOUR]].into_iter();
        // a day on a few units: a fold would be wider than the hole is
        let across = Across::new([0.0, 100.0], [0.0, 24.0 * HOUR], hole());
        assert_eq!(across.pieces().len(), 1);
        // and where there is no room at all it is still some of the day
        let across = Across::new([0.0, 1.0], [0.0, 4.0 * HOUR], hole());
        assert!(across.x(HOUR).is_finite() && across.pieces().len() == 1);
    }
}
