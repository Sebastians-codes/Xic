//! What is packed in a PNG beside its pixels, made whole again. Pure.

/// The bits of some bytes, the lowest of each first.
struct Bits<'a> {
    of: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, many: usize) -> Option<usize> {
        let mut all = 0;
        for nth in 0..many {
            let bit = self.of.get(self.at / 8)? >> (self.at % 8) & 1;
            all |= usize::from(bit) << nth;
            self.at += 1;
        }
        Some(all)
    }
}

/// Signs that are written the shorter the more often they come.
struct Signs {
    /// How many there are of each length.
    many: [usize; 16],
    /// All of them, by their length.
    all: Vec<usize>,
}

impl Signs {
    fn new(long: &[usize]) -> Self {
        let many = std::array::from_fn(|of| long.iter().filter(|long| **long == of).count());
        let mut all: Vec<usize> = (0..long.len()).filter(|nth| long[*nth] > 0).collect();
        all.sort_by_key(|nth| long[*nth]);
        Self { many, all }
    }

    fn next(&self, bits: &mut Bits<'_>) -> Option<usize> {
        let (mut code, mut first, mut before) = (0, 0, 0);
        for many in &self.many[1..] {
            code |= bits.take(1)?;
            if code < first + many {
                return self.all.get(before + code.checked_sub(first)?).copied();
            }
            before += many;
            first = (first + many) << 1;
            code <<= 1;
        }
        None
    }
}

/// In which order it is told how long the signs are that tell how long the signs are.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// The signs for what comes and how much of it, and those for how far back it is.
fn signs(bits: &mut Bits<'_>) -> Option<[Signs; 2]> {
    let [many, far, told] = [bits.take(5)? + 257, bits.take(5)? + 1, bits.take(4)? + 4];
    let mut long = [0; 19];
    for nth in &ORDER[..told] {
        long[*nth] = bits.take(3)?;
    }
    let of = Signs::new(&long);
    let mut long = Vec::new();
    while long.len() < many + far {
        let (what, times) = match of.next(bits)? {
            16 => (*long.last()?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            what => (what, 1),
        };
        long.extend(std::iter::repeat_n(what, times));
    }
    (long.len() == many + far).then(|| [Signs::new(&long[..many]), Signs::new(&long[many..])])
}

/// The signs that are used where none are told.
fn usual() -> [Signs; 2] {
    let long = |nth| match nth {
        0..144 => 8,
        144..256 => 9,
        256..280 => 7,
        _ => 8,
    };
    [Signs::new(&(0..288).map(long).collect::<Vec<_>>()), Signs::new(&[5; 30])]
}

/// What was packed, if that is whole and no more than `most` bytes.
pub fn unpacked(packed: &[u8], most: usize) -> Option<Vec<u8>> {
    let [how, flags, of @ ..] = packed else { return None };
    if how & 15 != 8 || flags & 32 != 0 {
        return None;
    }
    let (of, sum) = of.split_last_chunk::<4>()?;
    let mut bits = Bits { of, at: 0 };
    let mut all: Vec<u8> = Vec::new();
    loop {
        let is_last = bits.take(1)? == 1;
        let [signs, far] = match bits.take(2)? {
            0 => {
                let at = bits.at.div_ceil(8);
                let long = of.get(at..at + 2)?;
                let long = usize::from(long[0]) | usize::from(long[1]) << 8;
                all.extend(of.get(at + 4..at + 4 + long)?);
                bits.at = (at + 4 + long) * 8;
                if all.len() > most {
                    return None;
                }
                if is_last {
                    break;
                }
                continue;
            }
            1 => usual(),
            2 => signs(&mut bits)?,
            _ => return None,
        };
        loop {
            let long = match signs.next(&mut bits)? {
                byte @ 0..256 => {
                    all.push(byte as u8);
                    continue;
                }
                256 => break,
                sign @ 257..265 => sign - 254,
                sign @ 265..285 => {
                    let more = (sign - 261) / 4;
                    3 + ((4 + (sign - 261) % 4) << more) + bits.take(more)?
                }
                285 => 258,
                _ => return None,
            };
            let back = match far.next(&mut bits)? {
                sign @ 0..4 => sign + 1,
                sign @ 4..30 => {
                    let more = sign / 2 - 1;
                    1 + ((2 + sign % 2) << more) + bits.take(more)?
                }
                _ => return None,
            };
            let from = all.len().checked_sub(back)?;
            // it may reach into what it makes itself
            (from..from + long).for_each(|at| all.push(all[at]));
            if all.len() > most {
                return None;
            }
        }
        if is_last {
            break;
        }
    }
    let [a, b] = all.iter().fold([1u32, 0], |[a, b], byte| {
        let a = (a + u32::from(*byte)) % 65_521;
        [a, (b + a) % 65_521]
    });
    (all.len() <= most && u32::from_be_bytes(*sum) == b << 16 | a).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_packed_is_there_again() {
        for of in [
            Vec::new(),
            b"a".to_vec(),
            b"again and again and again and again".to_vec(),
            (0..60_000u32).map(|at| ((at * at) >> 7) as u8).collect(),
            vec![7; 5000],
        ] {
            let mut packed = Vec::new();
            png::pack(&of, &mut packed);
            assert_eq!(unpacked(&packed, 100_000).as_ref(), Some(&of));
            assert!(of.is_empty() || unpacked(&packed, of.len() - 1).is_none());
            // one that is broken is none, and breaks nothing
            for at in 0..packed.len().min(300) {
                let mut broken = packed.clone();
                broken[at] ^= 0x15;
                assert!(unpacked(&broken, 100_000).is_none_or(|got| got == of), "{at}");
                assert!(unpacked(&packed[..at], 100_000).is_none());
            }
        }
    }

    #[test]
    fn every_way_to_pack_is_known() {
        // by Python's zlib: as it is, with the usual signs, and with signs of its own
        let all: [&[u8]; 3] = [PLAIN, USUAL, OWN];
        for packed in all {
            let of = unpacked(packed, 10_000).unwrap();
            let is = (0..of.len()).all(|at| of[at] == b"light"[at * at % 5] + (at % 7) as u8);
            assert!(is && of.len() == 400);
        }
    }

    const PLAIN: &[u8] = &[
        120, 1, 1, 144, 1, 111, 254, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109,
        121, 122, 105, 109, 107, 119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106,
        110, 108, 120, 121, 111, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121,
        122, 105, 109, 107, 119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110,
        108, 120, 121, 111, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122,
        105, 109, 107, 119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108,
        120, 121, 111, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105,
        109, 107, 119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120,
        121, 111, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109,
        107, 119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121,
        111, 108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107,
        119, 120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111,
        108, 106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107, 119,
        120, 110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111, 108,
        106, 118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107, 119, 120,
        110, 114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111, 108, 106,
        118, 119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107, 119, 120, 110,
        114, 105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111, 108, 106, 118,
        119, 109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107, 119, 120, 110, 114,
        105, 117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111, 108, 106, 118, 119,
        109, 113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 109, 107, 119, 120, 110, 114, 105,
        117, 118, 108, 112, 110, 122, 116, 106, 110, 108, 120, 121, 111, 108, 106, 118, 119, 109,
        113, 111, 116, 117, 107, 111, 109, 121, 122, 105, 74, 159, 176, 142,
    ];
    const USUAL: &[u8] = &[
        120, 1, 203, 201, 42, 43, 207, 45, 204, 47, 41, 205, 206, 207, 173, 172, 202, 204, 205, 46,
        175, 200, 43, 202, 44, 45, 203, 41, 200, 171, 42, 201, 202, 203, 169, 168, 204, 207, 25,
        85, 66, 63, 37, 0, 74, 159, 176, 142,
    ];
    const OWN: &[u8] = &[
        120, 1, 5, 193, 135, 17, 192, 48, 8, 4, 176, 121, 41, 15, 118, 142, 98, 152, 62, 146, 114,
        53, 174, 71, 138, 99, 150, 32, 253, 236, 163, 44, 61, 182, 193, 166, 111, 92, 185, 26, 215,
        35, 197, 49, 75, 144, 126, 246, 81, 150, 30, 219, 96, 211, 55, 174, 92, 141, 235, 145, 226,
        152, 37, 72, 63, 251, 40, 75, 143, 109, 176, 233, 27, 87, 174, 198, 245, 72, 113, 204, 18,
        164, 159, 125, 148, 165, 199, 54, 216, 244, 141, 43, 87, 227, 122, 164, 56, 102, 9, 210,
        207, 62, 202, 210, 99, 27, 108, 250, 198, 149, 171, 113, 61, 82, 28, 179, 4, 233, 103, 31,
        101, 233, 177, 13, 54, 125, 227, 202, 213, 184, 30, 41, 142, 89, 130, 244, 179, 143, 178,
        244, 216, 6, 155, 190, 113, 229, 106, 92, 143, 20, 199, 44, 65, 250, 217, 71, 89, 122, 108,
        131, 77, 223, 184, 114, 53, 174, 71, 138, 99, 150, 32, 253, 236, 163, 44, 61, 182, 193,
        166, 111, 92, 185, 26, 215, 35, 197, 49, 75, 144, 126, 246, 81, 150, 30, 219, 96, 211, 55,
        174, 92, 141, 235, 145, 226, 152, 37, 72, 63, 251, 40, 75, 143, 109, 176, 233, 27, 87, 174,
        198, 245, 72, 113, 204, 210, 15, 74, 159, 176, 142,
    ];
}
