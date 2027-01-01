//! Window rules (SPEC.md, Window rules). `xic windows` shows each open
//! window's app id and title, to write one by.

use super::{COPIES_APP, SHOTS_APP};
use crate::rules::{Rule, Set};

const FLOAT: Set = Set {
    float: Some(true),
    ..Set::NONE
};

/// A video in a corner, over what is being done, which keeps the keys.
const CORNER: Set = Set {
    place: Some((100, 100)),
    focus: Some(false),
    reopen: Some(false),
    titlebar: Some(false),
    ..FLOAT
};

/// Opened by another program for one answer.
const PICKER: Set = Set {
    reopen: Some(false),
    ..FLOAT
};

/// Comes for one copy and goes again.
const COPIES: Set = Set {
    size: Some((1100, 720)),
    ..PICKER
};

/// Comes for one picture, and large: a screenshot is as large as a monitor.
const SHOTS: Set = Set {
    size: Some((1400, 900)),
    ..PICKER
};

/// Not to be seen at all.
const UNSEEN: Set = Set {
    titlebar: Some(false),
    ..PICKER
};

const GAME: Set = Set {
    game: Some(true),
    ..Set::NONE
};

const fn titled(title: &'static str, set: Set) -> Rule {
    Rule {
        title: Some(title),
        set,
        ..Rule::ANY
    }
}

const fn app(app_id: &'static str, set: Set) -> Rule {
    Rule {
        app_id: Some(app_id),
        set,
        ..Rule::ANY
    }
}

/// Of two that set the same, the later wins.
pub const RULES: &[Rule] = &[
    // Firefox's picture-in-picture, and Chromium's.
    titled("Picture-in-Picture", CORNER),
    titled("Picture in picture", CORNER),
    // File pickers, which may come with no parent to float over.
    app("xdg-desktop-portal-gtk", PICKER),
    app("org.freedesktop.impl.portal.desktop.*", PICKER),
    // `wl-copy` and `wl-paste` are not offered the clipboard without a window,
    // so they open one, a clear pixel, until it has the focus. What is marked
    // in a terminal is often copied so: the others are not to move for it.
    app("io.github.bugaevc.wl-clipboard", UNSEEN),
    app(COPIES_APP, COPIES),
    app(SHOTS_APP, SHOTS),
    app("org.gnome.Calculator", FLOAT),
    app("org.kde.kcalc", FLOAT),
    // Games by their name alone: few say what they show. Proton's games are
    // `steam_app_` and a number.
    app("gamescope", GAME),
    app("steam_app_*", GAME),
];
