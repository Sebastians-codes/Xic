//! What a toplevel is told about itself.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shape {
    /// `(0, 0)`: as the client likes.
    pub size: (i32, i32),
    pub fullscreen: bool,
    /// Above the strip, at a size of its own: tiled on no side.
    pub floating: bool,
    /// Has keyboard focus.
    pub activated: bool,
    /// Out of sight: need not draw.
    pub suspended: bool,
}
