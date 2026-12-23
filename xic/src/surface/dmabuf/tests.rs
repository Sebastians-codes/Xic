use super::*;

const TILED: u64 = 0x0300_0000_0000_0010;

const OFFERED: [Offered; 3] = [
    Offered {
        fourcc: XRGB,
        modifier: LINEAR,
        planes: 1,
        drawable: false,
    },
    Offered {
        fourcc: ARGB,
        modifier: TILED,
        planes: 2,
        drawable: false,
    },
    Offered {
        fourcc: ARGB,
        modifier: LINEAR,
        planes: 1,
        drawable: false,
    },
];

fn plane(offset: u32, stride: u32) -> Plane {
    let fd = std::sync::Arc::new(std::fs::File::open("/dev/null").unwrap().into());
    let counted = Default::default();
    Plane {
        fd,
        offset,
        stride,
        counted,
    }
}

fn params(planes: &[(u32, u32, u32, u64)]) -> Params {
    let mut params = Params::default();
    for &(index, offset, stride, modifier) in planes {
        params.add(index, plane(offset, stride), modifier).unwrap();
    }
    params
}

/// A 16x8 XRGB buffer in descriptors of 1024 bytes.
fn take(mut params: Params, size: (i32, i32), fourcc: u32, flags: u32) -> Result<(), Refusal> {
    params
        .take(1, size, fourcc, flags, &OFFERED, |_| Some(1024))
        .map(drop)
}

const GOOD: [(u32, u32, u32, u64); 1] = [(0, 0, 64, LINEAR)];

#[test]
fn accepts_a_linear_buffer_and_a_tiled_one_of_two_planes() {
    assert_eq!(take(params(&GOOD), (16, 8), XRGB, 0), Ok(()));
    let tiled = params(&[(1, 512, 64, TILED), (0, 0, 64, TILED)]);
    assert_eq!(take(tiled, (16, 100), ARGB, 0), Ok(()));
}

#[test]
fn rejects_a_plane_index_out_of_range_or_set_twice() {
    let mut p = params(&GOOD);
    assert_eq!(p.add(4, plane(0, 64), LINEAR), Err(Refusal::PlaneIndex));
    assert_eq!(p.add(0, plane(0, 64), LINEAR), Err(Refusal::PlaneSet));
}

#[test]
fn rejects_using_params_again() {
    let mut p = params(&GOOD);
    assert!(
        p.take(1, (16, 8), XRGB, 0, &OFFERED, |_| Some(1024))
            .is_ok()
    );
    assert_eq!(p.add(0, plane(0, 64), LINEAR), Err(Refusal::AlreadyUsed));
    let again = p.take(2, (16, 8), XRGB, 0, &OFFERED, |_| Some(1024));
    assert_eq!(again.err(), Some(Refusal::AlreadyUsed));
}

#[test]
fn rejects_missing_and_surplus_planes() {
    assert_eq!(
        take(Params::default(), (16, 8), XRGB, 0),
        Err(Refusal::Incomplete)
    );
    let gap = params(&[(0, 0, 64, TILED), (2, 0, 64, TILED)]);
    assert_eq!(take(gap, (16, 8), ARGB, 0), Err(Refusal::Incomplete));
    let surplus = params(&[(0, 0, 64, LINEAR), (1, 0, 64, LINEAR)]);
    assert_eq!(take(surplus, (16, 8), XRGB, 0), Err(Refusal::Incomplete));
}

#[test]
fn rejects_formats_and_modifiers_not_offered() {
    assert_eq!(take(params(&GOOD), (16, 8), ABGR, 0), Err(Refusal::Format));
    let unknown = params(&[(0, 0, 64, 7)]);
    assert_eq!(take(unknown, (16, 8), XRGB, 0), Err(Refusal::Format));
    let mixed = params(&[(0, 0, 64, TILED), (1, 0, 64, LINEAR)]);
    assert_eq!(take(mixed, (16, 8), ARGB, 0), Err(Refusal::Format));
}

#[test]
fn rejects_impossible_dimensions() {
    for size in [(0, 8), (16, -1), (MOST_SIDE + 1, 8)] {
        assert_eq!(take(params(&GOOD), size, XRGB, 0), Err(Refusal::Dimensions));
    }
}

#[test]
fn accepts_a_linear_buffer_that_fills_its_descriptor_and_rejects_one_past_it() {
    assert_eq!(take(params(&GOOD), (16, 16), XRGB, 0), Ok(()));
    for planes in [(0, 1, 64, LINEAR), (0, 0, 63, LINEAR), (0, 0, 0, LINEAR)] {
        let result = take(params(&[planes]), (16, 16), XRGB, 0);
        assert_eq!(result, Err(Refusal::OutOfBounds), "{planes:?}");
    }
    let past = params(&[(0, 1000, 64, TILED), (1, 0, 64, TILED)]);
    assert_eq!(take(past, (16, 8), ARGB, 0), Err(Refusal::OutOfBounds));
    let mut unmeasured = params(&GOOD);
    let result = unmeasured.take(1, (16, 8), XRGB, 0, &OFFERED, |_| None);
    assert_eq!(result.err(), Some(Refusal::OutOfBounds));
}

#[test]
fn rejects_flags_after_everything_else_holds() {
    assert_eq!(take(params(&GOOD), (16, 8), XRGB, 1), Err(Refusal::Flags));
}
