//! H.264 as an encoder writes it, its units parted by start codes, and as an
//! MP4 holds it, each after its length.

/// Kinds of unit.
const SEQUENCE: u8 = 7;
const PICTURE: u8 = 8;
/// Three bytes that begin a unit; no unit has them inside.
const START: [u8; 3] = [0, 0, 1];

/// The units of a stream, without start codes.
pub fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_start(stream);
    std::iter::from_fn(move || {
        let from = rest?;
        let next = find(from);
        rest = next.and_then(|at| from.get(at + START.len()..));
        let unit = from.get(..next.unwrap_or(from.len()))?;
        // A longer start code's zero, or padding: no unit ends in one.
        let end = unit.iter().rposition(|&b| b != 0).map_or(0, |at| at + 1);
        unit.get(..end)
    })
    .filter(|unit| !unit.is_empty())
}

fn find(bytes: &[u8]) -> Option<usize> {
    bytes.windows(START.len()).position(|w| w == START)
}

fn after_start(bytes: &[u8]) -> Option<&[u8]> {
    bytes.get(find(bytes)? + START.len()..)
}

fn kind(unit: &[u8]) -> u8 {
    unit.first().map_or(0, |b| b & 0x1f)
}

/// The two sets of parameters a decoder needs before the first picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameters {
    pub sequence: Vec<u8>,
    pub picture: Vec<u8>,
}

impl Parameters {
    /// Those in `stream`; none if one is missing or cut short.
    pub fn of(stream: &[u8]) -> Option<Self> {
        let one = |wanted| {
            units(stream)
                .find(|u| kind(u) == wanted)
                .map(<[u8]>::to_vec)
        };
        let (sequence, picture) = (one(SEQUENCE)?, one(PICTURE)?);
        // Its kind, the profile, what it keeps to, and the level.
        let whole = sequence.len() >= 4 && u16::try_from(sequence.len()).is_ok();
        (whole && u16::try_from(picture.len()).is_ok()).then_some(Parameters { sequence, picture })
    }
}

/// Appends one encoded picture as an MP4 holds it, without parameters, which
/// the file has once.
pub fn append(stream: &[u8], into: &mut Vec<u8>) {
    for unit in units(stream).filter(|u| !matches!(kind(u), SEQUENCE | PICTURE)) {
        // Four bytes say the length: no picture comes near what they hold.
        let length = u32::try_from(unit.len()).unwrap_or(u32::MAX);
        into.extend_from_slice(&length.to_be_bytes());
        into.extend_from_slice(unit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: [u8; 5] = [0x67, 100, 0, 51, 9];
    const PPS: [u8; 2] = [0x68, 5];

    fn stream(units: &[&[u8]]) -> Vec<u8> {
        let with_start = units.iter().flat_map(|u| [&[0, 0, 0, 1], *u]);
        with_start.flatten().copied().collect()
    }

    #[test]
    fn units_are_parted_at_short_and_long_start_codes() {
        let bytes = [0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 0, 0, 3, 2];
        let all: Vec<_> = units(&bytes).collect();
        assert_eq!(all, [&[0x67, 1][..], &[0x65, 0, 0, 3, 2]]);
    }

    #[test]
    fn bytes_without_a_unit_have_none() {
        for bytes in [&[][..], &[0, 0], &[1, 2, 3], &[0, 0, 1], &[0, 0, 1, 0, 0]] {
            assert_eq!(units(bytes).count(), 0, "{bytes:?}");
        }
    }

    #[test]
    fn accepts_a_stream_with_both_parameters() {
        let found = Parameters::of(&stream(&[&SPS, &PPS])).unwrap();
        assert_eq!(
            (&found.sequence[..], &found.picture[..]),
            (&SPS[..], &PPS[..])
        );
    }

    #[test]
    fn rejects_one_with_a_parameter_missing_or_cut_short() {
        assert_eq!(Parameters::of(&stream(&[&SPS])), None);
        assert_eq!(Parameters::of(&stream(&[&PPS])), None);
        assert_eq!(Parameters::of(&stream(&[&SPS[..3], &PPS])), None);
    }

    #[test]
    fn a_picture_goes_in_by_length_and_leaves_its_parameters_out() {
        let mut into = vec![7];
        append(&stream(&[&SPS, &PPS, &[0x65, 8, 9]]), &mut into);
        assert_eq!(into, [7, 0, 0, 0, 3, 0x65, 8, 9]);
    }
}
