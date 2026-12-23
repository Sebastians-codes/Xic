//! Codes the shorter the more often what they stand for comes (Huffman's),
//! and how a block of deflate says which they are.

use super::Bits;

/// The code of each symbol, as it is sent, and how long it is; 0 of one that
/// has none.
pub struct Code {
    codes: Vec<(u16, u8)>,
}

/// How long the code of each symbol is that comes `counts` times.
fn lengths(counts: &[u32]) -> Vec<u8> {
    let mut lengths = vec![0; counts.len()];
    let mut order: Vec<usize> = (0..counts.len()).filter(|&s| counts[s] > 0).collect();
    order.sort_by_key(|&s| counts[s]);
    // The two that come least are joined, over and over; the joined ones
    // grow, so two queues are always in order.
    let leaves = order.len();
    let mut weights: Vec<u64> = order.iter().map(|&s| counts[s].into()).collect();
    let mut parents = vec![0; leaves];
    let (mut leaf, mut joined) = (0, leaves);
    while leaves - leaf + weights.len() - joined > 1 {
        let mut least = || {
            let is_leaf =
                leaf < leaves && (joined == weights.len() || weights[leaf] <= weights[joined]);
            let next = if is_leaf { &mut leaf } else { &mut joined };
            *next += 1;
            *next - 1
        };
        let (one, other) = (least(), least());
        let node = weights.len();
        weights.push(weights[one] + weights[other]);
        parents.push(0);
        (parents[one], parents[other]) = (node, node);
    }
    let mut depths = vec![0_u8; weights.len()];
    for node in (0..weights.len().saturating_sub(1)).rev() {
        depths[node] = depths[parents[node]].saturating_add(1);
    }
    for (&symbol, &depth) in order.iter().zip(&depths) {
        lengths[symbol] = depth;
    }
    lengths
}

impl Code {
    /// For symbols that come `counts` times, none longer than `most`.
    pub fn new(counts: &[u32], most: u8) -> Self {
        let mut counts = counts.to_vec();
        // A code of fewer than two symbols is none every reader takes.
        for symbol in 0..2 {
            if counts.iter().filter(|&&c| c > 0).count() < 2 {
                counts[symbol] = counts[symbol].max(1);
            }
        }
        let mut long = lengths(&counts);
        while long.iter().any(|&l| l > most) {
            // Flatter counts make a flatter code.
            counts.iter_mut().for_each(|c| *c = c.div_ceil(2));
            long = lengths(&counts);
        }
        let mut next = 0_u16;
        let mut codes = vec![(0, 0); counts.len()];
        for length in 1..=most {
            next <<= 1;
            for (symbol, _) in long.iter().enumerate().filter(|(_, l)| **l == length) {
                // Sent from its highest bit on.
                let turned = next.reverse_bits() >> (16 - u32::from(length));
                codes[symbol] = (turned, length);
                next += 1;
            }
        }
        Code { codes }
    }

    pub fn put(&self, symbol: usize, bits: &mut Bits<'_>) {
        let (code, length) = self.codes[symbol];
        bits.put(code.into(), length.into());
    }

    /// The lengths up to the last that is one, at least `least`.
    fn told(&self, least: usize) -> impl Iterator<Item = u8> + Clone {
        let used = self.codes.iter().rposition(|c| c.1 > 0);
        let count = used.map_or(0, |last| last + 1).max(least);
        self.codes[..count].iter().map(|c| c.1)
    }
}

/// The order the lengths of the lengths' own code are told in.
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The lengths with repeats named: a symbol, extra bits and their count.
fn runs(lengths: impl Iterator<Item = u8>) -> Vec<(usize, u32, u32)> {
    let mut out: Vec<(usize, u32, u32)> = Vec::new();
    let mut lengths = lengths.peekable();
    while let Some(length) = lengths.next() {
        let mut again = 0;
        while again < 137 && lengths.next_if_eq(&length).is_some() {
            again += 1;
        }
        let mut left = again + 1;
        if length == 0 {
            match left {
                1..=2 => out.extend((0..left).map(|_| (0, 0, 0))),
                3..=10 => out.push((17, left - 3, 3)),
                _ => out.push((18, left - 11, 7)),
            }
            continue;
        }
        out.push((length.into(), 0, 0));
        left -= 1;
        while left >= 3 {
            let some = left.min(6);
            out.push((16, some - 3, 2));
            left -= some;
        }
        out.extend((0..left).map(|_| (length.into(), 0, 0)));
    }
    out
}

/// Appends what the codes of a block are.
pub fn describe(literals: &Code, distances: &Code, bits: &mut Bits<'_>) {
    let (first, second) = (literals.told(257), distances.told(1));
    let runs = runs(first.clone().chain(second.clone()));
    let mut counts = [0; 19];
    runs.iter().for_each(|run| counts[run.0] += 1);
    let code = Code::new(&counts, 7);
    let used = ORDER.iter().rposition(|&s| code.codes[s].1 > 0);
    let used = used.map_or(4, |last| last + 1).max(4);
    bits.put(first.count() as u32 - 257, 5);
    bits.put(second.count() as u32 - 1, 5);
    bits.put(used as u32 - 4, 4);
    for &symbol in &ORDER[..used] {
        bits.put(code.codes[symbol].1.into(), 3);
    }
    for (symbol, extra, count) in runs {
        code.put(symbol, bits);
        bits.put(extra, count);
    }
}
