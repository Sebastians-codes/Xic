//! Rendering subsystem: pure, testable, no Wayland.
//!
//! Layering (bottom → top):
//! - [`fb`]     premultiplied-ARGB framebuffer primitives
//! - [`theme`]  design tokens (colors, metrics)
//! - [`font`]   glyph rasterization + cache
//!
//! The scene graph (`crate::ui::scene`) builds on these; everything here can run
//! headless against a [`fb::Framebuf`], which is how the unit tests exercise
//! the whole pipeline without a compositor.

pub mod deco;
pub mod fb;
pub mod film;
pub mod font;
pub mod glow;
pub mod path;
pub mod quad;
pub mod shared;
