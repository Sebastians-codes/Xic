//! Deflate (RFC 1951): what came before within 32 KiB is named rather than
//! repeated, and what is left is written in codes the shorter the more often
//! they come.

mod codes;

use codes::Code;

/// How far back a repeat may lie, and how long it may be.
const WINDOW: usize = 1 << 15;
const LONGEST: usize = 258;
/// A shorter repeat isn't worth its name.
const SHORTEST: usize = 4;
/// How many earlier places are tried for a longer repeat.
const TRIES: usize = 12;
/// A repeat this long is taken without a look at the next byte's, and what
/// is inside it is not remembered.
const GOOD: usize = 32;
/// The bytes and repeats a block of codes covers.
const BLOCK: usize = 1 << 16;
const HASHES: u32 = 15;
const NOWHERE: u32 = u32::MAX;

/// Appended bits, the first in a byte's lowest place.
struct Bits<'a> {
    out: &'a mut Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// At most 32 at once.
    fn put(&mut self, bits: u32, count: u32) {
        self.held |= u64::from(bits) << self.count;
        self.count += count;
        if self.count >= 32 {
            self.out.extend((self.held as u32).to_le_bytes());
            self.held >>= 32;
            self.count -= 32;
        }
    }

    fn end(self) {
        let bytes = self.held.to_le_bytes();
        let count = self.count.div_ceil(8) as usize;
        self.out.extend(&bytes[..count]);
    }
}

/// A byte, or a repeat of `length` bytes from `back` before.
#[derive(Clone, Copy)]
struct Token {
    length: u16,
    /// The byte, where there is no length.
    back: u16,
}

/// The code of a length or distance with the bits that go with it: from
/// `first` on, `codes` of them share each count of extra bits.
fn split(value: u32, shared: u32) -> (usize, u32, u32) {
    let Some(high) = value.checked_ilog2().filter(|&h| h > shared) else {
        return (value as usize, 0, 0);
    };
    let extra = high - shared;
    let code = ((extra + 1) << shared) + (value >> extra & ((1 << shared) - 1));
    (code as usize, value & ((1 << extra) - 1), extra)
}

/// The code among the literals' of a length, its extra bits and their count.
fn length_code(length: u16) -> (usize, u32, u32) {
    if usize::from(length) == LONGEST {
        return (285, 0, 0);
    }
    let (code, bits, count) = split(u32::from(length) - 3, 2);
    (257 + code, bits, count)
}

/// The same of how far back, among codes of its own.
fn distance_code(back: u16) -> (usize, u32, u32) {
    split(u32::from(back) - 1, 1)
}

/// Where the bytes that came before are.
struct Seen<'a> {
    data: &'a [u8],
    /// The last place of each hash, and before each place the one before it.
    last: Vec<u32>,
    before: Vec<u32>,
}

impl Seen<'_> {
    fn hash(&self, at: usize) -> Option<usize> {
        let four = self.data.get(at..at + 4)?;
        let four = u32::from_le_bytes([four[0], four[1], four[2], four[3]]);
        Some((four.wrapping_mul(0x9e37_79b1) >> (32 - HASHES)) as usize)
    }

    /// Remembers `at`; the last place before it that may start alike.
    fn note(&mut self, at: usize) -> u32 {
        let Some(hash) = self.hash(at) else {
            return NOWHERE;
        };
        let before = std::mem::replace(&mut self.last[hash], at as u32);
        self.before[at % WINDOW] = before;
        before
    }

    fn alike(&self, one: usize, other: usize) -> usize {
        let most = LONGEST.min(self.data.len() - other);
        let (one, other) = (&self.data[one..][..most], &self.data[other..][..most]);
        let mut length = 0;
        let eights = one.as_chunks::<8>().0.iter().zip(other.as_chunks::<8>().0);
        for (a, b) in eights {
            let apart = u64::from_le_bytes(*a) ^ u64::from_le_bytes(*b);
            if apart != 0 {
                return length + apart.trailing_zeros() as usize / 8;
            }
            length += 8;
        }
        let rest = one[length..].iter().zip(&other[length..]);
        length + rest.take_while(|(a, b)| a == b).count()
    }

    /// The longest repeat at `at` of what starts at `from` or before that,
    /// if longer than `least`: its length and how far back.
    fn longest(&self, at: usize, mut from: u32, least: usize) -> Option<(usize, usize)> {
        let mut best = None;
        let mut length = least;
        for _ in 0..TRIES {
            let place = from as usize;
            if from == NOWHERE || at - place > WINDOW {
                break;
            }
            let end = at + length;
            // Only what goes on where the best one ended can be longer.
            if end < self.data.len() && self.data[place + length] == self.data[end] {
                let alike = self.alike(place, at);
                if alike > length {
                    (best, length) = (Some((alike, at - place)), alike);
                }
            }
            if length >= LONGEST {
                break;
            }
            let next = self.before[place % WINDOW];
            // A place written over since leads forward.
            if next >= from {
                break;
            }
            from = next;
        }
        best
    }
}

/// Appends `data`, packed.
pub fn deflate(data: &[u8], out: &mut Vec<u8>) {
    let mut bits = Bits {
        out,
        held: 0,
        count: 0,
    };
    let mut seen = Seen {
        data,
        last: vec![NOWHERE; 1 << HASHES],
        before: vec![NOWHERE; WINDOW],
    };
    let mut tokens = Vec::with_capacity(BLOCK + 1);
    let mut at = 0;
    // What was found at `at` while looking whether to wait for it.
    let mut ahead = None;
    while at < data.len() {
        let found = match ahead.take() {
            Some(found) => found,
            None => {
                let from = seen.note(at);
                seen.longest(at, from, SHORTEST - 1)
            }
        };
        let mut length = 1;
        let mut token = Token {
            length: 0,
            back: data[at].into(),
        };
        if let Some((long, back)) = found {
            // The next byte may start a longer one.
            let mut better = None;
            if long < GOOD && at + 1 < data.len() {
                let from = seen.note(at + 1);
                better = seen.longest(at + 1, from, long);
            }
            if better.is_some() {
                ahead = Some(better);
            } else {
                length = long;
                (token.length, token.back) = (long as u16, back as u16);
                // Of a long one its ends will do; `at + 1` of a short one is
                // noted by now.
                let inside = if long < GOOD { at + 2 } else { at + long - 1 };
                for place in inside..at + long {
                    seen.note(place);
                }
            }
        }
        tokens.push(token);
        at += length;
        if tokens.len() == BLOCK {
            block(&tokens, at == data.len(), &mut bits);
            tokens.clear();
        }
    }
    if !tokens.is_empty() || data.is_empty() {
        block(&tokens, true, &mut bits);
    }
    bits.end();
}

/// Appends a block with codes made for it.
fn block(tokens: &[Token], last: bool, bits: &mut Bits<'_>) {
    const END: usize = 256;
    let (mut literals, mut distances) = ([0_u32; 286], [0_u32; 30]);
    for token in tokens {
        match token.length {
            0 => literals[usize::from(token.back)] += 1,
            length => {
                literals[length_code(length).0] += 1;
                distances[distance_code(token.back).0] += 1;
            }
        }
    }
    literals[END] = 1;
    let literals = Code::new(&literals, 15);
    let distances = Code::new(&distances, 15);
    bits.put(u32::from(last) | 2 << 1, 3);
    codes::describe(&literals, &distances, bits);
    for token in tokens {
        if token.length == 0 {
            literals.put(token.back.into(), bits);
            continue;
        }
        let (code, extra, count) = length_code(token.length);
        literals.put(code, bits);
        bits.put(extra, count);
        let (code, extra, count) = distance_code(token.back);
        distances.put(code, bits);
        bits.put(extra, count);
    }
    literals.put(END, bits);
}
