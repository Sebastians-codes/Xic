//! The variables xic reads, and those it sets for what it starts.

/// `XIC_NESTED_MOD=alt` makes Alt work as Mod in the nested window, since the
/// host compositor takes most Super combinations for itself.
pub const NESTED_MOD_VARIABLE: &str = "XIC_NESTED_MOD";

/// `XIC_RENDERER=cpu` draws the window with the CPU renderer; the default is
/// Vulkan, where it can be used.
pub const RENDERER_VARIABLE: &str = "XIC_RENDERER";

/// `XIC_GPU=/dev/dri/renderD128` names the GPU the Vulkan renderer uses,
/// instead of the one the host compositor names.
pub const GPU_VARIABLE: &str = "XIC_GPU";

/// Any value switches the debug overlay on from the start (`Mod+Shift+O`
/// toggles it).
pub const OVERLAY_VARIABLE: &str = "XIC_OVERLAY";

/// Names the file the open windows are remembered in, to be opened again
/// after a restart. A nested xic has none unless this names one; one on a
/// terminal uses the user's (`state_file::chosen`), or none if this is empty.
pub const REOPEN_VARIABLE: &str = "XIC_REOPEN_FILE";

/// Set for what xic starts while it runs in a window of another compositor,
/// whose session sleeps and locks: xiq leaves that to it.
pub const NESTED_VARIABLE: &str = "XIC_NESTED";
/// Says a nested xic has a D-Bus session bus of its own
/// (`dbus-run-session`), where its portal may be started.
pub const NESTED_BUS_VARIABLE: &str = "XIC_NESTED_BUS";

/// Set for what xic starts: where `xic dump` and `xic set` reach this xic.
pub const SOCKET_VARIABLE: &str = "XIC_SOCKET";

/// Tells a program started again after a restart of xic which start it is, to
/// be read back from the process that then connects.
pub const REOPENED_VARIABLE: &str = "XIC_REOPENED";

/// On a terminal: any value starts with the screen covered and the locker
/// started, as the login session does, which is logged in without a password.
pub const LOCK_VARIABLE: &str = "XIC_LOCK_AT_START";

/// What `scripts/xic-session.sh` gives the session's ready script alone, to
/// take the session back by.
pub const SESSION_VARIABLES: [&str; 2] = ["XIC_LIVE", "XIC_READY_MARK"];

/// On a terminal: any value opens the card ourselves and leaves the keyboard
/// and the switching of terminals to the console, with no input read by xic;
/// else logind gives the card and the input devices.
pub const DIRECT_VARIABLE: &str = "XIC_TTY_DIRECT";
/// On a terminal: the DRM card and the connector to show on, as
/// `/dev/dri/card2` and `eDP-2`; else the best there is.
pub const DRM_DEVICE_VARIABLE: &str = "XIC_DRM_DEVICE";
pub const CONNECTOR_VARIABLE: &str = "XIC_CONNECTOR";
/// Any value makes a tty xic panic after `PANIC_AFTER`, to prove that a
/// crash gives the terminal back.
pub const PANIC_VARIABLE: &str = "XIC_PANIC_TEST";
pub const PANIC_AFTER: std::time::Duration = std::time::Duration::from_secs(5);
