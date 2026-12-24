//! A screenshot being picked: every key and the pointer are the picker's, and
//! no client sees either. What it wants of the pictures it says as
//! [`Shot`]s, which whoever takes and keeps them does in turn.

mod choice;
mod choosing;

use std::time::Duration;

use layout::{Point, Rect, Size, WindowId};

use self::choice::Choice;
use super::Desktop;
use super::picker::{Answer, Marked, Picker, Taken, Target};
use super::recording::Recorded;
use crate::backend::Event;
use crate::input::bindings;
use crate::render::scale::{self, physical};
use crate::render::scene::picking::{self as look, Bright, Digits, Frozen};
use crate::render::scene::{self, Element, Plane, Scene};
use crate::server::{Order, WindowRef};

/// How long the picture takes to dim, and a flash to go.
const DIMMING: Duration = Duration::from_millis(120);
const FLASH: Duration = Duration::from_millis(220);
/// How much of the picture a flash hides at first.
const BRIGHTEST: f32 = 0.4;

/// What is to be done about the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// Freeze every monitor and window: the picker opened.
    Freeze,
    /// This is the screenshot.
    Take(Taken),
    /// Nothing is wanted any more.
    Drop,
}

struct Open {
    picker: Picker,
    /// What is picked is to be recorded, not saved as a picture.
    record: bool,
    /// Asked first what kind of thing that is.
    choice: Option<Choice<WindowId>>,
    /// What the picker's windows are, by its numbers.
    windows: Vec<WindowId>,
    /// The monitors were these.
    version: u64,
}

#[derive(Default)]
pub(super) struct Picking {
    open: Option<Open>,
    shots: Vec<Shot>,
    /// The modifiers as last told, for when clients hear of them again.
    modifiers: [u32; 4],
    /// Since when the picture dims, and which monitor flashes since when.
    dimming: Option<Duration>,
    flash: Option<(u32, Duration)>,
}

/// How far a motion begun at `since` is, 0 to 1.
fn along(since: Duration, whole: Duration, now: Duration) -> f32 {
    (now.saturating_sub(since).as_secs_f32() / whole.as_secs_f32()).min(1.0)
}

/// A place among the monitors on the pixels of one: by its edges, as the
/// scenes are scaled.
pub fn on_monitor(r: Rect, origin: Point, scale: u32) -> Rect {
    let x = physical(r.loc.x - origin.x, scale);
    let y = physical(r.loc.y - origin.y, scale);
    let right = physical(r.right() - origin.x, scale);
    let bottom = physical(r.bottom() - origin.y, scale);
    Rect::new(x, y, right - x, bottom - y)
}

impl Picking {
    pub(super) fn animating(&self) -> bool {
        self.dimming.is_some() || self.flash.is_some()
    }

    /// Ends what is over by now.
    pub(super) fn settle(&mut self, now: Duration) {
        let over = |since: Duration, whole| now.saturating_sub(since) >= whole;
        self.dimming = self.dimming.filter(|&since| !over(since, DIMMING));
        self.flash = self.flash.filter(|&(_, since)| !over(since, FLASH));
    }
}

impl Desktop {
    /// Whether the user is picking a screenshot.
    pub fn picking(&self) -> bool {
        self.picking.open.is_some()
    }

    /// What stands out while picking.
    pub fn marked(&self) -> Option<Marked> {
        self.picking.open.as_ref()?.picker.marked()
    }

    /// The windows as the picker opened on them.
    pub fn targets(&self) -> &[Target] {
        let open = self.picking.open.as_ref();
        open.map_or(&[], |open| open.picker.windows())
    }

    /// The window the picker calls `number`.
    pub fn target(&self, number: u32) -> Option<WindowId> {
        let open = self.picking.open.as_ref()?;
        open.windows.get(number as usize).copied()
    }

    fn dimmed(&self) -> f32 {
        let since = self.picking.dimming;
        since.map_or(1.0, |since| along(since, DIMMING, self.now))
    }

    /// How much of the flash over monitor `number` is left, if any.
    fn flash(&self, number: u32) -> Option<f32> {
        let (_, since) = self.picking.flash.filter(|&(on, _)| on == number)?;
        Some((1.0 - along(since, FLASH, self.now)).powi(2)).filter(|&left| left > 0.0)
    }

    /// The corners of a window: a fullscreen one has none.
    fn corners(&self, window: WindowId) -> (i32, bool) {
        let placement = self.layout.placement(window);
        match placement.is_some_and(|p| p.fullscreen) {
            true => (0, true),
            false => (self.look.corner_radius, false),
        }
    }

    /// Writes what monitor `number` shows while picking from its picture
    /// `frozen` into `scene`, and counts it as seen; `own` has the windows'
    /// own pictures, by the picker's numbers.
    pub fn compose_picking(
        &mut self,
        number: u32,
        scene: &mut Scene,
        frozen: &Frozen,
        digits: Option<&Digits>,
        own: impl Fn(u32) -> Option<Frozen>,
        layers: impl FnOnce(Plane, &mut Vec<Element>),
    ) {
        let Some(monitor) = self.monitors.get(number) else {
            return;
        };
        let (scale, origin) = (monitor.scale(), monitor.origin());
        let on = |r: Rect| on_monitor(r, origin, scale);
        let bright = match self.marked() {
            Some(Marked::Region { monitor, rect }) if monitor == number => Some(Bright {
                rect: on(rect),
                corner_radius: 0,
                own: None,
                told: true,
            }),
            Some(Marked::Window(target)) if target.monitor == number => {
                let window = self.target(target.window);
                let radius = window.map_or(0, |w| self.corners(w).0);
                let (mut rect, own) = (on(target.rect), own(target.window));
                // Pixel for pixel, whichever way its size was rounded.
                rect.size = own.map_or(rect.size, |own| own.size);
                Some(Bright {
                    rect,
                    corner_radius: physical(radius, scale),
                    own: own.map(|own| own.shown),
                    told: false,
                })
            }
            _ => None,
        };
        let style = look::Style {
            dimmed: self.dimmed(),
            look: &self.look,
            scale,
        };
        look::build(scene, frozen, digits, bright, &style);
        self.compose_hint(number, scene, layers);
        self.frame_hold = None;
        self.dirty = false;
    }

    /// Writes `window` alone into `scene`, in its monitor's pixels, or as
    /// large as fits in the middle of `within` but never larger than those;
    /// `contents` appends what a client's shows, all of it at full strength.
    /// Whether it is there still.
    pub fn compose_alone(
        &self,
        window: WindowId,
        within: Option<Size>,
        scene: &mut Scene,
        contents: impl FnOnce(WindowRef, Rect, &mut Vec<Element>),
    ) -> bool {
        let Some(placement) = self.layout.placement(window) else {
            return false;
        };
        let on = self.layout.monitor_info(placement.monitor);
        let Some(monitor) = on.and_then(|on| self.monitors.named(&on.connector)) else {
            return false;
        };
        let painted = self.paint(window, &|_| Some(1.0));
        let (radius, fullscreen) = self.corners(window);
        // In a video there is nothing for them to be round against.
        let how = (if within.is_some() { 0 } else { radius }, fullscreen);
        scene::alone(scene, placement.rect, painted, how, |out| {
            if let Some(client) = self.clients.of(window) {
                contents(client, placement.rect, out);
            }
        });
        let logical = placement.rect.size;
        let most = |to: i32, of: i32| (i64::from(to) * 120 / i64::from(of.max(1))) as u32;
        let fits = |w: Size| most(w.w, logical.w).min(most(w.h, logical.h)).max(1);
        // Half a pixel that rounding or an even side took is no reason to
        // draw it smaller.
        let near = |w: Size| {
            let whole = |to: i32, of: i32| to + 2 > physical(of, monitor.scale());
            whole(w.w, logical.w) && whole(w.h, logical.h)
        };
        let small = within.filter(|&w| !near(w));
        let factor = small.map_or(monitor.scale(), |w| fits(w).min(monitor.scale()));
        let size = Size {
            w: physical(logical.w, factor),
            h: physical(logical.h, factor),
        };
        scale::scene(scene, size, factor);
        if let Some(within) = within {
            let to = Point {
                x: ((size.w - within.w) / 2).min(0),
                y: ((size.h - within.h) / 2).min(0),
            };
            scene::shift(&mut scene.elements, to);
            scene.size = within;
        }
        true
    }

    /// Puts what is left of the flash over monitor `number`, if any, on top.
    pub fn compose_flash(&self, number: u32, scene: &mut Scene) {
        if let Some(left) = self.flash(number) {
            let whole = Rect::new(0, 0, scene.size.w, scene.size.h);
            let mut light = Element::new(scene::Content::Fill, whole, 0x00ff_ffff);
            light.opacity = left * BRIGHTEST;
            scene.elements.push(light);
        }
    }

    /// What is to be done about the pictures since the last call, moved to
    /// `into`.
    pub fn take_shots(&mut self, into: &mut Vec<Shot>) {
        into.append(&mut self.picking.shots);
    }

    /// The windows in sight and the picker's targets for them, those on top
    /// first.
    fn pickable(&self) -> (Vec<WindowId>, Vec<Target>) {
        let (mut windows, mut targets) = (Vec::new(), Vec::new());
        for monitor in self.monitors() {
            // Drawn small in the overview, none is where the layout has it.
            if self.layout.overview_progress(monitor.name()).is_some() {
                continue;
            }
            let shown = self.layout.shown_on(monitor.name());
            let workspace = shown.and_then(|on| Some((on, self.layout.workspace(on)?)));
            let Some((on, workspace)) = workspace else {
                continue;
            };
            let floats = workspace.floating().iter().rev();
            let floats = floats.filter(|&&w| !self.layout.float_hidden(on, w));
            let tiled = || workspace.columns().iter().flat_map(|c| c.windows());
            let fullscreen = |w: WindowId| self.layout.placement(w).is_some_and(|p| p.fullscreen);
            // A fullscreen window lies over the other tiles.
            let over = tiled().filter(|&&w| fullscreen(w));
            let rest = tiled().filter(|&&w| !fullscreen(w));
            for &window in floats.chain(over).chain(rest) {
                let rect = self.layout.drawn(window);
                let Some(rect) = rect.filter(|r| r.intersects(&monitor.bounds())) else {
                    continue;
                };
                targets.push(Target {
                    window: windows.len() as u32,
                    monitor: monitor.number(),
                    rect,
                });
                windows.push(window);
            }
        }
        (windows, targets)
    }

    /// Print: the picture freezes for the user to pick from.
    pub(super) fn open_picker(&mut self, record: bool) {
        let monitors: Vec<_> = self.monitors().map(|m| (m.number(), m.bounds())).collect();
        if monitors.is_empty() || self.picking() {
            return;
        }
        self.cancel_drag();
        self.end_gesture();
        let (windows, targets) = self.pickable();
        self.order(Order::ReleaseHolds);
        self.order(Order::ReleaseKeys);
        self.order(Order::ReleaseButtons);
        self.hovered = None;
        let choice = record.then(|| self.new_choice()).flatten();
        let freeze = choice.is_none();
        self.picking.open = Some(Open {
            picker: Picker::new(monitors, targets, self.pointer),
            record,
            choice,
            windows,
            version: self.monitors_version(),
        });
        self.picking.dimming = self.animate.then_some(self.now);
        self.peek_at_cards();
        if freeze {
            self.picking.shots.push(Shot::Freeze);
        }
        (self.dirty, self.changed) = (true, true);
    }

    /// Shift+Print: the focused monitor at once.
    pub(super) fn shoot_monitor(&mut self) {
        let Some(number) = self.focused_number() else {
            return;
        };
        self.picking.flash = self.animate.then_some((number, self.now));
        self.picking.shots.push(Shot::Take(Taken::Monitor(number)));
        self.dirty = true;
    }

    fn focused_number(&self) -> Option<u32> {
        self.focused_monitor().map(|m| m.number())
    }

    /// Ends the picking with `shot`; clients hear of the modifiers again.
    fn close_picker(&mut self, shot: Shot) {
        if self.picking.open.take().is_none() {
            return;
        }
        self.picking.dimming = None;
        self.peek_at_cards();
        self.picking.shots.push(shot);
        let [depressed, latched, locked, group] = self.picking.modifiers;
        self.order(Order::Modifiers {
            depressed,
            latched,
            locked,
            group,
        });
        (self.dirty, self.changed) = (true, true);
    }

    /// Ends the picking with nothing taken.
    pub fn cancel_picking(&mut self) {
        self.close_picker(Shot::Drop);
    }

    /// Nothing is picked over a cover, nor once the monitors are others.
    pub(super) fn check_picking(&mut self) {
        let version = self.monitors_version();
        let open = self.picking.open.as_ref();
        if open.is_some_and(|open| self.locked || open.version != version) {
            self.cancel_picking();
        }
    }

    /// What picking `taken` means, if it was to be recorded.
    fn to_record(&self, taken: Taken) -> Option<Recorded> {
        self.picking.open.as_ref().filter(|open| open.record)?;
        Some(match taken {
            Taken::Monitor(number) => Recorded::Monitor(number),
            Taken::Region { monitor, rect } => Recorded::Region { monitor, rect },
            Taken::Window(number) => Recorded::Window(self.target(number)?),
        })
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Stay => {}
            Answer::Changed => self.dirty = true,
            Answer::Leave => self.cancel_picking(),
            Answer::Take(taken) => match self.to_record(taken) {
                Some(what) => {
                    self.close_picker(Shot::Drop);
                    self.record(what);
                }
                None => self.close_picker(Shot::Take(taken)),
            },
        }
    }

    /// A press that means nothing to the picker: whether nothing else may have
    /// it. The media keys and the lock work as they do anywhere.
    fn kept_from_all(&mut self, code: u32) -> bool {
        let command = bindings::press(code, self.held, self.options.alt_is_mod);
        let kept = !command.is_some_and(|c| bindings::while_locked(&c));
        if kept {
            self.swallow(code);
        }
        kept
    }

    /// Has the picker, if open, take `event`; whether nothing else may.
    pub(super) fn picked(&mut self, event: Event) -> bool {
        if let Event::ModifierState {
            depressed,
            latched,
            locked,
            group,
        } = event
        {
            self.picking.modifiers = [depressed, latched, locked, group];
        }
        let own = matches!(event, Event::Key { code, .. } if self.clips.set.record_key.is(code, self.held));
        if !own && let Some(taken) = self.choose(event) {
            return taken;
        }
        let focused = self.focused_number();
        let key = self.clips.set.record_key;
        let held = self.held;
        let Some(open) = &mut self.picking.open else {
            return false;
        };
        let answer = match event {
            Event::Key {
                code,
                pressed: true,
            } if key.is(code, held) => {
                self.swallow(code);
                Answer::Leave
            }
            Event::Key {
                code,
                pressed: true,
            } => match open.picker.key(code, focused) {
                Answer::Stay => {
                    return self.kept_from_all(code);
                }
                answer => {
                    self.swallow(code);
                    answer
                }
            },
            Event::Pointer { x, y } => {
                let at = Point { x, y };
                self.pointer = Some(at);
                self.over = self.monitors.at(at).map(super::Monitor::number);
                open.picker.moved(at)
            }
            Event::Button { code, pressed } => {
                let answer = open.picker.button(code, pressed);
                // One held since before goes up for whoever still has it.
                if !pressed {
                    self.order(Order::Button { code, pressed });
                }
                answer
            }
            Event::PointerLeft => {
                let answer = open.picker.left();
                self.answer(answer);
                return false;
            }
            Event::FocusLost => {
                self.cancel_picking();
                return false;
            }
            Event::ModifierState { .. }
            | Event::Wheel { .. }
            | Event::Axis { .. }
            | Event::AxisStop
            | Event::Gesture(_) => return true,
            _ => return false,
        };
        self.answer(answer);
        true
    }
}

#[cfg(test)]
mod tests;
