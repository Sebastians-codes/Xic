//! Random action sequences with every invariant checked after each step.

use crate::{Change, Dest, Opening, Place, Sight};
use std::time::SystemTime;

use super::*;
use crate::Tune;
use crate::rng::Rng;

const STEPS: usize = 10_000;
/// Opening beyond this many windows closes one instead.
const WINDOWS: usize = 12;

struct Run {
    rng: Rng,
    layout: Layout,
    windows: Vec<WindowId>,
    now: Duration,
    effects: Vec<Effect>,
}

impl Run {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let view_mode = match rng.below(4) {
            0 => ViewMode::Center,
            _ => ViewMode::SnapToEdge,
        };
        let config = Config {
            view_mode,
            free_workspaces: rng.below(2) == 0,
            ..config(rng.below(11))
        };
        let mut run = Run {
            rng,
            layout: Layout::new(config),
            windows: Vec::new(),
            now: Duration::ZERO,
            effects: Vec::new(),
        };
        run.apply(Action::ConnectMonitor(monitor_a()));
        run.apply(Action::ConnectMonitor(monitor_b()));
        run
    }

    fn apply(&mut self, action: Action) {
        self.effects.clear();
        self.layout.apply(action, self.now, &mut self.effects);
        for effect in &self.effects {
            if let Effect::Opened(window) = effect {
                self.windows.push(*window);
            }
        }
    }

    /// Going over the windows once must find what asking for each does.
    fn check_sight(&self, seed: u64, step: usize) {
        let layout = &self.layout;
        let mut once = Vec::new();
        layout.each_in_sight(|s| once.push(s));
        let asked = |&window: &WindowId| {
            let placed = layout.placement(window).filter(|p| p.on_screen)?;
            let screen = layout.monitor_info(placed.monitor).expect("connected").rect;
            Some(Sight {
                window,
                rect: placed.rect,
                screen,
                floating: placed.floating,
                fullscreen: placed.fullscreen,
            })
        };
        let asked: Vec<_> = self.windows.iter().filter_map(asked).collect();
        assert_eq!(once.len(), asked.len(), "seed {seed}, step {step}");
        for one in asked {
            assert!(once.contains(&one), "seed {seed}, step {step}: {one:?}");
        }
    }

    /// Going over a workspace once must draw each window where asking for it
    /// does, at rest and on its way.
    fn check_drawn(&self, seed: u64, step: usize) {
        let layout = &self.layout;
        let asked = |window| {
            let fullscreen = layout.placement(window)?.fullscreen;
            Some((window, layout.drawn(window)?, fullscreen))
        };
        for (index, strip) in layout.workspaces.iter().enumerate() {
            let ws = WorkspaceId(index);
            let mut once = Vec::new();
            layout.each_tile_drawn(ws, |w, rect, full| once.push((w, rect, full)));
            let tiled = strip.columns.iter().flat_map(|c| c.windows.iter());
            let tiled: Vec<_> = tiled.filter_map(|&w| asked(w)).collect();
            assert_eq!(once, tiled, "seed {seed}, step {step}");
            for &w in &strip.floating {
                let once = layout.float_drawn(ws, w);
                assert_eq!(once, layout.drawn(w), "seed {seed}, step {step}");
            }
        }
    }

    /// The shares of a column's rows must be what looking each up and
    /// averaging for it gives.
    fn check_shares(&self, seed: u64, step: usize) {
        let columns = self.layout.workspaces.iter().flat_map(|w| &w.columns);
        for column in columns {
            let of = |w: WindowId| column.heights.iter().find(|h| h.0 == w).map(|h| h.1);
            let known: Vec<f64> = column.windows.iter().filter_map(|&w| of(w)).collect();
            let other = match known.len() {
                0 => 1.0,
                n => known.iter().sum::<f64>() / n as f64,
            };
            let share = column.shares();
            for (row, &w) in column.windows.iter().enumerate() {
                assert_eq!(
                    share(row, w),
                    of(w).unwrap_or(other),
                    "seed {seed}, step {step}"
                );
            }
        }
    }

    /// Finding the window at a point in one pass must find what asking for
    /// one window after another does: at random points, and at the corners
    /// of each window and just past them.
    fn check_points(&self, seed: u64, step: usize) {
        let layout = &self.layout;
        let inside = |r: Rect, p: Point| {
            (r.loc.x..r.right()).contains(&p.x) && (r.loc.y..r.bottom()).contains(&p.y)
        };
        let mut rng = Rng::new(seed << 32 | step as u64);
        for index in 0..layout.workspaces.len() {
            let ws = WorkspaceId(index);
            let strip = &layout.workspaces[index];
            let floats = strip.floating.iter().rev();
            let floats = floats.filter(|&&w| !layout.float_hidden(ws, w));
            let tiled = strip.columns.iter().flat_map(|c| c.windows.iter());
            let order: Vec<WindowId> = floats.chain(tiled).copied().collect();
            let rects = |w: &WindowId| layout.placement(*w).map(|p| p.rect);
            let mut points: Vec<Point> = (0..8)
                .map(|_| Point {
                    x: rng.below(6000) as i32 - 2000,
                    y: rng.below(3000) as i32 - 500,
                })
                .collect();
            for r in order.iter().filter_map(rects) {
                let (x, y) = (r.loc.x, r.loc.y);
                let corners = [
                    (x, y),
                    (r.right() - 1, r.bottom() - 1),
                    (r.right(), r.bottom()),
                ];
                points.extend(corners.map(|(x, y)| Point { x, y }));
            }
            for at in points {
                let asked = order
                    .iter()
                    .find(|&w| rects(w).is_some_and(|r| inside(r, at)));
                let once = layout.window_at(ws, at);
                assert_eq!(once, asked.copied(), "seed {seed}, step {step}, {at:?}");
                let asked = order
                    .iter()
                    .find(|&&w| layout.drawn(w).is_some_and(|r| inside(r, at)));
                let once = layout.window_drawn_at(ws, at);
                assert_eq!(
                    once,
                    asked.copied(),
                    "drawn: seed {seed}, step {step}, {at:?}"
                );
            }
        }
    }

    fn window(&mut self) -> Option<WindowId> {
        let at = self.rng.below(self.windows.len());
        self.windows.get(at).copied()
    }

    fn side(&mut self) -> Horizontal {
        [Horizontal::Left, Horizontal::Right][self.rng.below(2)]
    }

    fn vertical(&mut self) -> Vertical {
        [Vertical::Up, Vertical::Down][self.rng.below(2)]
    }

    fn open_or_close(&mut self) -> Action {
        let full = self.windows.len() >= WINDOWS;
        if !full && self.rng.below(2) == 0 {
            return Action::OpenWindow;
        }
        let at = self.rng.below(self.windows.len());
        match self.windows.is_empty() {
            true => Action::OpenWindow,
            false => Action::CloseWindow(self.windows.swap_remove(at)),
        }
    }

    fn monitor_change(&mut self) -> Action {
        // Now and then a twin of B shows up, told apart by its connector.
        let mut info = [monitor_a(), monitor_b(), monitor_b()][self.rng.below(3)].clone();
        if info.id == id_b() && self.rng.below(4) == 0 {
            info.connector = "DP-1".into();
            info.rect.loc.x = -1920;
            info.work.loc.x = -1920;
        }
        match self.rng.below(3) {
            0 => Action::DisconnectMonitor(info.name()),
            _ => Action::ConnectMonitor(info),
        }
    }

    fn arrange(&mut self) -> Action {
        match self.rng.below(13) {
            12 => Action::MoveAside(self.side()),
            11 => self.size_float(),
            9 => self.resize(),
            10 => match self.window() {
                Some(window) => Action::ResetSize(window),
                None => Action::OpenWindow,
            },
            0 => Action::MoveColumn {
                to: self.side(),
                cross: self.rng.below(2) == 0,
            },
            1 => Action::MoveWindow(self.vertical()),
            2 | 3 => Action::ConsumeOrExpel(self.side()),
            4 => Action::CyclePresetWidth,
            5 => Action::GrowWidth,
            6 => Action::ShrinkWidth,
            7 => Action::TogglePinFull,
            _ => Action::ToggleFullscreen,
        }
    }

    fn resize(&mut self) -> Action {
        let Some(window) = self.window() else {
            return Action::OpenWindow;
        };
        let width = (self.side(), self.rng.below(3000) as i32 - 200);
        let height = (self.vertical(), self.rng.below(2000) as i32 - 200);
        Action::ResizeTiled {
            window,
            width: (self.rng.below(3) > 0).then_some(width),
            height: (self.rng.below(3) > 0).then_some(height),
        }
    }

    fn size_float(&mut self) -> Action {
        let Some(window) = self.window() else {
            return Action::OpenWindow;
        };
        let mut at = || self.rng.below(5000) as i32 - 1000;
        let rect = Rect::new(at(), at(), at(), at());
        let side = (self.rng.below(2) == 0).then_some(self.side());
        let edge = (self.rng.below(2) == 0).then_some(self.vertical());
        Action::SizeFloating {
            window,
            rect,
            from: (side, edge),
        }
    }

    fn workspace(&mut self) -> Action {
        let workspace = ws(1 + self.rng.below(10));
        match self.rng.below(5) {
            4 => Action::FocusMonitor([name_a(), name_b()][self.rng.below(2)].clone()),
            0 => Action::FocusWorkspace(workspace),
            1 => Action::MoveColumnToWorkspace(workspace),
            2 if self.rng.below(8) == 0 => Action::StartFree,
            2 => Action::WheelWorkspace(self.vertical()),
            _ => Action::MoveWorkspaceToMonitor {
                workspace,
                monitor: [name_a(), name_b()][self.rng.below(2)].clone(),
            },
        }
    }

    /// Any setting, values far apart among them.
    fn tune(&mut self) -> Tune {
        let share = [0.01, 0.1, 0.5, 0.9, 1.0][self.rng.below(5)];
        match self.rng.below(10) {
            8 => Tune::FreeWorkspaces(self.rng.below(2) == 0),
            0 => Tune::Gaps([0, 4, 40, 256][self.rng.below(4)]),
            1 => Tune::DefaultWidth(share),
            2 => Tune::Presets(vec![share / 2.0, share]),
            3 => Tune::WidthStep(share),
            4 => Tune::MinWidth(share),
            5 => Tune::WheelCooldown(Duration::from_millis(self.rng.below(500) as u64)),
            6 => Tune::ViewMode([ViewMode::SnapToEdge, ViewMode::Center][self.rng.below(2)]),
            7 => Tune::Primary([id_a(), id_b()][self.rng.below(2)].clone(), None),
            _ => Tune::SpringStiffness([100.0, 800.0, 100_000.0][self.rng.below(3)]),
        }
    }

    fn rect(&mut self) -> Rect {
        let mut at = |most: usize| self.rng.below(most) as i32;
        Rect::new(at(9000) - 3000, at(4000) - 1000, at(5000), at(3000))
    }

    /// Where the pointer may be: often by an edge of A.
    fn point(&mut self) -> Point {
        let Point { x, y } = self.rect().loc;
        match self.rng.below(6) {
            0 => Point { x: 1, y: 700 },
            1 => Point { x: 2558, y: 700 },
            2 => Point { x: 1200, y: 1 },
            _ => Point { x, y },
        }
    }

    fn opening(&mut self, size: Size) -> Opening {
        Opening {
            float: self.rng.below(2) == 0,
            size,
            place: self.place(),
            parent: self.window().filter(|_| self.rng.below(2) == 0),
            on: self.dest(),
            focus: self.rng.below(2) == 0,
        }
    }

    fn change(&mut self, size: Size) -> Change {
        Change {
            float: [None, Some(true), Some(false)][self.rng.below(3)],
            size: (self.rng.below(2) == 0).then_some(size),
            place: self.place(),
            on: self.dest(),
        }
    }

    fn place(&mut self) -> Option<Place> {
        let at = (self.rng.below(101) as u8, self.rng.below(101) as u8);
        (self.rng.below(2) == 0).then_some(at)
    }

    fn dest(&mut self) -> Option<Dest> {
        let workspace = WorkspaceId(self.rng.below(12));
        let monitor = [name_a(), name_b()][self.rng.below(2)].id.clone();
        [
            None,
            Some(Dest::Workspace(workspace)),
            Some(Dest::Monitor(monitor)),
        ][self.rng.below(3)]
        .clone()
    }

    fn floating(&mut self) -> Action {
        let size = Size {
            w: 1 + self.rng.below(3000) as i32,
            h: 1 + self.rng.below(2000) as i32,
        };
        let Some(window) = self.window() else {
            return Action::OpenFloating { parent: None, size };
        };
        let rect = self.rect();
        match self.rng.below(24) {
            22 => Action::Turn {
                workspace: WorkspaceId(self.rng.below(10)),
                float: self.rng.below(2) == 0,
                but: Vec::from_iter((self.rng.below(3) == 0).then_some(window)),
            },
            0 if self.windows.len() < WINDOWS => Action::OpenFloating {
                parent: self.window().filter(|_| self.rng.below(2) == 0),
                size,
            },
            1 => Action::SetFloating {
                window,
                on: self.rng.below(2) == 0,
            },
            2 if self.rng.below(2) == 0 => Action::PlaceFloating { window, rect },
            2 => {
                let at = self.point();
                match self.rng.below(3) {
                    0 => Action::DropFloating { window, rect, at },
                    _ => Action::DragFloating { window, rect, at },
                }
            }
            3 => Action::Raise(window),
            4 => Action::ToggleFloatingFocus,
            5 => Action::ClientResized {
                window,
                size,
                answer: self.rng.below(2) == 0,
            },
            6 => Action::SetLimits {
                window,
                min: rect.size,
                max: size,
            },
            7 => Action::SetFullscreen {
                window,
                on: self.rng.below(2) == 0,
            },
            8 => Action::Activate(window),
            9 => {
                let at = rect.loc;
                Action::Carry { window, rect, at }
            }
            10 => Action::Drop {
                window,
                at: self.point(),
            },
            11 => Action::PutBack(window),
            12 => Action::KeepFloating(window),
            13 => Action::ScrollCarried,
            14 if self.windows.len() < WINDOWS => Action::Open(self.opening(size)),
            15 => Action::Change {
                window,
                to: self.change(size),
            },
            16 => Action::SendToScratchpad,
            17 => Action::ToggleScratchpad,
            18 => Action::ClientDrew { window, size },
            19 => Action::Minimize(window),
            21 => Action::Reframe {
                window,
                by: [32, -32][self.rng.below(2)],
            },
            20 => Action::Activate(window),
            _ => Action::ToggleFloating,
        }
    }

    fn overview(&mut self) -> Action {
        match self.rng.below(6) {
            0 => Action::Overview(self.rng.below(2) == 0),
            1 => Action::OverviewAt(self.rng.below(5) as f64 / 4.0),
            2 => Action::OverviewScroll(self.vertical()),
            3 => Action::OverviewFocus(self.vertical()),
            4 => Action::ToggleOverview,
            _ => Action::Tune(Tune::AnimateWindows(self.rng.below(2) == 0)),
        }
    }

    fn next_action(&mut self) -> Action {
        match self.rng.below(24) {
            20..=23 => self.floating(),
            0..=3 => self.open_or_close(),
            4 | 5 => Action::FocusColumn(self.side()),
            6 => Action::FocusWindow(self.vertical()),
            7..=10 => self.arrange(),
            11 | 12 => self.workspace(),
            13 => self.monitor_change(),
            14 | 15 => self.window().map_or(Action::Tick, Action::PointerFocus),
            16 => Action::CloseFocused,
            17 if self.rng.below(4) == 0 => Action::Tune(self.tune()),
            18 if self.rng.below(2) == 0 => self.overview(),
            _ => {
                // Mostly a frame or two; now and then long enough to settle.
                let most = [20, 400][usize::from(self.rng.below(8) == 0)];
                self.now += Duration::from_millis(self.rng.below(most) as u64);
                Action::Tick
            }
        }
    }
}

fn run(seed: u64) {
    let mut run = Run::new(seed);
    for step in 0..STEPS {
        let action = run.next_action();
        run.apply(action.clone());
        if let Err(violation) = run.layout.check() {
            panic!(
                "seed {seed}, step {step}, {action:?}: {violation:?}\n{}",
                run.layout.dump()
            );
        }
        run.check_sight(seed, step);
        run.check_points(seed, step);
        run.check_drawn(seed, step);
        run.check_shares(seed, step);
    }
    run.now += Duration::from_secs(5);
    run.apply(Action::Tick);
    assert!(
        !run.layout.animating(),
        "seed {seed}\n{}",
        run.layout.dump()
    );
}

#[test]
fn random_actions_keep_invariants() {
    let since_epoch = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    let today = since_epoch.as_nanos() as u64;
    println!("time-seeded run: seed {today}");
    let seeds = (0..20).chain([today]);
    std::thread::scope(|scope| {
        for seed in seeds {
            let thread = std::thread::Builder::new().name(format!("seed {seed}"));
            thread.spawn_scoped(scope, move || run(seed)).unwrap();
        }
    });
}
