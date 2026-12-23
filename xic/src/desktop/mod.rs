//! The desktop: the layout and what goes with it, driven by backend events
//! and the passed-in time. Pure: it turns input into layout actions and the
//! layout into a scene. It draws nothing and talks to no one.

mod animate;
mod clients;
mod direct;
mod drag;
pub mod fades;
mod gestures;
pub mod grab;
mod ipc;
mod keys;
mod locked;
mod monitors;
mod pointer;
mod repeat;
mod ruled;
pub mod settings;
mod settling;
mod switcher;
mod switching;

use std::time::Duration;

use layout::{Action, Config, Effect, Layout, MonitorId, Point, Rect, WindowId, WorkspaceDecl};

use crate::backend::Event;
use crate::config;
use crate::input::bindings::{self, Held, Spawn};
use crate::night::Night;
use crate::render::overlay::Overlay;
use crate::render::scale;
use crate::render::scene::{self, Cover, Element, Look, Plane, Scene, Stage};
use crate::server::{Order, WindowRef};
use clients::{Clients, Deed};
use fades::Fades;
use monitors::Monitors;
pub use monitors::{Monitor, OWN, Plug};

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
    /// Some client holds a popup grab: the focus does not follow the pointer.
    grabbed: bool,
    repeat: Repeat,
    swipes: gestures::Swipes,
    switcher: Switcher<WindowId>,
    shown: switching::shown::Shown,
    grab: grab::Grab,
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
    quit: bool,
    /// The session is locked.
    locked: bool,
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
    /// What may be shown straight from a client's buffer.
    direct: direct::Direct,
    night: Night,
    /// Clients were told to draw while something moves: the next picture
    /// waits for them until then.
    frame_hold: Option<Duration>,
    /// When clients last waited for a frame to draw.
    drawn_at: Option<Duration>,
}

fn layout_config() -> Config {
    let declare = |&(name, home): &(&str, config::Home)| {
        let (make, model, serial) = home;
        WorkspaceDecl {
            name: name.to_owned(),
            monitor: Some(MonitorId::new(make, model, serial)),
        }
    };
    let (make, model, serial) = config::PRIMARY;
    Config {
        workspaces: config::WORKSPACES.iter().map(declare).collect(),
        primary: Some(MonitorId::new(make, model, serial)),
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
            grabbed: false,
            repeat: Repeat::default(),
            swipes: Default::default(),
            switcher: Switcher::default(),
            shown: Default::default(),
            grab: Default::default(),
            hovered: None,
            numbers: Vec::new(),
            opened: 0,
            clients: Clients::default(),
            effects: Vec::new(),
            now: Duration::ZERO,
            dirty: false,
            applied: 0,
            changed: false,
            quit: false,
            locked: false,
            look: Look::default(),
            follows_mouse: true,
            settings_version: 0,
            overlay: None,
            // Off until whoever runs it says: the xic binary turns them on.
            animate: false,
            fades: Fades::default(),
            direct: Default::default(),
            night: Night::default(),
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

    /// Whether something is moving, so that frames are needed without input.
    pub fn animating(&self) -> bool {
        let fading = self.fades.active() || self.shown.coming();
        self.layout.animating() || fading || self.grab.wants_frame()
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

    /// When something is due without any event: only while a repeating key is
    /// held, a picture waits for clients, a new window is to be taken in, the
    /// strip is to scroll under a carried one, or Alt+Tab's cards are to come.
    pub fn deadline(&self) -> Option<Duration> {
        let settled = self.clients.settling.due();
        let ours = [self.repeat.due(), self.frame_hold, self.shown.due()];
        let others = [settled, self.grab.due()];
        ours.into_iter().chain(others).flatten().min()
    }

    /// Does what is due by now.
    pub fn timeout(&mut self) {
        self.take_in_settled();
        self.drag_due();
        self.cards_due();
        if self.frame_hold.is_some_and(|until| until <= self.now) {
            (self.frame_hold, self.dirty) = (None, true);
        }
        let Some(code) = self.repeat.fire(self.now) else {
            return;
        };
        match self.bound(code) {
            Some(command) if self.repeat.is_of(&command) => self.run(command),
            // The modifiers changed under the key: it means something else.
            _ => self.repeat.stop(),
        }
    }

    /// An event of the backend's own monitor, or of none.
    pub fn handle(&mut self, event: Event, now: Duration) {
        self.handle_on(OWN, event, now);
    }

    /// The same of monitor `number`.
    pub fn handle_on(&mut self, number: u32, event: Event, now: Duration) {
        self.now = now;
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
                    self.end_switch(true);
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
            } => self.press(code),
            Event::Key {
                code,
                pressed: false,
            } => self.release(code),
            Event::Pointer { x, y } => self.pointer_moved(x, y),
            // Leaving one monitor for another is not leaving them all.
            Event::PointerLeft if self.over == Some(number) => self.lose_pointer(),
            Event::PointerLeft => {}
            Event::Button { code, pressed } => {
                if self.card_button(code, pressed) || self.drag_button(code, pressed) {
                    return;
                }
                if pressed {
                    self.pressed_to_focus();
                }
                self.order(Order::Button { code, pressed });
            }
            // The server hears this for itself.
            Event::Relative(_) => {}
            Event::Wheel { down } => {
                if let Some(to) = self.wheel(down) {
                    self.order(Order::ReleaseHolds);
                    self.switcher.stay();
                    self.apply(Action::WheelWorkspace(to));
                }
            }
            Event::Axis {
                horizontal,
                value,
                v120,
            } => self.scroll(horizontal, value, v120),
            Event::Gesture(gesture) => self.gesture(gesture),
            // The next frame of whatever moves, and of what is held.
            Event::Frame => {
                self.held_frame(number);
                self.drag_frame(number);
                self.cards_frame();
                if self.layout.animating() || self.fades.active() {
                    self.apply(Action::Tick);
                    self.hold_frame();
                }
            }
            Event::Presented { refresh, .. } => self.measured(number, refresh),
            Event::Composed { .. } | Event::Covered | Event::Discarded { .. } => {}
            Event::Darkened => {}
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
            scene::cover(self.stage(m), |window| self.paint(window, &|_| None))
        })
    }

    /// What monitor `monitor`'s scene is built of now.
    fn stage<'a>(&'a self, monitor: &'a Monitor) -> Stage<'a> {
        Stage {
            layout: &self.layout,
            monitor: monitor.name(),
            origin: monitor.origin(),
            size: monitor.size(),
            look: self.fades.tinted(self.look, self.now),
            fades: &self.fades,
            now: self.now,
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
        if let Action::CloseWindow(window) = action {
            self.switcher.closed(window);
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

    /// Writes the current picture of monitor `number` into `scene` and counts
    /// it as seen. `contents` appends what a client's window, or the popups on
    /// it, show, at a place among the monitors.
    pub fn compose(
        &mut self,
        scene: &mut Scene,
        contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) {
        self.compose_with(OWN, scene, contents, |_, _| {}, |_| None, |_, _, _| {});
    }

    /// The same with `layers` appending what lies on each plane, among the
    /// monitors too, `opacity` giving the windows that have their own strength,
    /// and `kept` appending what a closed client window last showed. A monitor
    /// that is not there has an empty scene.
    pub fn compose_with(
        &mut self,
        number: u32,
        scene: &mut Scene,
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        mut layers: impl FnMut(Plane, &mut Vec<Element>),
        opacity: impl Fn(WindowRef) -> Option<f32>,
        kept: impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    ) {
        let clients = &self.clients;
        let Some(monitor) = self.monitors.get(number) else {
            scene.size = Default::default();
            scene.elements.clear();
            scene.fullscreen = false;
            return;
        };
        let stage = self.stage(monitor);
        let sources = scene::Sources {
            paint: |window| self.paint(window, &opacity),
            contents: |window, rect, popups, out: &mut Vec<Element>| {
                if let Some(client) = clients.of(window) {
                    contents(client, rect, popups, out);
                }
            },
            layers: &mut layers,
            kept,
            opacity: &opacity,
        };
        scene::build(scene, stage, sources);
        self.draw_cards(number, scene, &mut contents, &mut layers);
        self.frame_hold = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        scale::scene(scene, monitor.window(), monitor.scale());
        self.dirty = false;
        self.held_drawn(number);
    }

    /// Runs `compose` for a picture no monitor is shown, which therefore
    /// shows nothing of what changed.
    pub fn aside(&mut self, compose: impl FnOnce(&mut Self)) {
        let kept = (self.dirty, self.frame_hold, self.swipes.drawn);
        compose(self);
        (self.dirty, self.frame_hold, self.swipes.drawn) = kept;
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests;
