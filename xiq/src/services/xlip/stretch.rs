//! What is made of many files is made, and played, a stretch at a time, by one
//! program after the other. ffmpeg opens all that it is given at once and
//! keeps pictures of each, so none is given more than two files that meet:
//! what forty take is then what two do. Pure.

use super::join::Piece;

/// The part of what is made that one program shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub pieces: Vec<Piece>,
    /// Which picture of all is its first, and how many it has: the last one
    /// goes on to the end.
    pub first: u64,
    pub count: Option<u64>,
}

/// All of `pieces`, `rate` pictures a second. A stretch ends in the middle of
/// a file, where only that is seen; `file` says which one a part is of.
pub fn stretches(pieces: &[Piece], rate: u32, file: impl Fn(&Piece) -> usize) -> Vec<Stretch> {
    let files: Vec<usize> = pieces.iter().map(file).collect();
    let mut all = Vec::new();
    let mut now = Stretch { pieces: Vec::new(), first: 0, count: None };
    let mut taken = 0;
    for (n, begins, at) in ends(pieces, &files, rate) {
        now.pieces.extend(&pieces[taken..=n]);
        taken = n + 1;
        let mut rest = pieces[n];
        rest.pace.from += (at as f64 / rate as f64 - begins) * rest.pace.speed;
        rest.over = 0.0;
        if let Some(last) = now.pieces.last_mut() {
            last.pace.to = rest.pace.from;
        }
        now.count = Some(at - now.first);
        all.push(std::mem::replace(&mut now, Stretch { pieces: vec![rest], first: at, count: None }));
    }
    now.pieces.extend(&pieces[taken..]);
    all.push(now);
    all
}

/// Where stretches end: in which part, when that begins to be seen, and before
/// which picture. None is in the first file or the last.
fn ends(pieces: &[Piece], files: &[usize], rate: u32) -> Vec<(usize, f64, u64)> {
    let mut ends: Vec<(usize, f64, u64)> = Vec::new();
    let mut longest = 0.0;
    let mut start = 0.0;
    for (n, piece) in pieces.iter().enumerate() {
        start -= piece.over;
        // From when to when nothing else is seen.
        let alone = (start + piece.over, start + piece.lasts() - pieces.get(n + 1).map_or(0.0, |p| p.over));
        let at = ((alone.0 + alone.1) / 2.0 * rate as f64).round();
        let fits = at / rate as f64 - alone.0 > 1.0 / rate as f64 && alone.1 - at / rate as f64 > 1.0 / rate as f64;
        let between = files.first() != Some(&files[n]) && files.last() != Some(&files[n]);
        if fits && between {
            let same = ends.last().is_some_and(|e| files[e.0] == files[n]);
            if !same {
                longest = 0.0;
            }
            if alone.1 - alone.0 > longest {
                longest = alone.1 - alone.0;
                if same {
                    ends.pop();
                }
                ends.push((n, start, at as u64));
            }
        }
        start += piece.lasts();
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::super::edit::Pace;
    use super::super::join::{length, place, Way};
    use super::*;

    /// Files of ten seconds, one after the other in the clip.
    fn file(p: &Piece) -> usize {
        ((p.pace.from + p.pace.to) / 20.0) as usize
    }

    fn piece(from: f64, to: f64, speed: f64, over: f64) -> Piece {
        Piece { pace: Pace { from, to, speed }, way: Way::Fade, over }
    }

    #[test]
    fn no_stretch_has_more_than_two_files_and_all_show_what_one_would() {
        // The second file has a cut in it, and a slow part; the third is short.
        let pieces = [piece(0.0, 9.0, 1.0, 0.0), piece(11.0, 12.0, 1.0, 0.45), piece(13.0, 18.0, 0.5, 0.0), piece(20.0, 21.0, 1.0, 0.45), piece(30.0, 40.0, 1.0, 0.45), piece(40.0, 47.5, 2.0, 1.0)];
        let all = stretches(&pieces, 30, file);
        assert_eq!(all.iter().map(|s| s.pieces.len()).collect::<Vec<_>>(), [3, 2, 2, 2]);
        let mut next = 0;
        for stretch in &all {
            let files: std::collections::BTreeSet<_> = stretch.pieces.iter().map(file).collect();
            assert!(files.len() <= 2 && stretch.first == next, "{stretch:?}");
            let count = stretch.count.unwrap_or((length(&pieces) * 30.0) as u64 - next);
            assert!((length(&stretch.pieces) - count as f64 / 30.0).abs() < 1.0 / 30.0);
            for n in 0..count {
                let (one, own) = (place(&pieces, (next + n) as f64 / 30.0 + 1e-6), place(&stretch.pieces, n as f64 / 30.0 + 1e-6));
                assert!((one.unwrap() - own.unwrap()).abs() < 1e-6, "{}: {one:?} {own:?}", next + n);
            }
            next += count;
        }
        assert_eq!(next, (length(&pieces) * 30.0) as u64);
    }

    #[test]
    fn two_files_are_shown_by_one_program_and_so_is_one_too_short_to_end_in() {
        let two = [piece(0.0, 9.0, 1.0, 0.0), piece(10.0, 20.0, 1.0, 0.8)];
        assert_eq!(stretches(&two, 30, file), [Stretch { pieces: two.to_vec(), first: 0, count: None }]);
        let short = [piece(0.0, 9.0, 1.0, 0.0), piece(10.0, 10.05, 1.0, 0.0), piece(20.0, 30.0, 1.0, 0.0)];
        assert_eq!(stretches(&short, 30, file).len(), 1);
    }
}
