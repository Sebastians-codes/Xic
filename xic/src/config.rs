//! All settings, as Rust: change and recompile. Features are switched by the
//! `const` bools here.

/// The declared workspaces, in `Mod+1..0` order.
pub const WORKSPACES: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];

/// The nested window's size when the host leaves it to us.
pub const NESTED_SIZE: (i32, i32) = (1280, 800);

/// `XIC_NESTED_MOD=alt` makes Alt work as Mod in the nested window, since the
/// host compositor takes most Super combinations for itself.
pub const NESTED_MOD_VARIABLE: &str = "XIC_NESTED_MOD";

/// `XIC_GPU=/dev/dri/renderD128` names the GPU the Vulkan renderer uses,
/// instead of the one the host compositor names.
pub const GPU_VARIABLE: &str = "XIC_GPU";

/// Any value switches the debug overlay on from the start (`Mod+Shift+O`
/// toggles it).
pub const OVERLAY_VARIABLE: &str = "XIC_OVERLAY";
/// The overlay: outlines around what was redrawn, and a panel with the
/// frame's CPU time in microseconds.
pub const OVERLAY_DAMAGE: u32 = 0xff_00ff;
pub const OVERLAY_OUTLINE: i32 = 2;
pub const OVERLAY_PANEL: u32 = 0x00_0000;
pub const OVERLAY_TEXT: u32 = 0x00_ff66;

/// `XIC_RECORD=file` writes every input of the run there, for `xic replay`.
pub const RECORD_VARIABLE: &str = "XIC_RECORD";

/// Colours, `0xRRGGBB`.
pub const BACKGROUND: u32 = 0x1d_1f21;
pub const WORKSPACE_NUMBER: u32 = 0x37_3b41;
pub const WINDOW_NUMBER: u32 = 0x1d_1f21;
pub const FOCUS_RING: u32 = 0xff_ffff;
pub const FOCUS_RING_WIDTH: i32 = 3;
/// The demo windows take these in turn.
pub const DEMO_COLOURS: [u32; 8] = [
    0xcc_6666, 0xb5_bd68, 0xf0_c674, 0x81_a2be, 0xb2_94bb, 0x8a_beb7, 0xde_935f, 0x70_c0b1,
];

/// The `wl_fixes` global.
pub const FIXES: bool = true;

/// Executables trusted with privileged globals, as `/proc/<pid>/exe` names
/// them. Empty until xiq runs on xic.
pub const TRUSTED_EXECUTABLES: &[&str] = &[];

/// The most unsent bytes a client may let pile up before it is disconnected.
pub const OUTGOING_CAP: usize = 256 * 1024;
