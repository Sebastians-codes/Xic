//! The desktop: the layout and what goes with it, driven by backend events
//! and the passed-in time. Pure: it turns input into layout actions and the
//! layout into a scene. It draws nothing and talks to no one.

mod animate;
mod clients;
pub mod clips;
mod compose;
mod direct;
mod drag;
mod due;
pub mod fades;
mod game;
mod gestures;
pub mod grab;
mod hiding;
mod ipc;
mod jump;
mod keys;
mod locked;
pub mod monitors;
mod moved;
mod overview;
mod overview_titles;
pub mod picker;
mod picking;
mod pin;
mod pointer;
pub mod recording;
mod repeat;
mod returning;
mod ruled;
pub mod settings;
mod settling;
pub mod sharing;
mod shell_keys;
mod switcher;
mod switching;

use std::time::Duration;

use layout::{Action, Config, Effect, Layout, Point, WindowId, WorkspaceDecl};

use crate::backend::Event;
use crate::config;
use crate::game::Game;
use crate::input::bindings::{self, Held, Spawn};
use crate::night::Night;
use crate::render::overlay::Overlay;
use crate::render::scene::{self, Cover, Look, Stage};
use crate::reopen::Returning;
use crate::server::Order;
use clients::{Clients, Deed};
use fades::Fades;
use monitors::Monitors;
pub use monitors::{Monitor, OWN, Plug};
pub use moved::Moved;
pub use picking::{Shot, on_monitor};

use repeat::Repeat;
use switcher::Switcher;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Built-in coloured windows to open once there is a monitor.
    pub demo: u32,
    pub alt_is_mod: bool,
}

pub struct Desktop {
    layout: Layout,
    monitors: Monitors,
    options: Options,
    held: Held,
    /// Keys a bind took: their release is not for the clients either.
    swallowed: Vec<u32>,
    /// Programs the binds asked to be started.
    spawns: Vec<Spawn>,
    /// What keys asked of the session on hardware.
    asks: Vec<bindings::Session>,
    /// Where the pointer is among the monitors, while it is on one.
    pointer: Option<Point>,
    /// And on which.
    over: Option<u32>,
    /// The pointer is on a popup: focus stays with the popup's window.
    on_popup: bool,
    /// The buttons down that the overview took.
    overview_pressed: Vec<u32>,
    /// Some client holds a popup grab: the focus does not follow the pointer.
    grabbed: bool,
    repeat: Repeat,
    swipes: gestures::Swipes,
    switcher: Switcher<WindowId>,
    shown: switching::shown::Shown,
    pin: pin::Pin,
    grab: grab::Grab,
    picking: picking::Picking,
    recording: recording::Recording,
    /// What the user gave programs to share, by whose question.
    shared: Vec<(u64, Option<sharing::Shared>)>,
    hiding: hiding::Hiding,
    /// A key moved the focus, and nobody has heard of it yet.
    keyed: bool,
    /// A key moved the focus or set out to, the cursor not yet asked after.
    sought: bool,
    /// A key moved the focused window about, the pointer to follow.
    shoved: bool,
    /// What draws the monitors can blur.
    blur_drawn: bool,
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
    /// How many actions the layout was given: nothing else changes it.
    applied: u64,
    /// The layout may have changed since the shell was told of it.
    changed: bool,
    moved: Moved,
    /// After a restart, for a while.
    returning: Option<Returning>,
    /// Whether a resting overview's titles are up.
    titled: bool,
    quit: bool,
    /// The session is locked.
    locked: bool,
    /// Windows are opened again after a restart.
    reopens: bool,
    look: Look,
    /// The window under the pointer takes the focus.
    follows_mouse: bool,
    /// Counts the changes of settings.
    settings_version: u64,
    /// What each setting is when nobody has changed it, as the shell is told.
    defaults: Vec<String>,
    /// `None` while the debug overlay is off, which then costs nothing.
    overlay: Option<Overlay>,
    /// Windows grow in, shrink out and slide.
    animate: bool,
    fades: Fades,
    /// Popups come or go.
    server_moves: bool,
    /// What may be shown straight from a client's buffer.
    direct: direct::Direct,
    night: Night,
    game: Game,
    clips: clips::Clips,
    shell_keys: shell_keys::ShellKeys,
    keymap: settings::keyboard::Keymap,
    /// Clients were told to draw while something moves: the next picture
    /// waits for them until then.
    frame_hold: Option<Duration>,
    /// When clients last waited for a frame to draw.
    drawn_at: Option<Duration>,
}

fn layout_config() -> Config {
    let declare = |&(name, home): &(&str, config::Home)| WorkspaceDecl {
        name: name.to_owned(),
        monitor: Some(config::identity(home)),
    };
    Config {
        workspaces: config::WORKSPACES.iter().map(declare).collect(),
        primary: Some(config::identity(config::PRIMARY)),
        ..Config::default()
    }
}

impl Desktop {
    pub fn new(options: Options) -> Self {
        let mut desktop = Desktop {
            defaults: Vec::new(),
            layout: Layout::new(layout_config()),
            monitors: Monitors::default(),
            options,
            held: Held::default(),
            swallowed: Vec::new(),
            spawns: Vec::new(),
            asks: Vec::new(),
            pointer: None,
            over: None,
            on_popup: false,
            overview_pressed: Vec::with_capacity(8),
            grabbed: false,
            repeat: Repeat::default(),
            swipes: Default::default(),
            switcher: Switcher::default(),
            shown: Default::default(),
            pin: Default::default(),
            grab: Default::default(),
            picking: Default::default(),
            recording: Default::default(),
            shared: Vec::new(),
            hiding: Default::default(),
            keyed: false,
            sought: false,
            shoved: false,
            blur_drawn: false,
            hovered: None,
            numbers: Vec::new(),
            opened: 0,
            clients: Clients::default(),
            effects: Vec::new(),
            now: Duration::ZERO,
            dirty: false,
            applied: 0,
            changed: false,
            moved: Moved::default(),
            returning: None,
            titled: false,
            quit: false,
            locked: false,
            reopens: true,
            look: Look::default(),
            follows_mouse: true,
            settings_version: 0,
            overlay: None,
            // Off until whoever runs it says: the xic binary turns them on.
            animate: false,
            fades: Fades::default(),
            server_moves: false,
            direct: Default::default(),
            night: Night::default(),
            game: Game::default(),
            clips: Default::default(),
            shell_keys: Default::default(),
            keymap: Default::default(),
            frame_hold: None,
            drawn_at: None,
        };
        desktop.defaults = desktop.default_settings();
        desktop
    }

    pub fn options(&self) -> Options {
        self.options
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn wants_to_quit(&self) -> bool {
        self.quit
    }

    /// Whether the picture needs looking at again.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The same number as before: every window is where it was.
    pub fn applied(&self) -> u64 {
        self.applied
    }

    /// Puts the pointer somewhere, as an unlocked client asked.
    pub fn warp(&mut self, to: Point) {
        let on = self.monitors.at(to).map(monitors::Monitor::number);
        if self.pointer.is_some() && on.is_some() {
            (self.pointer, self.over) = (Some(to), on);
        }
    }

    pub fn overlay_shown(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn show_overlay(&mut self, show: bool) {
        if show != self.overlay_shown() {
            self.overlay = show.then(Overlay::default);
            self.dirty = true;
            self.settings_touched();
        }
    }

    /// What the last frame cost, for the overlay on the next; it asks for none.
    pub fn frame_cost(&mut self, cost: Duration) {
        if let Some(overlay) = &mut self.overlay {
            overlay.cost = cost;
        }
    }

    /// Notes the time, for what happens before the next event.
    pub fn set_time(&mut self, now: Duration) {
        self.now = now;
    }

    /// An event of the backend's own monitor, or of none.
    pub fn handle(&mut self, event: Event, now: Duration) {
        self.handle_on(OWN, event, now);
    }

    /// The same of monitor `number`.
    pub fn handle_on(&mut self, number: u32, event: Event, now: Duration) {
        self.now = now;
        self.hiding.heard(event, now, self.pointer);
        self.returning_heard(event);
        if self.picked(event) {
            return;
        }
        match event {
            Event::Resized(size) => self.resize(number, size),
            Event::Modifiers(mask) => self.held = Held::from_xkb(mask),
            Event::ModifierState {
                depressed,
                latched,
                locked,
                group,
            } => {
                self.order(Order::Modifiers {
                    depressed,
                    latched,
                    locked,
                    group,
                });
                // After it, so that who gets the keyboard hears of no Alt.
                if !Held::from_xkb(depressed | latched).alt {
                    self.by_key(|desktop| desktop.end_switch(true));
                }
            }
            Event::FocusLost => {
                self.end_gesture();
                self.lose_keyboard();
            }
            Event::RepeatInfo { rate, delay } => self.repeat_like_the_host(rate, delay),
            Event::Key {
                code,
                pressed: true,
            } => self.by_key(|desktop| desktop.press(code)),
            Event::Key {
                code,
                pressed: false,
            } => self.release(code),
            Event::Pointer { x, y } => self.pointer_moved(x, y),
            // Leaving one monitor for another is not leaving them all.
            Event::PointerLeft if self.over == Some(number) => self.lose_pointer(),
            Event::PointerLeft => {}
            Event::Button { code, pressed } => {
                if self.card_button(code, pressed)
                    || self.pin_button(code, pressed)
                    || self.overview_button(code, pressed)
                    || self.drag_button(code, pressed)
                {
                    return;
                }
                if pressed {
                    self.pressed_to_focus();
                }
                self.order(Order::Button { code, pressed });
            }
            // The server hears these for itself.
            Event::Relative(_) | Event::At(_) => {}
            Event::Wheel { down } => {
                if self.overview_wheel(down) {
                } else if let Some(to) = self.wheel(down) {
                    self.order(Order::ReleaseHolds);
                    self.switcher.stay();
                    self.apply(Action::WheelWorkspace(to));
                }
            }
            Event::Axis {
                horizontal,
                value,
                v120,
                finger,
            } if !self.pointer.is_some_and(|at| self.zoomed_at(at)) => {
                self.scroll(horizontal, value, v120, finger);
            }
            Event::Axis { .. } => {}
            // The server knows whom fingers scrolled, if anyone.
            Event::AxisStop => self.order(Order::AxisStop),
            Event::Gesture(gesture) => self.gesture(gesture),
            // The next frame of whatever moves, and of what is held.
            Event::Frame => {
                self.held_frame(number);
                self.drag_frame(number);
                self.cards_frame();
                let moving = self.layout.animating() || self.fades.active() || self.server_moves;
                if moving || self.picking.animating() {
                    self.picking.settle(now);
                    self.apply(Action::Tick);
                    self.hold_frame();
                }
            }
            Event::Presented { refresh, .. } => self.measured(number, refresh),
            Event::Composed { .. } | Event::Covered | Event::Discarded { .. } => {}
            Event::Darkened | Event::Dark | Event::Flipped { .. } => {}
            Event::Reading | Event::Drawn => {}
            Event::Closed => self.quit = true,
        }
    }

    /// Whether a fullscreen window is over the top layer of this connector's monitor.
    pub fn covers_top(&self, connector: &str) -> bool {
        let monitor = self.monitors.named(connector);
        monitor.is_some_and(|m| scene::covers_top(&self.layout, m.name()))
    }

    /// The night light, as the settings have it.
    pub fn night(&self) -> &Night {
        &self.night
    }

    /// How much of the layer surfaces of the monitor of this connector its
    /// fullscreen window hides.
    pub fn cover(&self, connector: &str) -> Cover {
        let found = self.monitors.named(connector);
        found.map_or(Cover::Nothing, |m| {
            scene::cover(self.stage(m), |window| {
                self.paint(window, &|_| scene::Own::default())
            })
        })
    }

    /// What monitor `monitor`'s scene is built of now.
    fn stage<'a>(&'a self, monitor: &'a Monitor) -> Stage<'a> {
        Stage {
            layout: &self.layout,
            monitor: monitor.name(),
            origin: monitor.origin(),
            size: monitor.size(),
            sight: None,
            look: self.look_on(monitor),
            fades: &self.fades,
            now: self.now,
            wallpaper: 0,
        }
    }

    fn apply(&mut self, action: Action) {
        // Frames of a motion change nothing anyone is told.
        let action_is_news = !matches!(action, Action::Tick | Action::Drag(_));
        // Taking hold changes nothing to see.
        let seen = !matches!(action, Action::Grab(_));
        let mut effects = std::mem::take(&mut self.effects);
        effects.clear();
        let (deed, held) = (Deed::of(&action), self.clients.settling.keyboard);
        self.applied += 1;
        self.moved.note(&action);
        if matches!(action, Action::Overview(_) | Action::ToggleOverview) {
            self.swipes.drop_overview();
        }
        if let Action::CloseWindow(window) = action {
            self.switcher.closed(window);
            self.pin.closed(window);
        }
        let focus = self.layout.focus();
        let shown = focus.is_some_and(|w| self.glows(w));
        self.layout.apply(action, self.now, &mut effects);
        self.glide_focus(focus, shown);
        let mut closing = None;
        for &effect in &effects {
            match effect {
                Effect::Opened(window) => {
                    self.opened += 1;
                    self.numbers.push((window, self.opened));
                    self.switcher.opened(window);
                    self.fade_in(window);
                }
                Effect::RequestClose(window) if !self.clients.is_client(window) => {
                    closing = Some(window);
                }
                _ => {}
            }
            self.clients.hear(effect);
        }
        self.effects = effects;
        if let Some(focus) = self.layout.focus() {
            self.switcher.used(focus);
        }
        self.clients.acted(deed, held);
        self.dirty |= seen;
        self.changed |= action_is_news;
        self.drag_checked();
        self.follow_titles();
        self.follow_things();
        if self.switcher.active() {
            self.follow_choice();
        }
        self.settle_fades();
        // A demo window closes as soon as it is asked to.
        if let Some(window) = closing {
            self.fade_out(window, None);
            self.numbers.retain(|&(w, _)| w != window);
            self.apply(Action::CloseWindow(window));
        }
    }
}

#[cfg(test)]
mod tests;
