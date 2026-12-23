//! Drawing things smaller or elsewhere: one scale for both axes and a move.

use crate::geom::{Logical, Point, Rect};

/// Where something is drawn: `scale` times where it is, moved by `offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub scale: f64,
    offset: (f64, f64),
}

impl Zoom {
    /// Shrunk about `middle`, then moved `by`.
    pub(crate) fn about(middle: (f64, f64), scale: f64, by: (f64, f64)) -> Self {
        let offset = (
            middle.0 * (1.0 - scale) + by.0,
            middle.1 * (1.0 - scale) + by.1,
        );
        Zoom { scale, offset }
    }

    /// As large as fits `to` with its shape kept, in the middle of it.
    pub fn fit(from: Rect, to: Rect) -> Self {
        let part = |to: i32, from: i32| f64::from(to) / f64::from(from.max(1));
        let scale = part(to.size.w, from.size.w).min(part(to.size.h, from.size.h));
        let along = |to: i32, room: i32, from: i32, length: i32| {
            let spare = f64::from(room) - scale * f64::from(length);
            f64::from(to) + spare / 2.0 - scale * f64::from(from)
        };
        let x = along(to.loc.x, to.size.w, from.loc.x, from.size.w);
        let y = along(to.loc.y, to.size.h, from.loc.y, from.size.h);
        Zoom {
            scale,
            offset: (x, y),
        }
    }

    /// The same for places counted from `origin` rather than from zero.
    pub fn local(self, origin: Point) -> Self {
        let moved = |offset: f64, origin: i32| offset - f64::from(origin) * (1.0 - self.scale);
        let offset = (
            moved(self.offset.0, origin.x),
            moved(self.offset.1, origin.y),
        );
        Zoom { offset, ..self }
    }

    fn x(&self, x: Logical) -> Logical {
        (self.scale * f64::from(x) + self.offset.0).round() as Logical
    }

    fn y(&self, y: Logical) -> Logical {
        (self.scale * f64::from(y) + self.offset.1).round() as Logical
    }

    /// Where a rectangle is drawn. Edges are rounded, so that what touched
    /// still does.
    pub fn rect(&self, r: Rect) -> Rect {
        let (left, top) = (self.x(r.loc.x), self.y(r.loc.y));
        let size = (self.x(r.right()) - left, self.y(r.bottom()) - top);
        Rect::new(left, top, size.0, size.1)
    }

    /// A length, such as a corner's radius.
    pub fn length(&self, length: Logical) -> Logical {
        (self.scale * f64::from(length)).round() as Logical
    }

    /// The point that is drawn at `at`.
    pub fn back(&self, at: Point) -> Point {
        let back = |v: i32, offset: f64| ((f64::from(v) - offset) / self.scale).round() as Logical;
        Point {
            x: back(at.x, self.offset.0),
            y: back(at.y, self.offset.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_it_keeps_its_shape_in_the_middle() {
        let window = Rect::new(100, 50, 800, 400);
        let card = Rect::new(1000, 1000, 200, 200);
        let zoom = Zoom::fit(window, card);
        assert_eq!(zoom.rect(window), Rect::new(1000, 1050, 200, 100));
        assert_eq!(
            zoom.back(Point { x: 1100, y: 1100 }),
            Point { x: 500, y: 250 }
        );
    }

    #[test]
    fn counted_from_elsewhere_it_draws_at_the_same_place() {
        let zoom = Zoom::about((2000.0, 500.0), 0.25, (0.0, 100.0));
        let origin = Point { x: 1600, y: 0 };
        let among_all = zoom.rect(Rect::new(1700, 40, 400, 400));
        let own = zoom.local(origin).rect(Rect::new(100, 40, 400, 400));
        assert_eq!(own.loc.x + origin.x, among_all.loc.x);
        assert_eq!((own.loc.y, own.size), (among_all.loc.y, among_all.size));
    }
}
