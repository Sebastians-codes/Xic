//! Monitors coming and going, and what backends report of them.

use layout::{Point, Size};

use super::frames::compose;
use super::{EventLoop, Input};
use crate::backend::Event;
use crate::backend::drm::cursor::Sprite;
use crate::desktop::{OWN, Plug};
use crate::log::Level;
use crate::render::cpu::{Canvas, Pixels};
use crate::render::scene::{Scene, SurfaceKey, sole};
use crate::server::{ClientPixels, Lent};

impl EventLoop {
    /// Something a backend reports of monitor `number`.
    pub(super) fn backend_event(&mut self, number: u32, event: Event) {
        self.trace_input(&event);
        if let Event::Relative(motion) = event {
            self.server.user_active();
            self.server.relative_motion(motion);
            // A host sends one of nothing as it lets a lock go.
            if motion.by != [0, 0] || motion.raw != [0, 0] {
                self.desktop.mouse_stirred();
            }
            return;
        }
        if let Event::At(at) = event {
            self.server.shared.happened = Some(at);
            return;
        }
        let event = self.desktop.in_logical(number, event);
        if event.from_the_user() {
            self.server.user_active();
        }
        // A locked pointer doesn't move: nothing else to do.
        let Some(event) = self.restrained(event) else {
            return;
        };
        self.tell_of_frames(number, event);
        // Also as a button goes down: what lies under a resting pointer may
        // have changed since it moved.
        let at = match event {
            Event::Pointer { x, y } => Some(Point { x, y }),
            Event::Button { pressed: true, .. } => self.desktop.pointer(),
            _ => None,
        };
        if let Some(at) = at {
            let above = self.above_windows(at);
            self.desktop.set_on_popup(above);
        }
        self.desktop
            .handle_on(number, event, self.server.shared.now);
        self.user_moved(event);
    }

    /// Notes an input of the user's in the latency trace.
    fn trace_input(&mut self, event: &Event) {
        let trace = &mut self.latency;
        match *event {
            Event::Pointer { x, y } => trace.input("motion", format_args!("{x} {y}")),
            Event::Relative(motion) => {
                let [x, y] = motion.raw;
                trace.input("relative", format_args!("{x} {y} {}", motion.time));
            }
            Event::Button { code, pressed } => {
                trace.input("button", format_args!("{code} {}", u8::from(pressed)));
            }
            // Not which: the log must not hold what the user types.
            Event::Key { pressed, .. } => {
                trace.input("key", format_args!("{}", u8::from(pressed)));
            }
            Event::Axis { value, .. } => trace.input("axis", format_args!("{value}")),
            Event::Gesture(_) => trace.input("gesture", format_args!("")),
            _ => {}
        }
    }

    pub(super) fn unplug(&mut self, number: u32) {
        // Whatever it showed of a lock is gone with it.
        self.server.lock_left(number);
        self.desktop.unplug(number);
    }

    pub(super) fn plug(&mut self, plug: &Plug) {
        // A monitor new or changed has shown nothing of a lock yet.
        self.server.lock_left(plug.number);
        if !self.desktop.plug(plug) {
            let (number, connector) = (plug.number, &plug.connector);
            crate::log!(Level::Warn, "no monitor {number} on \"{connector}\" can be");
        }
    }

    /// Puts the backend's own monitor at `origin` among all, until a backend
    /// can say where its monitors are. Not recorded.
    pub fn place_monitor(&mut self, origin: Point) {
        self.desktop.set_origin(origin);
        self.arrange();
    }

    /// Whether anything asked for the monitors to be drawn again since this
    /// was last asked, on a backend that draws nothing.
    pub fn take_changed(&mut self) -> bool {
        let clients = std::mem::take(&mut self.server.shared.changed);
        clients || self.desktop.dirty()
    }

    /// What the backend's own monitor would show now, drawn whole: the
    /// picture without a backend to show it.
    pub fn picture(&mut self) -> (Size, Vec<u32>) {
        self.picture_of(OWN)
    }

    /// The same of monitor `number`; empty if there is none.
    pub fn picture_of(&mut self, number: u32) -> (Size, Vec<u32>) {
        self.with_pixels_of(number, |scene, pixels| {
            let size = scene.size;
            let mut drawn = vec![0; (size.w * size.h) as usize];
            let mut canvas = Canvas {
                pixels: &mut drawn,
                size,
            };
            let whole = layout::Rect::new(0, 0, size.w, size.h);
            canvas.draw(scene, &[whole], pixels);
            (size, drawn)
        })
    }

    /// Hands whatever would draw the backend's own monitor its scene and the
    /// clients' pixels.
    pub fn with_pixels<T>(&mut self, draw: impl FnOnce(&Scene, &mut ClientPixels<'_>) -> T) -> T {
        self.with_pixels_of(OWN, draw)
    }

    /// The same for monitor `number`.
    pub fn with_pixels_of<T>(
        &mut self,
        number: u32,
        draw: impl FnOnce(&Scene, &mut ClientPixels<'_>) -> T,
    ) -> T {
        let mut scene = Scene::default();
        self.compose_shown(number, &mut scene, false);
        self.show_pointer(number, &mut scene);
        let mut pixels = self.server.pixels();
        let drawn = draw(&scene, &mut pixels);
        pixels.finish();
        self.arrange();
        drawn
    }

    /// The surface whose buffer monitor `number` could be shown from as it
    /// is: what a display is asked to scan out instead of a composed picture.
    /// `plane` is its cursor plane's picture, if it has one, which takes the
    /// pointer off the picture where it can.
    pub fn scanned_out(&mut self, number: u32, plane: Option<&mut Sprite>) -> Option<SurfaceKey> {
        let may = self.desktop.may_scan_out(number);
        let mut scene = Scene::default();
        compose(&mut self.desktop, &self.server, number, &mut scene, false);
        self.add_pointer_apart(number, &mut scene, |_, pointer, pixels| {
            plane.is_some_and(|p| pointer.is_empty() || p.draw(pointer, pixels).is_some())
        });
        let mut pixels = self.server.pixels();
        let found = sole(&scene, |key| pixels.image(key));
        pixels.finish();
        self.arrange();
        found.filter(|_| may)
    }

    /// A loan of a client's buffer to a display is over.
    pub fn take_back(&mut self, lent: Lent) {
        self.server.take_back(lent);
        self.flush_clients();
    }

    /// Plugs a monitor in, as a backend does.
    pub fn plug_monitor(&mut self, plug: Plug) {
        self.input(Input::Plug(Box::new(plug)));
    }
}
