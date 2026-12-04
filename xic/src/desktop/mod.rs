//! The desktop: the layout and what goes with it, driven by backend events
//! and the passed-in time. Pure: it turns input into layout actions and the
//! layout into a scene. It draws nothing and talks to no one.

use std::time::Duration;

use layout::{
    Action, Config, Effect, Layout, MonitorId, MonitorInfo, Rect, Size, WindowId, WorkspaceDecl,
};

use crate::backend::Event;
use crate::config;
use crate::input::bindings::{self, Command, Held};
use crate::render::scene::{self, Paint, Scene};

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Built-in coloured windows to open once there is a monitor.
    pub demo: u32,
    pub alt_is_mod: bool,
}

pub struct Desktop {
    layout: Layout,
    /// The one monitor, as large as the backend says.
    monitor: MonitorId,
    size: Size,
    options: Options,
    held: Held,
    /// Each window's number, which also picks its colour.
    numbers: Vec<(WindowId, u32)>,
    opened: u32,
    /// Reused for every action.
    effects: Vec<Effect>,
    /// The time of the event being handled.
    now: Duration,
    /// The picture may have changed since it was last taken.
    dirty: bool,
    quit: bool,
}

fn layout_config() -> Config {
    let declare = |name: &&str| WorkspaceDecl {
        name: (*name).to_owned(),
        monitor: None,
    };
    Config {
        workspaces: config::WORKSPACES.iter().map(declare).collect(),
        ..Config::default()
    }
}

impl Desktop {
    pub fn new(options: Options) -> Self {
        Desktop {
            layout: Layout::new(layout_config()),
            monitor: MonitorId::new("xic", "nested", "0"),
            size: Size::default(),
            options,
            held: Held::default(),
            numbers: Vec::new(),
            opened: 0,
            effects: Vec::new(),
            now: Duration::ZERO,
            dirty: false,
            quit: false,
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn wants_to_quit(&self) -> bool {
        self.quit
    }

    /// Whether the picture needs looking at again.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Whether something is moving, so that frames are needed without input.
    pub fn animating(&self) -> bool {
        self.layout.animating()
    }

    pub fn handle(&mut self, event: Event, now: Duration) {
        self.now = now;
        match event {
            Event::Resized(size) => self.resize(size),
            Event::Modifiers(mask) => self.held = Held::from_xkb(mask),
            Event::FocusLost => self.held = Held::default(),
            Event::Key {
                code,
                pressed: true,
            } => match bindings::press(code, self.held, self.options.alt_is_mod) {
                Some(Command::Layout(action)) => self.apply(action),
                Some(Command::Quit) => self.quit = true,
                None => {}
            },
            Event::Key { pressed: false, .. } => {}
            Event::Wheel { down } => {
                if let Some(to) = bindings::wheel(down, self.held, self.options.alt_is_mod) {
                    self.apply(Action::WheelWorkspace(to));
                }
            }
            // The next frame of whatever moves.
            Event::Frame if self.animating() => self.apply(Action::Tick),
            Event::Frame => {}
            Event::Closed => self.quit = true,
        }
    }

    fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        let first = self.size == Size::default();
        self.size = size;
        let rect = Rect::new(0, 0, size.w, size.h);
        self.apply(Action::ConnectMonitor(MonitorInfo {
            id: self.monitor.clone(),
            connector: "nested".to_owned(),
            rect,
            work: rect,
        }));
        if first {
            for _ in 0..self.options.demo {
                self.apply(Action::OpenWindow);
            }
        }
    }

    fn apply(&mut self, action: Action) {
        let mut effects = std::mem::take(&mut self.effects);
        effects.clear();
        self.layout.apply(action, self.now, &mut effects);
        for effect in &effects {
            if let Effect::Opened(window) = *effect {
                self.opened += 1;
                self.numbers.push((window, self.opened));
            }
        }
        let closing = effects.iter().find_map(|e| match e {
            Effect::RequestClose(window) => Some(*window),
            _ => None,
        });
        self.effects = effects;
        self.dirty = true;
        // A demo window closes as soon as it is asked to.
        if let Some(window) = closing {
            self.numbers.retain(|&(w, _)| w != window);
            self.apply(Action::CloseWindow(window));
        }
    }

    /// Writes the current picture into `scene` and counts it as seen.
    pub fn compose(&mut self, scene: &mut Scene) {
        let numbers = &self.numbers;
        scene::build(scene, &self.layout, &self.monitor, self.size, |window| {
            let found = numbers.iter().find(|&&(w, _)| w == window);
            let number = found.map_or(0, |&(_, n)| n);
            let index = number.saturating_sub(1) as usize % config::DEMO_COLOURS.len();
            Paint {
                colour: config::DEMO_COLOURS[index],
                number,
            }
        });
        self.dirty = false;
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests;
