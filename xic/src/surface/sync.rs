//! What explicit synchronization asks of a commit: when points must be set,
//! and which. Pure; `T` is whatever stands for a timeline.

/// The points set since the last commit.
#[derive(Debug)]
pub struct Pending<T> {
    pub acquire: Option<(T, u64)>,
    pub release: Option<(T, u64)>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Pending {
            acquire: None,
            release: None,
        }
    }
}

/// What the commit attaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Nothing, or no buffer.
    None,
    Dmabuf,
    /// A buffer explicit synchronization does not cover.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Violation {
    NoBuffer,
    NoAcquire,
    NoRelease,
    Unsupported,
    Conflict,
}

/// Whether the commit may happen; if so, whether it has points to honour.
pub fn check<T>(
    pending: &Pending<T>,
    content: Content,
    same: impl Fn(&T, &T) -> bool,
) -> Result<bool, Violation> {
    let (acquire, release) = (pending.acquire.as_ref(), pending.release.as_ref());
    match content {
        Content::None => match acquire.or(release) {
            Some(_) => Err(Violation::NoBuffer),
            None => Ok(false),
        },
        Content::Other => Err(Violation::Unsupported),
        Content::Dmabuf => {
            let acquire = acquire.ok_or(Violation::NoAcquire)?;
            let release = release.ok_or(Violation::NoRelease)?;
            match same(&acquire.0, &release.0) && acquire.1 >= release.1 {
                true => Err(Violation::Conflict),
                false => Ok(true),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(acquire: Option<(u8, u64)>, release: Option<(u8, u64)>) -> Pending<u8> {
        Pending { acquire, release }
    }

    fn judged(p: Pending<u8>, content: Content) -> Result<bool, Violation> {
        check(&p, content, |a, b| a == b)
    }

    #[test]
    fn accepts_both_points_with_a_dmabuf_and_none_without_a_buffer() {
        let both = pending(Some((1, 5)), Some((2, 1)));
        assert_eq!(judged(both, Content::Dmabuf), Ok(true));
        let ordered = pending(Some((1, 5)), Some((1, 6)));
        assert_eq!(judged(ordered, Content::Dmabuf), Ok(true));
        assert_eq!(judged(pending(None, None), Content::None), Ok(false));
    }

    #[test]
    fn rejects_each_way_to_get_it_wrong() {
        let cases = [
            (
                pending(Some((1, 1)), None),
                Content::None,
                Violation::NoBuffer,
            ),
            (
                pending(None, Some((1, 1))),
                Content::None,
                Violation::NoBuffer,
            ),
            (pending(None, None), Content::Other, Violation::Unsupported),
            (
                pending(None, Some((1, 1))),
                Content::Dmabuf,
                Violation::NoAcquire,
            ),
            (
                pending(Some((1, 1)), None),
                Content::Dmabuf,
                Violation::NoRelease,
            ),
            (
                pending(Some((1, 2)), Some((1, 2))),
                Content::Dmabuf,
                Violation::Conflict,
            ),
            (
                pending(Some((1, 3)), Some((1, 2))),
                Content::Dmabuf,
                Violation::Conflict,
            ),
        ];
        for (points, content, wanted) in cases {
            assert_eq!(judged(points, content), Err(wanted));
        }
    }
}
