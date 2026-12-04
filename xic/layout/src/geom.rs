//! Coordinates in logical pixels (what clients see; the renderer scales them).

/// One logical pixel count. Physical pixels get their own type in the renderer.
pub type Logical = i32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    pub x: Logical,
    pub y: Logical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    pub w: Logical,
    pub h: Logical,
}

/// A rectangle in the global logical space shared by all monitors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub loc: Point,
    pub size: Size,
}

impl Rect {
    pub const fn new(x: Logical, y: Logical, w: Logical, h: Logical) -> Self {
        Rect {
            loc: Point { x, y },
            size: Size { w, h },
        }
    }

    pub fn right(&self) -> Logical {
        self.loc.x.saturating_add(self.size.w)
    }

    pub fn bottom(&self) -> Logical {
        self.loc.y.saturating_add(self.size.h)
    }

    pub fn overlaps_x(&self, other: &Rect) -> bool {
        self.loc.x < other.right() && other.loc.x < self.right()
    }

    pub fn overlaps_y(&self, other: &Rect) -> bool {
        self.loc.y < other.bottom() && other.loc.y < self.bottom()
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.overlaps_x(other) && self.overlaps_y(other)
    }
}
