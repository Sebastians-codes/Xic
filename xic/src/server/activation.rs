//! Activation tokens: a program may ask for the focus only with a token xic
//! gave to someone the user was dealing with, once, and soon after.

use std::time::Duration;

/// How long a token is good for.
pub const TOKEN_LIFETIME: Duration = Duration::from_secs(30);
/// The most unused tokens kept; the oldest give way.
const MOST: usize = 64;

#[derive(Debug, Default)]
pub struct Tokens {
    seed: u64,
    made: u64,
    live: Vec<(String, Duration)>,
}

/// A splitmix64 step: spreads the seed and count over all bits.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Tokens {
    /// Randomness from outside, so that tokens can't be guessed.
    pub fn seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// A new token's text; it counts only after [`Tokens::grant`].
    pub fn text(&mut self) -> String {
        self.made += 1;
        let high = mix(self.seed ^ self.made);
        format!(
            "xic-{high:016x}{:016x}",
            mix(high ^ self.seed.rotate_left(29))
        )
    }

    pub fn grant(&mut self, token: String, now: Duration) {
        if self.live.len() == MOST {
            self.live.remove(0);
        }
        self.live.push((token, now));
    }

    /// Spends a token: true once for a granted one still fresh.
    pub fn spend(&mut self, token: &str, now: Duration) -> bool {
        let Some(at) = self.live.iter().position(|(t, _)| t == token) else {
            return false;
        };
        let (_, granted) = self.live.remove(at);
        now.saturating_sub(granted) <= TOKEN_LIFETIME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_granted_token_once_while_fresh() {
        let mut tokens = Tokens::default();
        let token = tokens.text();
        tokens.grant(token.clone(), Duration::ZERO);
        assert!(tokens.spend(&token, TOKEN_LIFETIME));
        assert!(!tokens.spend(&token, TOKEN_LIFETIME), "spent");
    }

    #[test]
    fn rejects_ungranted_stale_and_foreign_tokens() {
        let mut tokens = Tokens::default();
        let ungranted = tokens.text();
        assert!(!tokens.spend(&ungranted, Duration::ZERO));
        let stale = tokens.text();
        tokens.grant(stale.clone(), Duration::ZERO);
        assert!(!tokens.spend(&stale, TOKEN_LIFETIME + Duration::from_millis(1)));
        assert!(!tokens.spend("xic-guess", Duration::ZERO));
    }

    #[test]
    fn tokens_differ_and_depend_on_the_seed() {
        let mut a = Tokens::default();
        let mut b = Tokens::default();
        b.seed(7);
        let first = a.text();
        assert_ne!(first, a.text());
        assert_ne!(first, b.text());
    }
}
