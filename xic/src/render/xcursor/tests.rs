use super::*;

/// A cursor file with a square picture for each of `sizes`, of that size, in
/// `colour`, pointing at a quarter in.
fn file(sizes: &[u32], colour: u32) -> Vec<u8> {
    let mut out = b"Xcur".to_vec();
    let push = |out: &mut Vec<u8>, words: &[u32]| {
        words.iter().for_each(|w| out.extend(w.to_le_bytes()));
    };
    push(&mut out, &[16, 0x1_0000, sizes.len() as u32]);
    let mut at = 16 + 12 * sizes.len() as u32;
    for &size in sizes {
        push(&mut out, &[IMAGE, size, at]);
        at += 36 + size * size * 4;
    }
    for &size in sizes {
        let hot = size / 4;
        push(&mut out, &[36, IMAGE, size, 1, size, size, hot, hot, 0]);
        push(&mut out, &vec![colour; (size * size) as usize]);
    }
    out
}

#[test]
fn takes_the_nearest_size_and_of_two_as_near_the_larger() {
    let themed = file(&[24, 32, 48], 0xff00_00ff);
    for (wanted, side) in [(1, 24), (24, 24), (27, 24), (28, 32), (40, 48), (99, 48)] {
        let found = read(&themed, wanted).unwrap();
        assert_eq!((found.width, found.height), (side, side), "{wanted}");
        assert_eq!(found.hot, (side / 4, side / 4));
        assert_eq!(found.pixels.len(), (side * side) as usize);
        assert_eq!(found.pixels[0], 0xff00_00ff);
    }
}

#[test]
fn rejects_what_is_cut_short_too_large_or_no_cursor() {
    let whole = file(&[24], 1);
    for length in 0..whole.len() {
        assert_eq!(read(&whole[..length], 24), None, "{length}");
    }
    assert_eq!(read(&file(&[], 1), 24), None);
    assert_eq!(read(&file(&[257], 1), 24), None);
    let mut other = whole.clone();
    other[0] = b'Y';
    assert_eq!(read(&other, 24), None);
    // A position that points past everything.
    let mut far = whole;
    far[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(read(&far, 24), None);
}
