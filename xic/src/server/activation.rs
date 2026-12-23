//! Activation tokens: a program may ask for the focus only with a token xic
//! gave to someone the user was dealing with, once, and soon after. Each is
//! fresh randomness from outside, so none says anything about another.

use std::time::Duration;

/// How long a token is good for.
pub const TOKEN_LIFETIME: Duration = Duration::from_secs(30);
/// The most unused tokens kept; the oldest give way.
const MOST: usize = 64;
/// How much randomness is held ready, for the requests of one read.
const STOCK: usize = 16;
/// What a request that is not granted gets: it activates nothing.
pub const REFUSED: &str = "xic-refused";

/// The random bytes of one token.
pub type Entropy = [u8; 16];

#[derive(Debug, Default)]
pub struct Tokens {
    stock: Vec<Entropy>,
    live: Vec<(String, Duration)>,
}

impl Tokens {
    pub fn wants_entropy(&self) -> bool {
        self.stock.len() < STOCK
    }

    pub fn add_entropy(&mut self, entropy: Entropy) {
        if self.wants_entropy() {
            self.stock.push(entropy);
        }
    }

    /// Randomness for whatever else nobody may guess.
    pub fn entropy(&mut self) -> Option<Entropy> {
        self.stock.pop()
    }

    /// A new token, good from `now`; none without randomness to make it of.
    pub fn grant(&mut self, now: Duration) -> Option<String> {
        let bits = u128::from_be_bytes(self.stock.pop()?);
        let token = format!("xic-{bits:032x}");
        if self.live.len() == MOST {
            self.live.remove(0);
        }
        self.live.push((token.clone(), now));
        Some(token)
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

    fn stocked() -> Tokens {
        let mut tokens = Tokens::default();
        tokens.add_entropy([1; 16]);
        tokens.add_entropy([0xab; 16]);
        tokens
    }

    #[test]
    fn accepts_a_granted_token_once_while_fresh() {
        let mut tokens = stocked();
        let token = tokens.grant(Duration::ZERO).unwrap();
        assert!(tokens.spend(&token, TOKEN_LIFETIME));
        assert!(!tokens.spend(&token, TOKEN_LIFETIME), "spent");
    }

    #[test]
    fn rejects_stale_foreign_and_refused_tokens() {
        let mut tokens = stocked();
        let stale = tokens.grant(Duration::ZERO).unwrap();
        assert!(!tokens.spend(&stale, TOKEN_LIFETIME + Duration::from_millis(1)));
        assert!(!tokens.spend("xic-guess", Duration::ZERO));
        assert!(!tokens.spend(REFUSED, Duration::ZERO));
    }

    #[test]
    fn a_token_is_its_own_randomness_and_there_is_none_without() {
        let mut tokens = stocked();
        let first = tokens.grant(Duration::ZERO).unwrap();
        assert_eq!(first, format!("xic-{}", "ab".repeat(16)));
        let second = tokens.grant(Duration::ZERO).unwrap();
        assert_eq!(second, format!("xic-{}", "01".repeat(16)));
        assert_eq!(tokens.grant(Duration::ZERO), None);
    }

    #[test]
    fn no_more_randomness_is_taken_than_is_held_ready() {
        let mut tokens = Tokens::default();
        for _ in 0..STOCK {
            assert!(tokens.wants_entropy());
            tokens.add_entropy([2; 16]);
        }
        assert!(!tokens.wants_entropy());
    }
}
