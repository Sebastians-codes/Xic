//! The desktop: the layout and what goes with it, driven by backend events
//! and the passed-in time. Pure: it turns input into layout actions and the
//! layout into a scene. It draws nothing and talks to no one.

mod animate;
mod clients;
pub mod fades;
mod ipc;
mod keys;
mod locked;
mod pointer;
mod repeat;
mod screen;
pub mod settings;

use std::time::Duration;

use layout::{
    Action, Config, Effect, Layout, MonitorId, MonitorInfo, Point, Rect, Size, WindowId,
    WorkspaceDecl,
};

use crate::backend::Event;
use crate::config;
use crate::input::bindings::{self, Command, Held, Spawn};
use crate::render::overlay::Overlay;
use crate::render::scale;
use crate::render::scene::{self, Element, Look, Plane, Scene, Stage};
use crate::server::{Order, WindowRef};
use clients::Clients;
use fades::Fades;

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
    /// In logical pixels, which the layout and the clients speak.
    size: Size,
    /// Where the monitor is among all, in logical pixels.
    origin: Point,
    /// The backend's monitor, in its own pixels.
    window: Size,
    /// Of those to logical ones, in 120ths.
    scale: u32,
    /// Millihertz.
    refresh: i32,
    options: Options,
    held: Held,
    /// Keys a bind took: their release is not for the clients either.
    swallowed: Vec<u32>,
    /// Programs the binds asked to be started.
    spawns: Vec<Spawn>,
    /// Where the pointer is, while it is on the monitor.
    pointer: Option<Point>,
    /// The pointer is on a popup: focus stays with the popup's window.
    on_popup: bool,
    /// Some client holds a popup grab: the focus does not follow the pointer.
    grabbed: bool,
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
    /// The layout may have changed since the shell was told of it.
    changed: bool,
    quit: bool,
    /// The session is locked.
    locked: bool,
    /// What of the monitor is left for the windows; all of it if `None`.
    work: Option<Rect>,
    look: Look,
    /// The window under the pointer takes the focus.
    follows_mouse: bool,
    /// Counts the changes of settings.
    settings_version: u64,
    /// `None` while the debug overlay is off, which then costs nothing.
    overlay: Option<Overlay>,
    /// Windows grow in, shrink out and slide.
    animate: bool,
    fades: Fades,
    /// Clients were told to draw while something moves: the next picture
    /// waits for them until then.
    frame_hold: Option<Duration>,
    /// When clients last waited for a frame to draw.
    drawn_at: Option<Duration>,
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
            origin: Point::default(),
            window: Size::default(),
            scale: scale::ONE,
            refresh: clients::REFRESH,
            options,
            held: Held::default(),
            swallowed: Vec::new(),
            spawns: Vec::new(),
            pointer: None,
            on_popup: false,
            grabbed: false,
            repeat: Repeat::default(),
            hovered: None,
            numbers: Vec::new(),
            opened: 0,
            clients: Clients::default(),
            effects: Vec::new(),
            now: Duration::ZERO,
            dirty: false,
            changed: false,
            quit: false,
            locked: false,
            work: None,
            look: Look::default(),
            follows_mouse: true,
            settings_version: 0,
            overlay: None,
            // Off until whoever runs it says: the xic binary turns them on.
            animate: false,
            fades: Fades::default(),
            frame_hold: None,
            drawn_at: None,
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

    /// The display says a refresh takes this many nanoseconds; 0 if that
    /// varies.
    fn measured(&mut self, nanoseconds: u32) {
        if nanoseconds == 0 {
            return;
        }
        let nanoseconds = u64::from(nanoseconds);
        // To the nearest: 6059138 ns is the panel's 165.040 Hz.
        let millihertz = (1_000_000_000_000 + nanoseconds / 2) / nanoseconds;
        let millihertz = i32::try_from(millihertz).unwrap_or(i32::MAX);
        // Small differences between measurements are no new mode.
        if millihertz.abs_diff(self.refresh).saturating_mul(200) > self.refresh.unsigned_abs() {
            self.refresh = millihertz;
        }
    }

    /// Puts the monitor at `origin` among all. Only the layout knows: all
    /// else, the pointer, the scene and where windows are said to be, stays
    /// in the monitor's own coordinates.
    pub fn set_origin(&mut self, origin: Point) {
        if origin != self.origin {
            self.origin = origin;
            if self.size != Size::default() {
                self.connect();
            }
        }
    }

    /// A rectangle of the layout as it lies on the monitor.
    fn local(&self, rect: Rect) -> Rect {
        let (x, y) = (rect.loc.x - self.origin.x, rect.loc.y - self.origin.y);
        Rect::new(x, y, rect.size.w, rect.size.h)
    }

    /// A point of the monitor as the layout has it.
    fn global(&self, at: Point) -> Point {
        Point {
            x: at.x.saturating_add(self.origin.x),
            y: at.y.saturating_add(self.origin.y),
        }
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
        self.layout.animating() || self.fades.active()
    }

    /// Puts the pointer somewhere, as an unlocked client asked.
    pub fn warp(&mut self, to: Point) {
        self.pointer = self.pointer.map(|_| to);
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
    /// held, or a picture waits for clients.
    pub fn deadline(&self) -> Option<Duration> {
        [self.repeat.due(), self.frame_hold]
            .into_iter()
            .flatten()
            .min()
    }

    /// Does what is due by now.
    pub fn timeout(&mut self) {
        if self.frame_hold.is_some_and(|until| until <= self.now) {
            (self.frame_hold, self.dirty) = (None, true);
        }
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
            Event::ModifierState {
                depressed,
                latched,
                locked,
                group,
            } => self.order(Order::Modifiers {
                depressed,
                latched,
                locked,
                group,
            }),
            Event::FocusLost => self.lose_keyboard(),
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
            Event::PointerLeft => {
                self.pointer = None;
                self.hovered = None;
            }
            Event::Button { code, pressed } => {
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
                    self.apply(Action::WheelWorkspace(to));
                }
            }
            Event::Axis { horizontal, value } => self.scroll(horizontal, value),
            // The next frame of whatever moves.
            Event::Frame if self.animating() => {
                self.apply(Action::Tick);
                self.hold_frame();
            }
            Event::Frame => {}
            Event::Presented { refresh, .. } => self.measured(refresh),
            Event::Composed { .. } | Event::Covered | Event::Discarded { .. } => {}
            Event::Reading | Event::Drawn => {}
            Event::Closed => self.quit = true,
        }
    }

    /// Tells the layout of the monitor as it is now.
    fn connect(&mut self) {
        let at = |r: Rect| {
            let corner = self.global(r.loc);
            Rect::new(corner.x, corner.y, r.size.w, r.size.h)
        };
        let whole = Rect::new(0, 0, self.size.w, self.size.h);
        let info = MonitorInfo {
            id: self.monitor.clone(),
            connector: "nested".to_owned(),
            rect: at(whole),
            work: at(self.work.unwrap_or(whole)),
        };
        self.apply(Action::ConnectMonitor(info));
    }

    /// The windows tile within `work` from now on.
    pub fn set_work_area(&mut self, work: Rect) {
        let rect = Rect::new(0, 0, self.size.w, self.size.h);
        if self.size != Size::default() && self.work.unwrap_or(rect) != work {
            self.work = Some(work);
            self.connect();
        }
    }

    /// Whether a fullscreen window is over the top layer.
    pub fn covers_top(&self) -> bool {
        scene::covers_top(&self.layout)
    }

    fn apply(&mut self, action: Action) {
        // Frames of a motion change nothing anyone is told.
        let action_is_news = action != Action::Tick;
        let mut effects = std::mem::take(&mut self.effects);
        effects.clear();
        self.layout.apply(action, self.now, &mut effects);
        let mut closing = None;
        for &effect in &effects {
            match effect {
                Effect::Opened(window) => {
                    self.opened += 1;
                    self.numbers.push((window, self.opened));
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
        self.dirty = true;
        self.changed |= action_is_news;
        self.settle_fades();
        // A demo window closes as soon as it is asked to.
        if let Some(window) = closing {
            self.fade_out(window, None);
            self.numbers.retain(|&(w, _)| w != window);
            self.apply(Action::CloseWindow(window));
        }
    }

    /// Writes the current picture into `scene` and counts it as seen.
    /// `contents` appends what a client's window, or the popups on it, show.
    pub fn compose(
        &mut self,
        scene: &mut Scene,
        contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) {
        self.compose_with(scene, contents, |_, _| {}, |_| false, |_, _, _| {});
    }

    /// The same with `layers` appending what lies on each plane, `opaque`
    /// naming the windows that are never seen through, and `kept` appending
    /// what a closed client window last showed.
    pub fn compose_with(
        &mut self,
        scene: &mut Scene,
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        layers: impl FnMut(Plane, &mut Vec<Element>),
        opaque: impl Fn(WindowRef) -> bool,
        kept: impl FnMut(WindowRef, Rect, &mut Vec<Element>),
    ) {
        let clients = &self.clients;
        let stage = Stage {
            layout: &self.layout,
            monitor: &self.monitor,
            origin: self.origin,
            size: self.size,
            look: &self.look,
            fades: &self.fades,
            now: self.now,
        };
        let sources = scene::Sources {
            paint: |window| self.paint(window, &opaque),
            contents: |window, rect, popups, out: &mut Vec<Element>| {
                if let Some(client) = clients.of(window) {
                    contents(client, rect, popups, out);
                }
            },
            layers,
            kept,
            opaque: &opaque,
        };
        scene::build(scene, stage, sources);
        self.frame_hold = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.decorate(scene);
        }
        scale::scene(scene, self.window, self.scale);
        self.dirty = false;
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests;
