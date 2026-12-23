//! What takes pictures of the screen: the portals and the programs they run.

use super::{Keep, Privileged, SCREEN_CAPTURE, Way};

/// Started with a session that has a D-Bus session bus of its own, for the day
/// ours fails: `xic-portals.conf` asks it for nothing. `-r` takes the bus name
/// from one left over.
pub const PORTAL: Privileged = Privileged {
    name: "the screen-share portal",
    argv: &["/usr/lib/xdg-desktop-portal-wlr", "-r"],
    enabled: SCREEN_CAPTURE,
    keep: Keep::Running,
    way: Way::Listening,
};

/// Our own, for screen sharing and screenshots: this same program, whatever has been installed
/// since. The desktop's `xic-portals.conf` says which of the two is asked.
/// Without a session bus of its own, xic starts it if [`PORTAL_VARIABLE`] says
/// `own`.
pub const SCREENCAST: Privileged = Privileged {
    name: "xic's own screen-share portal",
    argv: &["/proc/self/exe", "portal"],
    enabled: SCREEN_CAPTURE,
    keep: Keep::Running,
    way: Way::Listening,
};
/// Saves a screenshot and puts it on the clipboard: this same program, told
/// the picture's size and which part of it to take, the pixels its input.
pub const SHOT: &[&str] = &["/proc/self/exe", "shot"];
pub const PORTAL_VARIABLE: &str = "XIC_PORTAL";

/// Has the user click the monitor to share, and prints its connector.
pub const CHOOSER: [&str; 5] = ["slurp", "-o", "-r", "-f", "%o"];
/// Has the user drag a rectangle or click a point, for [`CAPTURER`]'s `-g`.
pub const POINTER_AREA: [&str; 1] = ["slurp"];
pub const POINTER_POINT: [&str; 2] = ["slurp", "-p"];
/// Captures the screen, or an area of it, into a picture.
pub const CAPTURER: &str = "grim";
