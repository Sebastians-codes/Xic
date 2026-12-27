use layout::Size;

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
