//! Where monitors lie once their logical sizes are not what they were placed
//! at: a monitor keeps its distance to those left of it and above it, so that
//! scaling one opens no gap the pointer cannot cross and lays none over
//! another. Pure.

use layout::{Point, Rect, Size};

/// A monitor as it was placed, and how large it is now.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    /// At the place and the scale its backend gave it.
    pub home: Rect,
    pub size: Size,
}

/// One axis of a rectangle: from where, how far, and the same across it.
fn along(r: Rect, down: bool) -> (i32, i32, i32, i32) {
    match down {
        false => (r.loc.x, r.size.w, r.loc.y, r.size.h),
        true => (r.loc.y, r.size.h, r.loc.x, r.size.w),
    }
}

/// How far each of `all` moves along one axis: as the one of those wholly
/// before it, and beside it across, whose end now reaches furthest did, so
/// that it lies over none of them.
fn moved(all: &[Placed], down: bool) -> Vec<i32> {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&at| along(all[at].home, down).0);
    let mut by = vec![0i32; all.len()];
    for &at in &order {
        let (from, _, across, wide) = along(all[at].home, down);
        let before = order.iter().filter_map(|&other| {
            let (begins, length, side, breadth) = along(all[other].home, down);
            let beside =
                side < across.saturating_add(wide) && across < side.saturating_add(breadth);
            let ends = begins.saturating_add(length);
            let new = along(Rect::new(0, 0, all[other].size.w, all[other].size.h), down).1;
            let shift = by[other].saturating_add(new.saturating_sub(length));
            let now = ends.saturating_add(shift);
            (other != at && beside && ends <= from).then_some((now, shift))
        });
        by[at] = before.max().map_or(0, |(_, shift)| shift);
    }
    by
}

/// Where each of `all` lies now, in their order.
pub fn origins(all: &[Placed]) -> Vec<Point> {
    let (x, y) = (moved(all, false), moved(all, true));
    let each = all.iter().zip(x.into_iter().zip(y));
    each.map(|(m, (x, y))| Point {
        x: m.home.loc.x.saturating_add(x),
        y: m.home.loc.y.saturating_add(y),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(home: (i32, i32, i32, i32), size: (i32, i32)) -> Placed {
        Placed {
            home: Rect::new(home.0, home.1, home.2, home.3),
            size: Size {
                w: size.0,
                h: size.1,
            },
        }
    }

    fn at(all: &[Placed]) -> Vec<(i32, i32)> {
        origins(all).iter().map(|p| (p.x, p.y)).collect()
    }

    #[test]
    fn accepts_a_monitor_following_the_edge_of_the_one_left_of_it() {
        // The one on the left shrinks, then grows past what it was placed at.
        let right = placed((1706, -1100, 1707, 1067), (1707, 1067));
        let left = |w, h| placed((-214, -1100, 1920, 1080), (w, h));
        assert_eq!(
            at(&[right, left(1536, 864)]),
            [(1322, -1100), (-214, -1100)]
        );
        assert_eq!(
            at(&[right, left(1920, 1080)]),
            [(1706, -1100), (-214, -1100)]
        );
        assert_eq!(
            at(&[right, left(2000, 1080)]),
            [(1786, -1100), (-214, -1100)]
        );
    }

    #[test]
    fn follows_a_row_and_a_column_of_them() {
        let row = [
            placed((0, 0, 100, 50), (80, 40)),
            placed((100, 0, 100, 50), (50, 25)),
            placed((200, 0, 100, 50), (100, 50)),
            // Under the first.
            placed((0, 50, 100, 50), (100, 50)),
        ];
        assert_eq!(at(&row), [(0, 0), (80, 0), (130, 0), (0, 40)]);
    }

    #[test]
    fn rejects_lying_over_one_before_it_that_now_reaches_further() {
        // The lower one ends short of the upper, and grows far past it.
        let all = [
            placed((0, 0, 100, 50), (100, 50)),
            placed((0, 50, 90, 50), (200, 50)),
            placed((100, 0, 100, 100), (100, 100)),
        ];
        assert_eq!(at(&all)[2], (210, 0));
    }

    #[test]
    fn rejects_moving_for_one_it_is_not_beside_or_that_is_after_it() {
        let all = [
            placed((0, 0, 100, 100), (100, 100)),
            // Right of the first but wholly below it, and made smaller.
            placed((100, 200, 100, 100), (10, 10)),
            // Right of everything, beside the first only.
            placed((200, 0, 100, 100), (100, 100)),
        ];
        assert_eq!(at(&all), [(0, 0), (100, 200), (200, 0)]);
    }
}
