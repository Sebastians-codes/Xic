//! What needs both the server and the desktop besides arranging windows:
//! which surface is under the pointer, and starting programs.

use layout::{Point, Rect, Size};

use super::{EventLoop, Input};
use crate::backend::Event;
use crate::backend::random::Random;
use crate::backend::spawn::Spawner;
use crate::config;
use crate::input::bindings::Spawn;
use crate::log::Level;
use crate::render::scene::Plane;
use crate::server::{Cursor, Hit};

fn within(r: Rect, at: Point) -> bool {
    (r.loc.x..r.right()).contains(&at.x) && (r.loc.y..r.bottom()).contains(&at.y)
}

impl EventLoop {
    /// Whether something over the windows is under a point: a popup, a layer
    /// surface or what a float drew around its window. The desktop takes the
    /// pointer there for over no window.
    pub(super) fn above_windows(&self, point: Point) -> bool {
        let over = || {
            let popup = self.server.hit_layers(Plane::Popups, point);
            popup.or_else(|| self.server.hit_layers(Plane::Overlay, point))
        };
        let top = || {
            let seen = !self.covered_at(point);
            seen.then(|| self.server.hit_layers(Plane::Top, point))?
        };
        let around = || self.float_at(point).is_some_and(|(_, around)| around);
        let locked = self.server.locked();
        !locked && (self.popup_at(point).or_else(over).or_else(top).is_some() || around())
    }

    /// The float taking input at a point, and whether the point is outside
    /// its window: GTK has its resize handles there, on its shadow. A tile
    /// gets no such room, which is its neighbours' and the gaps'. The border
    /// that is ours goes before what lies beneath it, but not before those.
    fn float_at(&self, point: Point) -> Option<(Hit, bool)> {
        if self.desktop.zoomed_at(point) || self.desktop.on_bar(point) {
            return None;
        }
        let floats = self.desktop.client_floats();
        let mut shown = floats.filter(|&(_, _, on)| within(on, point));
        let found = shown.find_map(|(w, rect, _)| {
            let hit = self.server.hit(w, rect, false, point)?;
            Some((hit, !within(rect, point)))
        });
        found.filter(|&(_, around)| around || !self.desktop.on_border(point))
    }

    /// The popup under a point: they lie over every window.
    fn popup_at(&self, point: Point) -> Option<Hit> {
        if self.server.locked() || self.desktop.zoomed_at(point) {
            return None;
        }
        let windows = self.desktop.client_windows();
        let mut hits = windows.filter_map(|(w, rect, _)| self.server.hit(w, rect, true, point));
        hits.next()
    }

    /// Whether a fullscreen window hides the top layer where `point` is.
    fn covered_at(&self, point: Point) -> bool {
        let on = self.desktop.monitor_at(point);
        on.is_some_and(|m| self.desktop.covers_top(m.connector()))
    }

    fn surface_at(&self, point: Point) -> Option<Hit> {
        if self.server.locked() {
            return self.server.lock_hit(point);
        }
        let layer = |plane| self.server.hit_layers(plane, point);
        let window = || {
            if let Some((hit, _)) = self.float_at(point) {
                return Some(hit);
            }
            // The overview draws them elsewhere: none is under the pointer.
            if self.desktop.takes(point) {
                return None;
            }
            let shown = self.desktop.client_windows();
            let mut windows = shown.filter(|&(_, r, on)| within(r, point) && within(on, point));
            windows.find_map(|(w, rect, _)| self.server.hit(w, rect, false, point))
        };
        let over = layer(Plane::Popups)
            .or_else(|| self.popup_at(point))
            .or_else(|| layer(Plane::Overlay));
        // The pinned preview is over all the rest, and no client's.
        if self.desktop.pin_at(point) {
            return over;
        }
        // A fullscreen window and what is behind it hide the rest.
        if self.covered_at(point) {
            return over.or_else(window);
        }
        over.or_else(|| layer(Plane::Top))
            .or_else(window)
            // What lies beneath the windows is faded out of the overview,
            // and covered by a window's bar and border, which are no client's.
            .or_else(|| {
                let beneath = || layer(Plane::Beneath).or_else(|| layer(Plane::Wallpaper));
                (!self.desktop.takes(point)).then(beneath)?
            })
    }

    /// The pointer moved, or left: the desktop and the server hear of it.
    pub(super) fn point(&mut self, event: Event) {
        if let Event::Pointer { x, y } = event {
            let above = self.above_windows(Point { x, y });
            let above = above || self.desktop.pin_at(Point { x, y });
            self.desktop.set_on_popup(above);
        }
        self.desktop.handle(event, self.server.shared.now);
        self.user_moved(event);
    }

    /// Hands the host a client's drag that is off our window. On hardware
    /// there is neither, and the drag is ours wherever it goes.
    fn drag_across_the_edge(&mut self) {
        let size = self.desktop.size();
        if size == Size::default() {
            return;
        }
        let off = |p: Point| !(0..size.w).contains(&p.x) || !(0..size.h).contains(&p.y);
        if self.desktop.pointer().is_some_and(off) {
            self.server.export_drag();
        }
    }

    /// Tells the server what is under the pointer now: it moves, and so do
    /// the surfaces beneath it.
    pub(super) fn follow_pointer(&mut self) {
        let point = self.desktop.pointer();
        if self.desktop.picking() {
            return self.server.pointer_to(None, None);
        }
        // A pointer that drags a window is over no client's surface.
        let drag = self.desktop.drag_cursor();
        let point = point.filter(|_| drag.is_none() && !self.desktop.pin_held());
        let hit = point.and_then(|p| self.surface_at(p));
        let on_pin = point.is_some_and(|p| hit.is_none() && self.desktop.pin_at(p));
        self.desktop.set_on_pin(on_pin);
        self.server.drag_cursor(drag);
        self.server.pointer_to(point.map(|p| (p.x, p.y)), hit);
        let beside = point.filter(|_| hit.is_none());
        let border = beside.and_then(|p| self.desktop.border_cursor(p));
        self.server.border_cursor(border);
    }

    /// Has the keyboard go with the mouse onto a panel one works beside, and
    /// off it.
    fn turn_with_mouse(&mut self) {
        if !self.server.has_panel() || self.server.locked() {
            return;
        }
        let hit = self.desktop.pointer().and_then(|at| self.surface_at(at));
        let follows = self.desktop.mouse_gives_focus();
        self.server.turn_with_mouse(hit, follows);
    }

    /// Tells the server of a motion the user made: only such a one moves the
    /// keyboard, or lets a client take the pointer again after the user took
    /// it back.
    pub(super) fn user_moved(&mut self, event: Event) {
        if matches!(event, Event::Pointer { .. }) {
            self.turn_with_mouse();
        }
        let point = match event {
            Event::Pointer { x, y } => Some(Point { x, y }),
            Event::PointerLeft => None,
            _ => return,
        };
        if self.server.shared.dismissed.is_none() || self.desktop.picking() {
            return;
        }
        let popup = point.and_then(|at| self.popup_at(at)).map(|hit| hit.client);
        let desktop = &self.desktop;
        self.server.user_moved(point, |server, client| {
            // Still on one of its windows where the layout has them, on a
            // popup or on a layer surface; a locked screen is all the
            // locker's.
            point.is_some_and(|at| {
                let mut windows = desktop.client_windows();
                let on_window =
                    windows.any(|(w, r, on)| w.client == client && within(r, at) && within(on, at));
                on_window
                    || server.locked()
                    || popup == Some(client)
                    || server.on_layers_of(client, at)
            })
        });
    }

    /// A pointer motion as a constraint allows it; `None` while locked.
    pub(super) fn restrained(&mut self, event: Event) -> Option<Event> {
        let Event::Pointer { x, y } = event else {
            return Some(event);
        };
        let (x, y) = self.server.restrain((x, y))?;
        Some(Event::Pointer { x, y })
    }

    /// Puts the pointer where a client that unlocked it asked, then on its
    /// surface, and says which constraint and which inhibitors are in force.
    pub(super) fn settle_pointer(&mut self) {
        if let Some((x, y)) = self.server.shared.warp.take() {
            self.desktop.warp(Point { x, y });
        }
        // A key that took the focus elsewhere: the window it reached holds
        // the pointer as ever, though the same key took it back just now.
        // None does without the keyboard, so none takes it early.
        if self.desktop.take_key_focus() {
            self.server.readmit_all();
        }
        // Asked before what the pointer came to has its say: none was in
        // sight, so none is to come into it.
        if self.desktop.take_sought() && matches!(self.cursor(), Cursor::Hidden) {
            self.desktop.keep_unseen();
        }
        self.drag_across_the_edge();
        self.follow_pointer();
        self.server.update_constraint();
        self.server.update_inhibitors();
    }

    /// Takes randomness for activation tokens from the system from now on.
    /// Without it no token is granted, save those a replay brings.
    pub fn use_system_randomness(&mut self) -> std::io::Result<()> {
        self.random = Some(Random::system()?);
        self.restock();
        Ok(())
    }

    /// Each piece taken is an input, so that a recording holds it.
    pub(super) fn restock(&mut self) {
        while self.server.shared.tokens.wants_entropy() {
            let Some(random) = &mut self.random else {
                return;
            };
            match random.bytes() {
                Ok(bytes) => {
                    let input = Input::Entropy(bytes);
                    self.record_input(&input);
                    self.server.shared.tokens.add_entropy(bytes);
                }
                Err(error) => {
                    crate::log!(Level::Warn, "no randomness for tokens: {error}");
                    self.random = None;
                }
            }
        }
    }

    pub(super) fn start_programs(&mut self) {
        self.desktop.take_spawns(&mut self.spawns);
        let mut spawns = std::mem::take(&mut self.spawns);
        for spawn in spawns.drain(..) {
            // Never a second locker beside one that holds the lock; one that
            // lost its connection is ended first.
            if spawn == Spawn::Lock && self.server.shared.lock.holder().is_some() {
                continue;
            }
            // The locker needs what only a program xic starts itself gets.
            // Headless, it is only noted like any other.
            if spawn == Spawn::Lock && matches!(self.spawner, Spawner::Run) {
                self.run_privileged(&config::LOCKER);
                continue;
            }
            // The user asked for it: it may take the focus.
            let shared = &mut self.server.shared;
            let token = shared.tokens.grant(shared.now);
            let token = token.map(|token| ("XDG_ACTIVATION_TOKEN", token));
            self.run_detached(config::command(spawn), token);
        }
        self.spawns = spawns;
    }

    /// Starts a program of the user's in the session's environment, and with
    /// this variable.
    pub(super) fn run_detached(&mut self, argv: &[&str], with: Option<(&str, String)>) {
        // Without a socket of our own it would open on the host.
        let Some(listener) = &self.listener else {
            crate::log!(Level::Warn, "{argv:?}: no socket for it to connect to");
            return;
        };
        let x11 = self.xwayland.display();
        let started = self.spawner.start(argv, |command| {
            listener.child_environment(command);
            command.env_remove("DISPLAY").envs(config::ENVIRONMENT);
            if let Some(display) = x11 {
                command.env("DISPLAY", format!(":{display}"));
            }
            command.env_remove("XDG_ACTIVATION_TOKEN").envs(with);
        });
        match started {
            Ok(Some(shell)) => self.leave("a started program's shell", shell),
            Ok(None) => {}
            Err(error) => crate::log!(Level::Warn, "{argv:?} could not be started: {error}"),
        }
    }
}
