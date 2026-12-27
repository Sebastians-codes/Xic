use std::time::Duration;

use layout::{Point, Size};

use super::*;
use crate::backend::Event;
use crate::desktop::grab::LEFT;
use crate::desktop::settings::Change;
use crate::desktop::{Desktop, Options};
use crate::input::bindings::key;
use crate::rules::Set;
use crate::server::{About, ClientId, Wish};
use crate::shell::XdgId;

const FLOAT: Set = Set {
    float: Some(true),
    ..Set::NONE
};
const FIRST: WorkspaceId = WorkspaceId(0);
const SECOND: WorkspaceId = WorkspaceId(1);

fn client(n: u32) -> WindowRef {
    WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    }
}

fn desktop() -> Desktop {
    let mut desktop = Desktop::new(Options::default());
    let size = Size { w: 1000, h: 600 };
    desktop.handle(Event::Resized(size), Duration::ZERO);
    desktop
}

/// What the user chose, and the turn that follows.
fn set(desktop: &mut Desktop, all: &[(&str, &str)]) {
    for (name, value) in all {
        let change = desktop.read_setting(name, value).expect(value);
        desktop.change(change);
    }
    desktop.turn_windows();
}

fn open(desktop: &mut Desktop, n: u32, about: About) -> WindowId {
    let wish = Wish::Mapped {
        window: client(n),
        fullscreen: false,
        settle: false,
        about: About {
            size: (400, 300),
            ..about
        },
    };
    desktop.wish(wish, Duration::ZERO);
    desktop.clients.window(client(n)).expect("open")
}

fn plain(desktop: &mut Desktop, n: u32) -> WindowId {
    open(desktop, n, About::default())
}

fn floating(desktop: &Desktop, windows: &[WindowId]) -> Vec<bool> {
    let floats = |&w: &WindowId| desktop.layout.is_floating(w);
    windows.iter().map(floats).collect()
}

#[test]
fn accepts_auto_and_what_single_workspaces_are() {
    let own = read_own("2@float; 5@tile").unwrap();
    assert_eq!((own[1], own[4]), (Some(true), Some(false)));
    assert_eq!(own.iter().flatten().count(), 2);
    assert_eq!(show_own(&own), "2@float; 5@tile");
    assert_eq!(read_own("auto"), Some(Own::default()));
    assert_eq!(show_own(&Own::default()), "auto");
}

#[test]
fn rejects_workspaces_there_are_none_of_and_other_words() {
    for value in ["", "2", "2@", "2@floating", "11@float", "2@float;2@tile"] {
        assert_eq!(read_own(value), None, "{value:?}");
    }
}

#[test]
fn a_window_opens_as_its_workspace_has_it() {
    let mut desktop = desktop();
    set(&mut desktop, &[("workspace-windows", "2@float")]);
    let tile = plain(&mut desktop, 1);
    assert!(!desktop.new_window_sizes().float);
    desktop.apply(Action::FocusWorkspace(SECOND));
    let float = plain(&mut desktop, 2);
    assert!(desktop.new_window_sizes().float);
    // Also one that a rule, or its parent, has elsewhere than the focus is.
    let set_to = |workspace| About {
        set: Set {
            workspace: Some(workspace),
            ..Set::NONE
        },
        ..About::default()
    };
    let sent = open(&mut desktop, 3, set_to(1));
    desktop.apply(Action::FocusWorkspace(FIRST));
    let away = open(&mut desktop, 4, set_to(2));
    assert_eq!(
        floating(&desktop, &[tile, float, sent, away]),
        [false, true, false, true]
    );
    // The setting for all reaches those with nothing of their own.
    let all = [("workspace-windows", "2@tile"), ("new-windows", "float")];
    set(&mut desktop, &all);
    let opens = &desktop.clients.opens;
    assert_eq!([FIRST, SECOND].map(|w| opens.floats(w)), [true, false]);
}

#[test]
fn a_workspace_turned_to_tiles_has_its_floats_tiled_and_no_other_has() {
    let mut desktop = desktop();
    set(&mut desktop, &[("new-windows", "float")]);
    let here = [1, 2, 3].map(|n| plain(&mut desktop, n));
    desktop.apply(Action::FocusWorkspace(SECOND));
    let there = plain(&mut desktop, 4);
    desktop.apply(Action::FocusWorkspace(FIRST));
    set(&mut desktop, &[("workspace-windows", "1@tile")]);
    assert_eq!(floating(&desktop, &here), [false; 3]);
    assert!(desktop.layout.is_floating(there));
    assert_eq!(desktop.layout.focus(), Some(here[2]), "it keeps the focus");
    // Everywhere else once the setting for all is changed.
    set(&mut desktop, &[("new-windows", "tile")]);
    assert!(!desktop.layout.is_floating(there));
}

/// Side by side on the strip, each can then be sized by its border.
#[test]
fn a_workspace_turned_to_floats_has_its_tiles_float_where_they_lie() {
    let mut desktop = desktop();
    let [left, right] = [1, 2].map(|n| plain(&mut desktop, n));
    desktop.apply(Action::FocusWorkspace(SECOND));
    let there = plain(&mut desktop, 3);
    desktop.apply(Action::FocusWorkspace(FIRST));
    let lie = |d: &Desktop| [left, right].map(|w| d.layout.placement(w).unwrap().rect);
    let had = lie(&desktop);
    set(&mut desktop, &[("workspace-windows", "1@float")]);
    assert_eq!(
        floating(&desktop, &[left, right, there]),
        [true, true, false]
    );
    assert_eq!(lie(&desktop), had);
    let edge = Point {
        x: had[0].loc.x + 100,
        y: had[0].bottom() + 2,
    };
    pull(&mut desktop, edge, (0, -120));
    let now = lie(&desktop);
    assert_eq!(
        now[0].size.h,
        had[0].size.h - 120,
        "a lone tile's foot is fixed"
    );
    assert_eq!(now[1], had[1]);
    set(&mut desktop, &[("workspace-windows", "auto")]);
    assert_eq!(
        (floating(&desktop, &[left, right]), lie(&desktop)),
        (vec![false; 2], had)
    );
}

#[test]
fn a_tile_by_a_rule_stays_one() {
    let mut desktop = desktop();
    let tiled = Set {
        float: Some(false),
        ..Set::NONE
    };
    let about = About {
        set: tiled,
        ..About::default()
    };
    let (ruled, late) = (open(&mut desktop, 1, about), plain(&mut desktop, 2));
    let other = plain(&mut desktop, 3);
    desktop.ruled(client(2), tiled);
    set(&mut desktop, &[("new-windows", "float")]);
    assert_eq!(
        floating(&desktop, &[ruled, late, other]),
        [false, false, true]
    );
}

#[test]
fn what_floats_by_itself_and_the_scratchpads_stay_floats() {
    let mut desktop = desktop();
    set(&mut desktop, &[("new-windows", "float")]);
    let parent = plain(&mut desktop, 1);
    let dialog = About {
        dialog: true,
        parent: Some(client(1)),
        ..About::default()
    };
    let ruled = About {
        set: FLOAT,
        ..About::default()
    };
    let (dialog, ruled) = (open(&mut desktop, 2, dialog), open(&mut desktop, 3, ruled));
    let late = plain(&mut desktop, 4);
    desktop.ruled(client(4), FLOAT);
    let scratch = plain(&mut desktop, 5);
    desktop.apply(Action::SendToScratchpad);
    desktop.apply(Action::ToggleScratchpad);
    let all = [parent, dialog, ruled, late, scratch];
    assert_eq!(floating(&desktop, &all), [true; 5]);
    set(&mut desktop, &[("new-windows", "tile")]);
    assert_eq!(floating(&desktop, &all), [false, true, true, true, true]);
}

/// As the shell says them again to a xic that has just started, where the
/// user floated a window by hand before.
#[test]
fn nothing_is_tiled_while_the_settings_are_being_said() {
    let mut desktop = desktop();
    let window = plain(&mut desktop, 1);
    desktop.apply(Action::ToggleFloating);
    let all = [("new-windows", "float"), ("workspace-windows", "1@tile")];
    set(&mut desktop, &all);
    assert!(desktop.layout.is_floating(window));
}

/// Drags a window by a point near its upper edge with Mod held, `down` far.
fn carry(desktop: &mut Desktop, window: WindowId, down: i32) {
    let now = Duration::from_secs(5);
    let rect = desktop.layout.placement(window).unwrap().rect;
    let at = |y| Event::Pointer {
        x: rect.loc.x + rect.size.w / 2,
        y: rect.loc.y + 10 + y,
    };
    desktop.handle(Event::Modifiers(0x40), now);
    desktop.handle(at(0), now);
    let left = |pressed| Event::Button {
        code: LEFT,
        pressed,
    };
    desktop.handle(left(true), now);
    desktop.handle(at(down), now);
    desktop.handle(Event::Frame, now);
}

/// Drags whatever is at a point, no key held, and lets go of it.
fn pull(desktop: &mut Desktop, at: Point, by: (i32, i32)) {
    let now = Duration::from_secs(5);
    let to = |x, y| Event::Pointer { x, y };
    desktop.handle(to(at.x, at.y), now);
    let left = Event::Button {
        code: LEFT,
        pressed: true,
    };
    desktop.handle(left, now);
    desktop.handle(to(at.x + by.0, at.y + by.1), now);
    desktop.handle(Event::Frame, now);
    let_go(desktop);
}

fn let_go(desktop: &mut Desktop) {
    let event = Event::Button {
        code: LEFT,
        pressed: false,
    };
    desktop.handle(event, Duration::from_secs(5));
}

fn arrow(desktop: &mut Desktop, code: u32) {
    let now = Duration::from_secs(5);
    desktop.handle(Event::Modifiers(0x40), now);
    for pressed in [true, false] {
        desktop.handle(Event::Key { code, pressed }, now);
    }
}

/// The share of the screen's width a window has, in tenths, and which side it
/// is at.
fn lies(desktop: &Desktop, window: WindowId) -> (i32, bool, bool) {
    let rect = desktop.layout.placement(window).unwrap().rect;
    (rect.size.w / 100, rect.loc.x < 20, rect.right() > 980)
}

#[test]
fn mod_and_an_arrow_place_the_focused_float() {
    let mut desktop = desktop();
    set(&mut desktop, &[("workspace-windows", "1@float")]);
    let (other, window) = (plain(&mut desktop, 1), plain(&mut desktop, 2));
    let was = desktop.layout.placement(window).unwrap().rect;
    let whole = (9, true, true);
    let (left, right) = ((4, true, false), (4, false, true));
    let steps = [
        (key::UP, whole),
        (key::LEFT, left),
        (key::LEFT, left),
        (key::RIGHT, right),
        (key::UP, whole),
    ];
    for (code, wanted) in steps {
        arrow(&mut desktop, code);
        assert_eq!(lies(&desktop, window), wanted, "{code}");
        assert!(desktop.layout.is_floating(window));
    }
    for _ in 0..2 {
        arrow(&mut desktop, key::DOWN);
        assert_eq!(desktop.layout.placement(window).unwrap().rect, was);
    }
    assert_eq!(desktop.layout.focus(), Some(window));
    // The letters go to the next one as ever.
    let (a, b) = (rect_x(&desktop, other), rect_x(&desktop, window));
    arrow(&mut desktop, if a < b { key::H } else { key::L });
    assert_eq!(desktop.layout.focus(), Some(other));
}

fn rect_x(desktop: &Desktop, window: WindowId) -> i32 {
    desktop.layout.placement(window).unwrap().rect.loc.x
}

#[test]
fn a_tile_an_arrow_places_where_windows_float_floats() {
    let mut desktop = desktop();
    let window = plain(&mut desktop, 1);
    set(&mut desktop, &[("workspace-windows", "1@float")]);
    desktop.apply(Action::ToggleFloating);
    assert!(!desktop.layout.is_floating(window));
    arrow(&mut desktop, key::RIGHT);
    assert_eq!(lies(&desktop, window), (4, false, true));
    assert!(desktop.layout.is_floating(window));
}

#[test]
fn arrows_move_the_focus_among_tiles_and_from_a_fullscreen_window() {
    let mut desktop = desktop();
    let (first, second) = (plain(&mut desktop, 1), plain(&mut desktop, 2));
    arrow(&mut desktop, key::LEFT);
    assert_eq!(desktop.layout.focus(), Some(first));
    assert_eq!(floating(&desktop, &[first, second]), [false; 2]);
    set(&mut desktop, &[("workspace-windows", "1@float")]);
    desktop.apply(Action::Activate(first));
    desktop.apply(Action::ToggleFullscreen);
    arrow(&mut desktop, key::RIGHT);
    assert_eq!(floating(&desktop, &[first, second]), [false, true]);
}

/// Put back into the strip there, and maximized: it comes loose and stays
/// where it is let go of.
#[test]
fn a_tile_dragged_where_windows_float_floats() {
    for (whole, floats) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut desktop = desktop();
        if floats {
            set(&mut desktop, &[("workspace-windows", "1@float")]);
        }
        let window = plain(&mut desktop, 1);
        if floats {
            desktop.apply(Action::ToggleFloating);
        }
        if whole {
            desktop.apply(Action::TogglePinFull);
        }
        let was = desktop.layout.placement(window).unwrap().rect;
        carry(&mut desktop, window, 150);
        let_go(&mut desktop);
        let placed = desktop.layout.placement(window).unwrap();
        assert_eq!(placed.floating, floats, "{whole}");
        if floats {
            assert!(placed.rect.size.w <= 600, "{:?}", placed.rect);
            let Point { y, .. } = placed.rect.loc;
            assert!(y > was.loc.y + 100, "{y}");
        }
    }
}

#[test]
fn a_tile_that_is_not_let_go_of_goes_back_to_the_strip() {
    let mut desktop = desktop();
    set(&mut desktop, &[("workspace-windows", "1@float")]);
    let window = plain(&mut desktop, 1);
    desktop.apply(Action::ToggleFloating);
    desktop.apply(Action::TogglePinFull);
    let was = desktop.layout.placement(window).unwrap();
    assert!(desktop.layout.is_maximized(window));
    carry(&mut desktop, window, 150);
    assert!(desktop.layout.is_floating(window));
    let escape = Event::Key {
        code: key::ESC,
        pressed: true,
    };
    desktop.handle(escape, Duration::from_secs(5));
    assert_eq!(desktop.layout.placement(window), Some(was));
}

#[test]
fn the_setting_of_a_closed_window_is_forgotten() {
    let mut desktop = desktop();
    let ruled = About {
        set: FLOAT,
        ..About::default()
    };
    open(&mut desktop, 1, ruled);
    assert_eq!(desktop.clients.opens.by_themselves, [(client(1), true)]);
    desktop.wish(Wish::Unmapped(client(1)), Duration::ZERO);
    assert_eq!(desktop.clients.opens.by_themselves, []);
    assert_eq!(
        desktop.read_setting("new-windows", "float"),
        Ok(Change::NewWindowsFloat(true))
    );
}
