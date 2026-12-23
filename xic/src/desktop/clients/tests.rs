use std::time::Duration;

use layout::rng::Rng;
use layout::{Horizontal, MonitorId, MonitorInfo, Size, Vertical, WorkspaceId};

use super::*;
use crate::desktop::{Event, Options};
use crate::shell::XdgId;

type Seen = (WindowRef, Rect, Rect);

/// What is in sight as each window's placement says, asked one by one: the
/// floats of the shown workspaces, the top one first, then the tiles in the
/// order the windows came.
fn asked(desktop: &Desktop) -> (Vec<Seen>, Vec<Seen>) {
    let layout = &desktop.layout;
    let seen = |window: WindowId, client: WindowRef| {
        let placed = layout.placement(window)?;
        let on = layout.monitor_info(placed.monitor)?;
        let at = (client, placed.rect, on.rect);
        placed.on_screen.then_some((placed.floating, at))
    };
    let shown = desktop.monitors().filter_map(|m| {
        let shown = layout.shown_on(m.name())?;
        layout.workspace(shown)
    });
    let floats = shown.flat_map(|ws| ws.floating().iter().rev());
    let floats = floats.filter_map(|&w| seen(w, desktop.clients.of(w)?));
    let floats: Vec<Seen> = floats.map(|(_, at)| at).collect();
    let tiles = desktop.clients.windows.iter();
    let tiles = tiles.filter_map(|&(w, client, _)| seen(w, client));
    let tiles = tiles.filter(|t| !t.0).map(|(_, at)| at);
    let all = floats.iter().copied().chain(tiles).collect();
    (all, floats)
}

fn second_monitor() -> MonitorInfo {
    let rect = Rect::new(1000, 0, 800, 600);
    MonitorInfo {
        id: MonitorId::new("Other", "Screen", "2"),
        connector: "HDMI-A-9".into(),
        rect,
        work: rect,
    }
}

fn action(rng: &mut Rng, windows: &[WindowId], now: &mut Duration) -> Action {
    let window = windows.get(rng.below(windows.len())).copied();
    let side = [Horizontal::Left, Horizontal::Right][rng.below(2)];
    let way = [Vertical::Up, Vertical::Down][rng.below(2)];
    let workspace = WorkspaceId(rng.below(4));
    let size = Size {
        w: 50 + rng.below(900) as i32,
        h: 50 + rng.below(500) as i32,
    };
    let on = rng.below(2) == 0;
    match (rng.below(18), window) {
        (0, _) if windows.len() < 30 => Action::OpenWindow,
        (1, _) if windows.len() < 30 => Action::OpenFloating {
            parent: window.filter(|_| on),
            size,
        },
        (2, Some(window)) => Action::CloseWindow(window),
        (3, _) => Action::FocusColumn(side),
        (4, _) => Action::ConsumeOrExpel(side),
        (5, _) => Action::ToggleFullscreen,
        (6, _) => Action::ToggleFloating,
        (7, _) => Action::FocusWorkspace(workspace),
        (8, _) => Action::MoveColumnToWorkspace(workspace),
        (9, _) => Action::Overview(on),
        (10, _) => Action::SendToScratchpad,
        (11, _) => Action::ToggleScratchpad,
        (12, _) => Action::ConnectMonitor(second_monitor()),
        (13, _) if on => Action::DisconnectMonitor(second_monitor().name()),
        (14, Some(window)) => Action::Raise(window),
        (15, _) => Action::FocusWindow(way),
        (16, _) => {
            *now += Duration::from_millis(rng.below(300) as u64);
            Action::Tick
        }
        (_, Some(window)) => Action::PointerFocus(window),
        _ => Action::OpenWindow,
    }
}

/// Lists what is in sight after every step of made-up use and compares.
/// Returns how many floats and tiles it compared.
fn run(seed: u64) -> (usize, usize) {
    let mut rng = Rng::new(seed);
    let mut desktop = Desktop::new(Options {
        demo: 0,
        alt_is_mod: false,
    });
    let size = Size { w: 1000, h: 600 };
    desktop.handle(Event::Resized(size), Duration::ZERO);
    let (mut windows, mut now, mut effects) = (Vec::new(), Duration::ZERO, Vec::new());
    let mut compared = (0, 0);
    for step in 0..2000 {
        let next = action(&mut rng, &windows, &mut now);
        if let Action::CloseWindow(window) = next {
            windows.retain(|&w| w != window);
        }
        effects.clear();
        desktop.layout.apply(next.clone(), now, &mut effects);
        for effect in &effects {
            let Effect::Opened(window) = *effect else {
                continue;
            };
            windows.push(window);
            // Now and then one is not a client's.
            if rng.below(5) > 0 {
                let client = WindowRef {
                    client: ClientId::made(step),
                    xdg: XdgId::made(step),
                };
                desktop.clients.windows.push((window, client, 0));
            }
        }
        let (all, floats) = asked(&desktop);
        let listed: Vec<Seen> = desktop.client_windows().collect();
        assert_eq!(listed, all, "seed {seed}, step {step}, {next:?}");
        let listed: Vec<Seen> = desktop.client_floats().collect();
        assert_eq!(listed, floats, "seed {seed}, step {step}, {next:?}");
        compared = (
            compared.0 + floats.len(),
            compared.1 + all.len() - floats.len(),
        );
    }
    compared
}

#[test]
fn the_windows_in_sight_are_those_each_placement_says_in_the_same_order() {
    let (mut floats, mut tiles) = (0, 0);
    for seed in 0..8 {
        let found = run(seed);
        (floats, tiles) = (floats + found.0, tiles + found.1);
    }
    assert!(
        floats > 500 && tiles > 500,
        "{floats} floats, {tiles} tiles"
    );
}
