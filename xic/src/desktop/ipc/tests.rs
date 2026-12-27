use layout::{Point, Size};

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use std::time::Duration;

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        ..Options::default()
    });
    desktop.handle(Event::Resized(Size { w: 1600, h: 900 }), Duration::ZERO);
    desktop
}

/// Each window's number, workspace and state.
fn told(desktop: &Desktop) -> Vec<(u32, u32, u32)> {
    let mut snapshot = Snapshot::default();
    desktop.snapshot(&mut snapshot);
    let windows = snapshot.windows.iter();
    windows.map(|w| (w.number, w.workspace, w.state)).collect()
}

#[test]
fn the_shell_is_told_of_a_minimized_window_and_brings_it_back() {
    let mut desktop = desktop(2);
    let second = desktop.numbered(2).unwrap();
    desktop.apply(Action::Minimize(second));
    desktop.apply(Action::FocusWorkspace(WorkspaceId(3)));
    assert_eq!(told(&desktop), [(1, 1, 0), (2, 1, MINIMIZED)]);
    desktop.shell_wish(ShellWish::FocusWindow(2));
    assert_eq!(told(&desktop), [(1, 1, 0), (2, 1, FOCUSED)]);
    assert_eq!(desktop.layout.current_workspace(), WorkspaceId(0));
}

#[test]
fn the_pointer_goes_along_only_to_a_window_that_the_shell_goes_to() {
    let mut desktop = desktop(2);
    let dock = Point { x: 800, y: 890 };
    let mut ask = |wish, focus: u32| {
        let Point { x, y } = dock;
        desktop.handle(Event::Pointer { x, y }, Duration::ZERO);
        desktop.shell_wish(wish);
        let window = desktop.numbered(focus).unwrap();
        assert_eq!(desktop.layout.focus(), Some(window));
        let there = desktop.layout.resting(window).unwrap();
        let middle = Point {
            x: there.loc.x + there.size.w / 2,
            y: there.loc.y + there.size.h / 2,
        };
        let at = desktop.pointer().unwrap();
        assert!(at == dock || at == middle, "{at:?}");
        at == middle
    };
    assert!(!ask(ShellWish::FocusWindow(1), 1));
    assert!(ask(ShellWish::GoToWindow(2), 2));
    assert!(ask(ShellWish::GoToWindow(2), 2), "it has the focus already");
}
