//! Type signatures: where one complete type ends, and how values of it are
//! aligned.

use super::{MOST_DEPTH, Malformed};

/// Splits `signature` after its first complete type.
pub fn first(signature: &str) -> Result<(&str, &str), Malformed> {
    let end = end_of(signature.as_bytes(), 0, 0)?;
    signature
        .split_at_checked(end)
        .ok_or(Malformed("signature split"))
}

/// The index after the complete type at `at`.
fn end_of(bytes: &[u8], at: usize, depth: usize) -> Result<usize, Malformed> {
    if depth > MOST_DEPTH {
        return Err(Malformed("signature too deep"));
    }
    match bytes.get(at) {
        Some(b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't') => Ok(at + 1),
        Some(b'd' | b's' | b'o' | b'g' | b'h' | b'v') => Ok(at + 1),
        Some(b'a') => end_of(bytes, at + 1, depth + 1),
        Some(&open @ (b'(' | b'{')) => {
            let close = if open == b'(' { b')' } else { b'}' };
            let mut next = at + 1;
            let mut fields = 0;
            while bytes.get(next) != Some(&close) {
                next = end_of(bytes, next, depth + 1)?;
                fields += 1;
            }
            let fits = if open == b'{' {
                fields == 2
            } else {
                fields > 0
            };
            fits.then_some(next + 1)
                .ok_or(Malformed("container fields"))
        }
        _ => Err(Malformed("unknown type")),
    }
}

/// The alignment of values of the type beginning with `code`.
pub fn alignment(code: u8) -> usize {
    match code {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_complete_types_and_splits_after_the_first() {
        assert_eq!(first("uus"), Ok(("u", "us")));
        assert_eq!(first("a{sv}b"), Ok(("a{sv}", "b")));
        assert_eq!(first("(a(yv)h)"), Ok(("(a(yv)h)", "")));
        assert_eq!(first("aaai"), Ok(("aaai", "")));
    }

    #[test]
    fn rejects_open_containers_unknown_codes_and_endless_nesting() {
        for bad in ["", "a", "(", "()", "{s}", "{sss}", "z", "(u", "}"] {
            assert!(first(bad).is_err(), "{bad:?}");
        }
        let deep = "a".repeat(MOST_DEPTH + 2) + "y";
        assert!(first(&deep).is_err());
    }
}
