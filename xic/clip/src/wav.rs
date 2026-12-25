//! Sound alone, as a file every program plays: WAV, 16 bits, left and right.
//! What it begins with says how much follows, and is written anew as the file
//! grows: one that is cut short is whole up to there.

use crate::sound::Frame;

/// Bytes before the first frame.
pub const HEAD: usize = 44;
/// Bytes of a frame.
pub const FRAME: u64 = 4;
/// More frames than this no such file has: its length is 32 bits.
pub const MOST: u64 = (u32::MAX as u64 - HEAD as u64) / FRAME;

/// What a file of `frames`, `rate` a second, begins with.
pub fn head(rate: u32, frames: u64) -> [u8; HEAD] {
    let length = (frames.min(MOST) * FRAME) as u32;
    let mut head = [0; HEAD];
    let parts: [&[u8]; 13] = [
        b"RIFF",
        &(length + HEAD as u32 - 8).to_le_bytes(),
        b"WAVE",
        b"fmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &2u16.to_le_bytes(),
        &rate.to_le_bytes(),
        &(rate * FRAME as u32).to_le_bytes(),
        &(FRAME as u16).to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &length.to_le_bytes(),
    ];
    let bytes = parts.into_iter().flatten();
    head.iter_mut()
        .zip(bytes)
        .for_each(|(to, from)| *to = *from);
    head
}

pub fn bytes(frames: &[Frame]) -> Vec<u8> {
    let samples = frames.iter().flatten();
    samples.flat_map(|s| s.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_length_and_says_it_where_players_look() {
        let head = head(48_000, 3);
        assert_eq!((&head[..4], &head[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        assert_eq!((number(4), number(40)), (36 + 12, 12));
        assert_eq!((number(24), number(28)), (48_000, 192_000));
        assert_eq!(bytes(&[[1, -2]]), [1, 0, 0xfe, 0xff]);
    }

    #[test]
    fn rejects_a_length_it_cannot_say() {
        let head = head(48_000, u64::MAX);
        let length = u32::from_le_bytes(head[40..44].try_into().unwrap());
        assert_eq!(u64::from(length), MOST * FRAME);
    }
}
