//! What is around windows: the shadow under them, and the bars over them that
//! `titlebars` switches.

/// The soft shadow around windows: how far its edge is spread, how far it
/// hangs below them, and how dark it is under the focused window and others.
pub const SHADOW: bool = false;
pub const SHADOW_RADIUS: i32 = 24;
pub const SHADOW_OFFSET: i32 = 6;
pub const SHADOW_COLOUR: u32 = 0x00_0000;
pub const SHADOW_STRENGTH: f32 = 0.45;
pub const SHADOW_INACTIVE: f32 = 0.25;
/// How much darker a floating window's shadow is than a tile's: it lies on
/// other windows, which it has to stand out from.
pub const SHADOW_FLOAT: f32 = 1.5;

/// Whether windows have titlebars until the setting says.
pub const TITLEBARS: bool = false;
/// How high one is.
pub const TITLEBAR: i32 = 32;
/// Its ground, which xiq sets to its own colour.
pub const TITLEBAR_COLOUR: u32 = 0x1c_1c24;
/// What lights up behind the mark on the button that closes.
pub const TITLEBAR_CLOSE: u32 = 0xe0_4f5f;
/// How strong what is on a bar is while its window does not have the focus.
pub const TITLEBAR_INACTIVE: f32 = 0.55;
