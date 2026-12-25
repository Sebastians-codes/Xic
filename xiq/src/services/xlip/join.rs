//! How the parts of a clip are put together where something was cut out, and
//! how it begins and ends: ffmpeg's graph for it, and where in the clip a
//! moment of it comes from. Pure.

use super::edit::Pace;

/// How one part gives way to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Cut,
    Fade,
    Black,
    Slide,
    Wipe,
}

pub const WAYS: [(Way, &str); 5] = [(Way::Cut, "Straight"), (Way::Fade, "Fade"), (Way::Black, "Black"), (Way::Slide, "Slide"), (Way::Wipe, "Wipe")];
/// How long one can take, in tenths of a second.
pub const TAKES: [u32; 8] = [2, 3, 5, 8, 10, 15, 20, 30];

impl Way {
    /// ffmpeg's name for it.
    fn name(self) -> &'static str {
        match self {
            Way::Cut | Way::Fade => "fade",
            Way::Black => "fadeblack",
            Way::Slide => "slideleft",
            Way::Wipe => "wipeleft",
        }
    }
}

/// A part, and how it follows the one before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub pace: Pace,
    pub way: Way,
    /// Seconds of what is made that both are in.
    pub over: f64,
}

impl Piece {
    pub fn lasts(&self) -> f64 {
        (self.pace.to - self.pace.from) / self.pace.speed
    }
}

/// As long as was asked for, but no more than leaves some of each part alone:
/// one has a transition at either end.
pub fn fitting(wanted: f64, before: f64, after: f64) -> f64 {
    let most = before.min(after) * 0.45;
    if most < 0.05 { 0.0 } else { wanted.min(most) }
}

/// How long all of them last together.
pub fn length(pieces: &[Piece]) -> f64 {
    pieces.iter().map(|p| p.lasts() - p.over).sum()
}

/// Where in the clip the moment `shown` is from; of two that are seen at once,
/// the one that comes.
pub fn place(pieces: &[Piece], shown: f64) -> Option<f64> {
    let mut start = 0.0;
    for (n, piece) in pieces.iter().enumerate() {
        start -= piece.over;
        let next = pieces.get(n + 1).map_or(0.0, |p| p.over);
        if shown < start + piece.lasts() - next {
            return Some(piece.pace.from + (shown - start).max(0.0) * piece.pace.speed);
        }
        start += piece.lasts();
    }
    None
}

/// When the clip's `t` is seen, the other way round; of what is left out, when
/// what comes after it is.
pub fn shown(pieces: &[Piece], t: f64) -> f64 {
    let mut start = 0.0;
    for piece in pieces {
        start -= piece.over;
        if t < piece.pace.to {
            return start + (t - piece.pace.from).max(0.0) / piece.pace.speed;
        }
        start += piece.lasts();
    }
    start
}

/// The part of the graph that puts together `[v0]`, `[v1]`... into `[j]`,
/// `rate` pictures a second.
pub fn pictures(pieces: &[Piece], rate: u32) -> String {
    let mut graph = String::new();
    // All alike, or two cannot be seen at once.
    for n in 0..pieces.len() {
        graph += &format!(";[v{n}]fps={rate},settb=1/{rate},format=yuv420p[p{n}]");
    }
    let mut so_far = "p0".to_string();
    let mut lasts = pieces.first().map_or(0.0, Piece::lasts);
    for (n, piece) in pieces.iter().enumerate().skip(1) {
        let next = format!("q{n}");
        if piece.over > 0.0 {
            let (name, at) = (piece.way.name(), lasts - piece.over);
            graph += &format!(";[{so_far}][p{n}]xfade=transition={name}:duration={:.3}:offset={at:.3}[{next}]", piece.over);
        } else {
            graph += &format!(";[{so_far}][p{n}]concat=n=2:v=1:a=0,fps={rate},settb=1/{rate}[{next}]");
        }
        lasts += piece.lasts() - piece.over;
        so_far = next;
    }
    graph + &format!(";[{so_far}]null[j]")
}

/// The same for the sound, `[a0]`, `[a1]`... into `[k]`: faded over as long
/// as the pictures are.
pub fn sounds(pieces: &[Piece]) -> String {
    let mut graph = String::new();
    let mut so_far = "a0".to_string();
    for (n, piece) in pieces.iter().enumerate().skip(1) {
        let next = format!("b{n}");
        match piece.over > 0.0 {
            true => graph += &format!(";[{so_far}][a{n}]acrossfade=d={:.3}:c1=qsin:c2=qsin[{next}]", piece.over),
            false => graph += &format!(";[{so_far}][a{n}]concat=n=2:v=0:a=1[{next}]"),
        }
        so_far = next;
    }
    graph + &format!(";[{so_far}]anull[k]")
}

/// So that a straight cut does not click: down and up within a hundredth of a
/// second, at the ends of a part `lasts` long that nothing fades over.
pub fn smooth(piece: &Piece, next: Option<&Piece>, first: bool) -> String {
    let mut how = String::new();
    if !first && piece.over == 0.0 {
        how += ",afade=t=in:d=0.01";
    }
    if next.is_some_and(|n| n.over == 0.0) {
        how += &format!(",afade=t=out:st={:.3}:d=0.01", (piece.lasts() - 0.01).max(0.0));
    }
    how
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(from: f64, to: f64, speed: f64, over: f64) -> Piece {
        Piece { pace: Pace { from, to, speed }, way: Way::Fade, over }
    }

    #[test]
    fn two_parts_that_fade_share_the_time_they_fade_in() {
        let pieces = [piece(0.0, 4.0, 1.0, 0.0), piece(10.0, 12.0, 0.5, 1.0)];
        assert_eq!(length(&pieces), 7.0);
        assert_eq!([0.0, 2.9, 3.0, 4.0, 6.9].map(|s| place(&pieces, s).unwrap()), [0.0, 2.9, 10.0, 10.5, 11.95]);
        assert_eq!(place(&pieces, 7.0), None);
    }

    #[test]
    fn accepts_a_transition_that_fits_and_rejects_one_that_leaves_nothing() {
        assert_eq!(fitting(0.5, 3.0, 2.0), 0.5);
        assert_eq!(fitting(0.5, 3.0, 0.2), 0.2 * 0.45);
        assert_eq!(fitting(0.5, 0.1, 3.0), 0.0);
    }
}
