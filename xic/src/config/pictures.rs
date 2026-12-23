//! What takes pictures of the screen: the portals and the programs they and
//! the screenshot binds run.

use super::{Keep, Privileged, SCREEN_CAPTURE, Way};

/// A screenshot into `~/Pictures/Screenshots`, `$f`, taken by `$take`, whose
/// `c` runs a program on the capture socket, and put on the clipboard; told
/// of if `notify-send` is there.
macro_rules! screenshot {
    ($take:literal) => {
        [
            "sh",
            "-c",
            concat!(
                "c() { WAYLAND_DISPLAY=\"$XIC_CAPTURE_DISPLAY\" \"$@\"; }; ",
                "d=\"${XDG_PICTURES_DIR:-$HOME/Pictures}/Screenshots\"; mkdir -p \"$d\" || exit; ",
                "f=\"$d/xic-$(date +%Y%m%d-%H%M%S).png\"; ",
                $take,
                " || exit; t=Screenshot; ",
                "c wl-copy --type image/png <\"$f\" && t=\"Screenshot copied\"; ",
                "command -v notify-send >/dev/null && notify-send -i \"$f\" \"$t\" \"$f\"; :"
            ),
        ]
    };
}

/// Print: of what is dragged round.
pub const AREA: [&str; 3] = screenshot!("g=$(c slurp) || exit; c grim -g \"$g\" \"$f\"");
/// Shift+Print: of every monitor.
pub const SCREEN: [&str; 3] = screenshot!("c grim \"$f\"");

/// Set for the screenshot binds: the portal's socket, the one through which
/// grim may capture the screen and slurp draw over it. `WAYLAND_DISPLAY`
/// stays ours, so nothing else they run is privileged.
pub const CAPTURE_VARIABLE: &str = "XIC_CAPTURE_DISPLAY";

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
pub const PORTAL_VARIABLE: &str = "XIC_PORTAL";

/// Has the user click the monitor to share, and prints its connector.
pub const CHOOSER: [&str; 5] = ["slurp", "-o", "-r", "-f", "%o"];
/// Has the user drag a rectangle or click a point, for [`CAPTURER`]'s `-g`.
pub const POINTER_AREA: [&str; 1] = ["slurp"];
pub const POINTER_POINT: [&str; 2] = ["slurp", "-p"];
/// Captures the screen, or an area of it, into a picture.
pub const CAPTURER: &str = "grim";
