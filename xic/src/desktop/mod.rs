//! The desktop: the layout and what goes with it, driven by backend events
//! and the passed-in time. Pure: it turns input into layout actions and the
//! layout into a scene. It draws nothing and talks to no one.

mod clients;
mod pointer;
mod repeat;

use std::time::Duration;

use layout::{
    Action, Config, Effect, Layout, MonitorId, MonitorInfo, Rect, Size, WindowId, WorkspaceDecl,
};

use crate::backend::Event;
use crate::config;
use crate::input::bindings::{self, Command, Held};
use crate::render::overlay::Overlay;
use crate::render::scene::{self, Paint, Scene};
use clients::Clients;

use repeat::Repeat;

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
    repeat: Repeat,
    /// The window the pointer is over.
    hovered: Option<WindowId>,
    /// Each window's number, which also picks its colour.
    numbers: Vec<(WindowId, u32)>,
    opened: u32,
    clients: Clients,
    /// Reused for every action.
    effects: Vec<Effect>,
    /// The time of the event being handled.
    now: Duration,
    /// The picture may have changed since it was last taken.
    dirty: bool,
    quit: bool,
    /// `None` while the debug overlay is off, which then costs nothing.
    overlay: Option<Overlay>,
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
            repeat: Repeat::default(),
            hovered: None,
            numbers: Vec::new(),
            opened: 0,
            clients: Clients::default(),
            effects: Vec::new(),
            now: Duration::ZERO,
            dirty: false,
            quit: false,
            overlay: None,
        }
    }

    pub fn options(&self) -> Options {
        self.options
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

    pub fn overlay_shown(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn show_overlay(&mut self, show: bool) {
        if show != self.overlay_shown() {
            self.overlay = show.then(Overlay::default);
            self.dirty = true;
        }
    }

    /// What the last frame cost, for the overlay to show on the next one. It
    /// asks for no frame of its own.
    pub fn frame_cost(&mut self, cost: Duration) {
        if let Some(overlay) = &mut self.overlay {
            overlay.cost = cost;
        }
    }

    /// Notes the time, for what happens before the next event.
    pub fn set_time(&mut self, now: Duration) {
        self.now = now;
    }

    /// When something is due without any event: only while a repeating key is
    /// held.
    pub fn deadline(&self) -> Option<Duration> {
        self.repeat.due()
    }

    /// Does what is due by now.
    pub fn timeout(&mut self) {
        let Some(code) = self.repeat.fire(self.now) else {
            return;
        };
        match bindings::press(code, self.held, self.options.alt_is_mod) {
            Some(Command::Layout(action)) if self.repeat.is_of(&action) => self.apply(action),
            // The modifiers changed under the key: it means something else.
            _ => self.repeat.stop(),
        }
    }

    pub fn handle(&mut self, event: Event, now: Duration) {
        self.now = now;
        match event {
            Event::Resized(size) => self.resize(size),
            Event::Modifiers(mask) => self.held = Held::from_xkb(mask),
            Event::FocusLost => {
                self.held = Held::default();
                self.repeat.stop();
            }
            Event::RepeatInfo { rate, delay } => self.repeat.configure(rate, delay),
            Event::Key {
                code,
                pressed: true,
            } => self.press(code),
            Event::Key {
                code,
                pressed: false,
            } => self.repeat.release(code),
            Event::Pointer { x, y } => self.point(x, y),
            Event::PointerLeft => self.hovered = None,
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

    fn press(&mut self, code: u32) {
        // Whatever was repeating, a new key ends it.
        self.repeat.stop();
        match bindings::press(code, self.held, self.options.alt_is_mod) {
            Some(Command::Layout(action)) => {
                if bindings::repeats(&action) {
                    self.repeat.start(code, action.clone(), self.now);
                }
                self.apply(action);
            }
            Some(Command::ToggleOverlay) => self.show_overlay(!self.overlay_shown()),
            Some(Command::Quit) => self.quit = true,
            None => {}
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
        let mut closing = None;
        for &effect in &effects {
            match effect {
                Effect::Opened(window) => {
                    self.opened += 1;
                    self.numbers.push((window, self.opened));
                }
                Effect::RequestClose(window) if !self.clients.is_client(window) => {
                    closing = Some(window);
                }
                _ => {}
            }
            self.clients.hear(effect);
        }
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
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        self.dirty = false;
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests;
