//! Which flips are made at once, tearing the picture on screen, instead of at
//! the next refresh: only a client's buffer replacing another of them, as its
//! client asks, with nothing but the framebuffer changing. Pure.

use super::flips::Source;

/// How many such flips in a row the kernel may refuse before no more are
/// tried.
const REFUSALS: u8 = 3;

#[derive(Debug, Default)]
pub struct Tearing {
    /// The card takes atomic flips that tear.
    able: bool,
    refusals: u8,
}

impl Tearing {
    pub fn of(able: bool) -> Self {
        Tearing { able, refusals: 0 }
    }

    /// Whether the flip from `front` to `next` is to tear; `alone` says the
    /// commit changes nothing but the framebuffer. The same buffer again is
    /// to tell of a refresh, so it waits for one.
    pub fn flip(&self, front: Option<Source>, next: Source, alone: bool) -> bool {
        let another = matches!(
            (front, next),
            (Some(Source::Client { serial: a, .. }), Source::Client { serial: b, .. }) if a != b
        );
        self.able && self.refusals < REFUSALS && alone && another
    }

    pub fn went(&mut self) {
        self.refusals = 0;
    }

    /// The kernel would not make a flip tear.
    pub fn refused(&mut self) {
        self.refusals = self.refusals.saturating_add(1);
    }

    /// The display is ours again: it is tried anew.
    pub fn resume(&mut self) {
        self.refusals = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handles::Handle;
    use crate::server::Lent;

    fn client(serial: u64) -> Source {
        let lent = Lent {
            client: Handle::dangling(),
            buffer: Handle::dangling(),
        };
        Source::Client { serial, lent }
    }

    #[test]
    fn accepts_a_tearing_flip_from_one_of_a_clients_buffers_to_another() {
        assert!(Tearing::of(true).flip(Some(client(1)), client(2), true));
    }

    #[test]
    fn rejects_it_on_a_card_that_cannot_or_when_more_changes() {
        let able = Tearing::of(true);
        assert!(!Tearing::of(false).flip(Some(client(1)), client(2), true));
        assert!(!able.flip(Some(client(1)), client(2), false));
        // From or to a picture of ours, from nothing, or to the same again.
        assert!(!able.flip(Some(Source::Image(0)), client(2), true));
        assert!(!able.flip(Some(client(1)), Source::Image(0), true));
        assert!(!able.flip(None, client(2), true));
        assert!(!able.flip(Some(client(2)), client(2), true));
    }

    #[test]
    fn rejects_it_once_flip_after_flip_was_refused_until_the_display_is_ours_anew() {
        let mut tearing = Tearing::of(true);
        let asked = |t: &Tearing| t.flip(Some(client(1)), client(2), true);
        tearing.refused();
        tearing.refused();
        tearing.went();
        tearing.refused();
        tearing.refused();
        assert!(asked(&tearing), "one that went through forgets the others");
        tearing.refused();
        assert!(!asked(&tearing));
        tearing.resume();
        assert!(asked(&tearing));
    }
}
