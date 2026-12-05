//! What a card's descriptor says when read: that flips are done. Pure.

use std::time::Duration;

use super::uapi::EVENT_FLIP_COMPLETE;

/// A commit's picture is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flip {
    /// What the commit was given.
    pub token: u64,
    /// On `CLOCK_MONOTONIC`.
    pub at: Duration,
    /// The CRTC's count of refreshes.
    pub sequence: u32,
    /// The CRTC it is of, 0 where the kernel does not say. A commit that
    /// darkens others tells of each CRTC it touched.
    pub crtc: u32,
}

/// The flips among the events of one read; others are skipped, and whatever
/// follows a length that makes no sense.
pub fn flips(mut read: &[u8]) -> impl Iterator<Item = Flip> + '_ {
    std::iter::from_fn(move || {
        loop {
            let word = |at: usize| {
                let bytes = read.get(at..at + 4)?;
                Some(u32::from_ne_bytes(bytes.try_into().ok()?))
            };
            let (kind, length) = (word(0)?, word(4)? as usize);
            if length < 8 || length > read.len() {
                return None;
            }
            let found = (kind == EVENT_FLIP_COMPLETE && length >= 32).then(|| {
                let token = u64::from(word(8)?) | u64::from(word(12)?) << 32;
                let at =
                    Duration::from_secs(word(16)?.into()) + Duration::from_micros(word(20)?.into());
                Some(Flip {
                    token,
                    at,
                    sequence: word(24)?,
                    crtc: word(28)?,
                })
            });
            read = &read[length..];
            if let Some(Some(flip)) = found {
                return Some(flip);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: u32, words: &[u32]) -> Vec<u8> {
        let length = 8 + words.len() as u32 * 4;
        let all = [kind, length].into_iter().chain(words.iter().copied());
        all.flat_map(u32::to_ne_bytes).collect()
    }

    #[test]
    fn accepts_the_flips_among_other_events() {
        let mut read = event(1, &[0; 6]);
        read.extend(event(EVENT_FLIP_COMPLETE, &[7, 0, 3, 5, 11, 40]));
        read.extend(event(EVENT_FLIP_COMPLETE, &[8, 1, 4, 0, 12, 40]));
        let found: Vec<Flip> = flips(&read).collect();
        let first = Flip {
            token: 7,
            at: Duration::new(3, 5000),
            sequence: 11,
            crtc: 40,
        };
        assert_eq!(found[0], first);
        assert_eq!(found[1].token, 8 | 1 << 32);
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn rejects_an_event_cut_short_or_with_a_length_of_nothing() {
        let whole = event(EVENT_FLIP_COMPLETE, &[7, 0, 3, 5, 11, 40]);
        assert_eq!(flips(&whole[..31]).count(), 0);
        let empty: Vec<u8> = [2_u32, 0].iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(flips(&empty).count(), 0);
    }
}
