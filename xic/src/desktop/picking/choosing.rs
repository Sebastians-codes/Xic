//! The panel that asks what to record or to share: pictures of the monitors and windows
//! as they are, drawn over the desktop. What is written on it is the shell's.

use layout::{Point, Rect, WindowId, Zoom};

use super::choice::{Answer, Choice, Offered, Thing};
use super::{Desktop, Order, Purpose, Shared, Shot};
use crate::backend::Event;
use crate::desktop::recording::Recorded;
use crate::desktop::switching::shown::{PANEL_RADIUS, edge, panel};
use crate::render::blur::grown;
use crate::render::scale;
use crate::render::scene::{self, Content, Element, Look, Plane, Scene};
use crate::server::{ChoiceInfo, Label, WindowRef};

/// How much darker the desktop is around the panel.
const DIM: f32 = 0.45;
const RADIUS: i32 = 10;
/// How strong the line around the panel is, which dark windows would hide.
const OUTLINE: f32 = 0.14;
/// The ring around the tile that stands out, and its distance.
const RING: i32 = 3;
const APART: i32 = 3;
/// The picture of an area: its ground, and how far in its corners are.
const AREA: (u32, f32) = (0xff_ffff, 0.07);
const INSET: i32 = 5;
/// The picture of sound: how high each bar is, of a hundred.
const WAVE: [i32; 9] = [12, 26, 48, 30, 60, 38, 52, 22, 12];
/// The strip that says how an area is drawn, and how far up it is.
const HINT: (i32, i32) = (44, 56);
const LEFT_BUTTON: u32 = 0x110;

impl Desktop {
    fn choice(&self) -> Option<&Choice<WindowId>> {
        self.picking.open.as_ref()?.choice.as_ref()
    }

    /// Whether the user is asked what to record or to share.
    pub fn choosing(&self) -> bool {
        self.choice().is_some()
    }

    pub fn choosing_on(&self, number: u32) -> bool {
        self.choice().is_some_and(|c| c.monitor == number)
    }

    /// The tiles, with the windows used last first; none for what is picked
    /// without a panel.
    pub(super) fn new_choice(&self, purpose: &Purpose) -> Option<Choice<WindowId>> {
        let (screens, others, windows) = match purpose {
            Purpose::Shot => return None,
            Purpose::Record => (true, true, true),
            Purpose::Share(wanted) => (wanted.screens, false, wanted.windows),
        };
        let on = self.focused_monitor()?;
        let monitors = self.monitors().filter(|_| screens);
        let recent = self.switcher.recent().iter().copied();
        let shown = recent.filter(|&w| windows && self.monitor_of(w).is_some());
        let offered = Offered {
            monitors: monitors.map(|m| m.number()).collect(),
            area: others,
            sound: others,
            windows: shown.collect(),
        };
        let mut choice = Choice::new(on.number(), on.size(), &offered);
        if matches!(purpose, Purpose::Share(_)) {
            choice.unmark();
        }
        Some(choice)
    }

    /// The windows there are to choose among.
    pub(in crate::desktop) fn choice_windows(&self) -> impl Iterator<Item = WindowId> {
        let tiles = self.choice().into_iter().flat_map(|c| &c.tiles);
        tiles.filter_map(|t| match t.thing {
            Thing::Window(window) => Some(window),
            _ => None,
        })
    }

    /// Lays the panel out again if windows came or went.
    pub(in crate::desktop) fn follow_things(&mut self) {
        let Some(old) = self.choice() else {
            return;
        };
        let new = self.picking.purpose().and_then(|p| self.new_choice(p));
        let Some(mut new) = new.filter(|new| !new.same_things(old)) else {
            return;
        };
        new.mark_as(old);
        if let Some(open) = &mut self.picking.open {
            open.choice = Some(new);
        }
        self.peek_at_cards();
        (self.dirty, self.changed) = (true, true);
    }

    /// An event while something is chosen; `None` if nothing is.
    pub(super) fn choose(&mut self, event: Event) -> Option<bool> {
        let origin = self.monitor(self.choice()?.monitor)?.origin();
        if let Event::Pointer { x, y } = event {
            self.pointer = Some(Point { x, y });
            self.over = self.monitors.at(Point { x, y }).map(|m| m.number());
        }
        let at = self.pointer.map(|p| Point {
            x: p.x - origin.x,
            y: p.y - origin.y,
        });
        let choice = self.picking.open.as_mut()?.choice.as_mut()?;
        let answer = match event {
            Event::Key {
                code,
                pressed: true,
            } => choice.key(code),
            Event::Pointer { .. } => choice.moved(at?),
            Event::Button { code, pressed } => choice.button(code == LEFT_BUTTON, at, pressed),
            _ => return None,
        };
        match event {
            Event::Key { code, .. } if !self.kept_from_all(code) => return Some(false),
            // One held since before goes up for whoever still has it.
            Event::Button {
                code,
                pressed: false,
            } => self.order(Order::Button {
                code,
                pressed: false,
            }),
            _ => {}
        }
        self.chosen(answer);
        Some(true)
    }

    fn chosen(&mut self, answer: Answer<WindowId>) {
        match answer {
            Answer::Stay => {}
            Answer::Changed => self.dirty = true,
            Answer::Leave => self.cancel_picking(),
            Answer::Take(thing) if self.share_asked().is_some() => {
                if let Some(open) = &mut self.picking.open {
                    open.shared = match thing {
                        Thing::Monitor(number) => Some(Shared::Monitor(number)),
                        Thing::Window(window) => Some(Shared::Window(window)),
                        Thing::Area | Thing::Sound => None,
                    };
                }
                self.cancel_picking();
            }
            Answer::Take(Thing::Area) => {
                if let Some(open) = &mut self.picking.open {
                    open.choice = None;
                }
                self.peek_at_cards();
                self.picking.dimming = self.animate.then_some(self.now);
                self.picking.shots.push(Shot::Freeze);
                (self.dirty, self.changed) = (true, true);
            }
            Answer::Take(Thing::Sound) => {
                self.cancel_picking();
                self.record_sound();
            }
            Answer::Take(Thing::Monitor(number)) => {
                self.cancel_picking();
                self.record(Recorded::Monitor(number));
            }
            Answer::Take(Thing::Window(window)) => {
                self.cancel_picking();
                self.apply(layout::Action::Activate(window));
                self.record(Recorded::Window(window));
            }
        }
    }

    /// Writes for the shell what is to be written where.
    pub(in crate::desktop) fn write_choice(&self, into: &mut ChoiceInfo) {
        into.output.clear();
        into.labels.clear();
        let open = self.picking.open.as_ref();
        let Some(open) = open.filter(|open| open.purpose != Purpose::Shot) else {
            return;
        };
        let mut say = |label, at| into.labels.push((label, at));
        let Some(choice) = &open.choice else {
            // An area is being drawn, on whichever monitor.
            if let Some(monitor) = self.focused_monitor() {
                let size = monitor.size();
                let at = Rect::new(0, size.h - HINT.0 - HINT.1, size.w, HINT.0);
                say(Label::Hint, at);
                into.output.push_str(monitor.connector());
            }
            return;
        };
        let Some(monitor) = self.monitor(choice.monitor) else {
            return;
        };
        let question = match &open.purpose {
            Purpose::Share(wanted) => Label::Share(wanted.app.clone()),
            _ => Label::Question,
        };
        say(question, choice.question);
        let headings = [
            (Label::Screens, choice.headings.0),
            (Label::Windows, choice.headings.1),
        ];
        for (label, at) in headings {
            if let Some(at) = at {
                say(label, at);
            }
        }
        for tile in &choice.tiles {
            let label = match tile.thing {
                Thing::Monitor(number) => {
                    let connector = self.monitor(number).map(|m| m.connector());
                    Label::Screen(connector.unwrap_or_default().to_owned())
                }
                Thing::Area => Label::Area,
                Thing::Sound => Label::Sound,
                Thing::Window(window) => Label::Window(self.number_of(window)),
            };
            say(label, tile.title);
        }
        into.output.push_str(monitor.connector());
    }

    /// Appends the panel to the finished picture of its monitor. `screens`
    /// are those of the monitors, by number, in their own pixels.
    pub fn draw_choice(
        &self,
        scene: &mut Scene,
        screens: &[(u32, Scene)],
        mut contents: impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        layers: impl FnOnce(&mut Vec<Element>),
    ) {
        let Some((choice, monitor)) = self
            .choice()
            .and_then(|c| Some((c, self.monitor(c.monitor)?)))
        else {
            return;
        };
        let out = &mut scene.elements;
        let from = out.len();
        let size = monitor.size();
        let mut dim = Element::new(Content::Fill, Rect::new(0, 0, size.w, size.h), 0);
        dim.opacity = DIM;
        out.push(dim);
        let look = self.look_on(monitor);
        let mut blur = look.blur;
        blur.on &= self.blur_drawn;
        panel(out, choice.panel, blur);
        let mut outline = Element::new(Content::Border(1), choice.panel, AREA.0);
        (outline.opacity, outline.corner_radius) = (OUTLINE, PANEL_RADIUS);
        out.push(outline);
        for tile in &choice.tiles {
            let ground = tile.picture;
            let mut behind = Element::new(Content::Fill, ground, AREA.0);
            (behind.opacity, behind.corner_radius) = (AREA.1, RADIUS);
            out.push(behind);
            match tile.thing {
                Thing::Window(window) => {
                    self.draw_small(window, ground.size, ground, out, &mut contents);
                }
                Thing::Area => area(ground, &look, out),
                Thing::Sound => sound(ground, &look, out),
                Thing::Monitor(_) => {}
            }
        }
        if let Some(tile) = choice.marked() {
            let around = grown(tile.picture, RING + APART);
            let radius = RADIUS + RING + APART;
            out.push(scene::ring(&look, around, radius, RING));
        }
        let titles = out.len();
        layers(out);
        scene::shift(&mut out[titles..], monitor.origin());
        scale::elements(&mut out[from..], monitor.scale());
        for tile in &choice.tiles {
            let Thing::Monitor(number) = tile.thing else {
                continue;
            };
            let mut place = [edge(tile.picture)];
            scale::elements(&mut place, monitor.scale());
            if let Some((_, screen)) = screens.iter().find(|s| s.0 == number) {
                small(screen, place[0].rect, place[0].corner_radius, out);
            }
            out.extend(place);
        }
        let strength = self.dimmed();
        out[from..].iter_mut().for_each(|e| e.opacity *= strength);
    }

    /// Appends the strip under what the shell says of drawing an area.
    pub(super) fn compose_hint(
        &self,
        number: u32,
        scene: &mut Scene,
        layers: impl FnOnce(Plane, &mut Vec<Element>),
    ) {
        let record = self.picking.purpose() == Some(&Purpose::Record);
        let on = self.focused_monitor().filter(|m| m.number() == number);
        let Some(monitor) = on.filter(|_| record) else {
            return;
        };
        let from = scene.elements.len();
        layers(Plane::Titles, &mut scene.elements);
        let added = &mut scene.elements[from..];
        scene::shift(added, monitor.origin());
        scale::elements(added, monitor.scale());
        added.iter_mut().for_each(|e| e.opacity *= self.dimmed());
    }
}

/// Appends all of `screen` drawn small at `into`.
fn small(screen: &Scene, into: Rect, radius: i32, out: &mut Vec<Element>) {
    let whole = Rect::new(0, 0, screen.size.w, screen.size.h);
    let zoom = Zoom::fit(whole, into);
    let picture = zoom.rect(whole);
    let from = out.len();
    out.extend_from_slice(&screen.elements);
    scene::zoomed(out, from, zoom);
    for element in &mut out[from..] {
        let round = element.rect == picture && element.clip.is_none();
        let clip = element.clip.unwrap_or(picture);
        element.clip = Some(scene::intersection(clip, picture));
        if round {
            element.corner_radius = radius;
        }
    }
}

/// Appends a wave: bars about the middle of `tile`.
fn sound(tile: Rect, look: &Look, out: &mut Vec<Element>) {
    let wide = (tile.size.w / 48).max(1) * 2;
    let count = WAVE.len() as i32;
    let x = tile.loc.x + (tile.size.w - (2 * count - 1) * wide) / 2;
    for (nth, part) in (0..).zip(WAVE) {
        let high = (tile.size.h * part / 100).max(wide);
        let y = tile.loc.y + (tile.size.h - high) / 2;
        let bar = Rect::new(x + nth * 2 * wide, y, wide, high);
        // Its frame is all of it.
        out.push(scene::ring(look, bar, wide / 2, wide / 2));
    }
}

/// Appends the corners of an area being drawn.
fn area(tile: Rect, look: &Look, out: &mut Vec<Element>) {
    let (w, h) = (tile.size.w, tile.size.h);
    let at = Rect::new(
        tile.loc.x + w / INSET,
        tile.loc.y + h / INSET,
        w - 2 * (w / INSET),
        h - 2 * (h / INSET),
    );
    let mut fill = Element::new(Content::Fill, at, AREA.0);
    fill.opacity = AREA.1;
    out.push(fill);
    out.push(scene::ring(look, at, 0, 2));
}
