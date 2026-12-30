//! Recording anything: started and ended by a key or the shell. The recorder
//! is the program that keeps clips (`backend/clip/record.rs`), told to write
//! down all it captures; it is shown only what is to be recorded, and ends
//! the video when nobody holds the other end of its input any more. The video
//! ends with the window it is of, and with the lock. One of sound alone
//! (`backend/clip/alone.rs`) goes on behind the lock: it shows nothing.

use std::io;

use layout::{Rect, WindowId};

use super::clip::Link;
use crate::backend::clip::record::Kind;
use crate::backend::control::peer;
use crate::config::{self, ClipSound};
use crate::desktop::on_monitor;
use crate::desktop::recording::{Ask, Recorded};
use crate::event_loop::EventLoop;
use crate::log::Level;
use crate::server::capture::{Seen, View};
use crate::server::{ClientId, Trust};

const NAME: &str = "the recorder";
/// An encoder takes nothing smaller.
const LEAST: (i32, i32) = (160, 64);

struct Running {
    /// Closed, it ends.
    _link: Link,
    client: Option<ClientId>,
    window: Option<WindowId>,
    /// Nothing is seen of it.
    sound: bool,
}

#[derive(Default)]
pub(in crate::event_loop) struct Recorder {
    running: Option<Running>,
}

/// What a recorder is started for.
struct Order {
    connector: String,
    kind: Kind,
    /// `None` for the whole monitor.
    view: Option<View>,
    window: Option<WindowId>,
}

/// A part of a monitor `of` pixels large that can be encoded: with even sides
/// and not too small.
fn encodable(part: Rect, of: (i32, i32)) -> Rect {
    let side = |at: i32, length: i32, least: i32, of: i32| {
        let length = (length.max(least).min(of)) & !1;
        (at.min(of - length).max(0), length)
    };
    let (x, w) = side(part.loc.x, part.size.w, LEAST.0, of.0);
    let (y, h) = side(part.loc.y, part.size.h, LEAST.1, of.1);
    Rect::new(x, y, w, h)
}

impl EventLoop {
    pub(super) fn follow_recorder(&mut self) {
        let over = self.gaming.recorder.running.as_ref().is_some_and(|r| {
            let gone = r.client.is_some_and(|c| self.server.client(c).is_none());
            let closed = r.window.is_some_and(|w| !self.desktop.has_window(w));
            gone || closed || (self.server.locked() && !r.sound)
        });
        let ask = self.desktop.take_record_ask();
        if over || ask == Some(Ask::Stop) {
            self.gaming.recorder.running = None;
            self.desktop.set_recording(false);
        }
        if self.gaming.recorder.running.is_some() || self.server.locked() {
            return;
        }
        match ask {
            Some(Ask::Start(what)) => {
                if let Some(order) = self.to_record(what) {
                    self.start_recording(&order);
                }
            }
            Some(Ask::Sound) => {
                let voice = self.desktop.clips().sound_microphone;
                let mut argv = config::SOUND.to_vec();
                argv.extend(["record", if voice { "on" } else { "off" }]);
                if self.run_or_say(&argv, None) && self.desktop.fullscreen_focus().is_some() {
                    self.say_what_ends_it();
                }
            }
            Some(Ask::Stop) | None => {}
        }
    }

    fn to_record(&self, what: Recorded) -> Option<Order> {
        let (number, window) = match what {
            Recorded::Monitor(number)
            | Recorded::Region {
                monitor: number, ..
            } => (number, None),
            Recorded::Window(window) => (self.desktop.monitor_of(window)?, Some(window)),
        };
        let monitor = self.desktop.monitor(number)?;
        let connector = monitor.connector().to_owned();
        let pixels = monitor.window();
        let of = (pixels.w, pixels.h);
        let (kind, view) = match what {
            Recorded::Monitor(_) => (Kind::Screen, None),
            Recorded::Region { rect, .. } => {
                let part = on_monitor(rect, monitor.origin(), monitor.scale());
                let part = encodable(part, of);
                let view = View {
                    seen: Seen::Region(part),
                    size: (part.size.w, part.size.h),
                };
                (Kind::Screen, Some(view))
            }
            Recorded::Window(window) => {
                let part = self.desktop.window_pixels(window)?;
                // Larger than its monitor, it is drawn smaller.
                let size = encodable(part, of).size;
                let game = self.desktop.game().window() == Some(window);
                let view = View {
                    seen: Seen::Window(window),
                    size: (size.w, size.h),
                };
                (if game { Kind::Game } else { Kind::Window }, Some(view))
            }
        };
        Some(Order {
            connector,
            kind,
            view,
            window,
        })
    }

    fn start_recording(&mut self, order: &Order) {
        let set = self.desktop.clips();
        let client = order.window.and_then(|w| self.desktop.client_of(w));
        let title = client.and_then(|c| self.server.title(c));
        let title = title.unwrap_or("Screen").to_owned();
        let app_id = client.and_then(|c| self.server.app_id(c));
        let app_id = app_id.unwrap_or_default().to_owned();
        let process = client.and_then(|c| self.server.program(c));
        let process = process.and_then(|socket| peer::process(socket).ok());
        let numbers = [set.megabits, set.rate, process.unwrap_or(0)];
        let [megabits, rate, process] = numbers.map(|n| n.to_string());
        let sound = match (set.sound, order.kind) {
            // Of a screen it is everything's or none.
            (ClipSound::Game, Kind::Screen) => ClipSound::All,
            (sound, _) => sound,
        };
        let voice = if set.microphone { "on" } else { "off" };
        let mut argv = config::RECORD.to_vec();
        argv.extend([order.connector.as_str(), order.kind.word()]);
        argv.extend([megabits.as_str(), &rate, sound.word(), voice]);
        argv.extend([app_id.as_str(), &process, &title]);
        if self.run_or_say(&argv, Some(order)) && order.kind == Kind::Game {
            self.say_what_ends_it();
        }
    }

    /// Over a game there is no bar to see it in.
    fn say_what_ends_it(&mut self) {
        let ends = match self.desktop.clips().record_key {
            Some(key) => format!("{key} ends it."),
            None => "xlip ends it.".to_owned(),
        };
        self.say("Recording", &ends);
    }

    /// Whether `argv` runs, to record `order` or sound alone; else the user
    /// hears of it.
    fn run_or_say(&mut self, argv: &[&str], order: Option<&Order>) -> bool {
        let Err(error) = self.run_recorder(argv, order) else {
            return true;
        };
        crate::log!(Level::Warn, "nothing is recorded: {error}");
        self.gaming.recorder.running = None;
        self.desktop.set_recording(false);
        self.say(
            "Not recording",
            "The recorder does not start: xic's log says why.",
        );
        false
    }

    fn run_recorder(&mut self, argv: &[&str], order: Option<&Order>) -> io::Result<()> {
        let (link, socket) = self.start_recorder(NAME, argv)?;
        // Known of first: taking in its connection comes by here again.
        self.gaming.recorder.running = Some(Running {
            _link: link,
            client: None,
            window: order.and_then(|o| o.window),
            sound: order.is_none(),
        });
        self.desktop.set_recording(true);
        let Some(socket) = socket else {
            return Ok(());
        };
        // Who only listens captures nothing.
        let trust = order.map_or(Trust::Untrusted, |_| Trust::Portal);
        let client = self.connect_as(socket, trust)?;
        if let Some(view) = order.and_then(|o| o.view) {
            self.server.show_only(client, view);
        }
        if let Some(running) = &mut self.gaming.recorder.running {
            running.client = Some(client);
        }
        Ok(())
    }

    /// Shows `client` only what recording `what` would: for tests, whose
    /// recorders are clients of their own.
    pub fn show_as_recorded(&mut self, client: ClientId, what: Recorded) -> bool {
        let view = self.to_record(what).and_then(|order| order.view);
        view.inspect(|&view| self.server.show_only(client, view))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_part_as_it_is_but_for_an_odd_pixel() {
        let of = (1920, 1080);
        let part = Rect::new(11, 13, 401, 300);
        assert_eq!(encodable(part, of), Rect::new(11, 13, 400, 300));
        let whole = Rect::new(0, 0, 1920, 1080);
        assert_eq!(encodable(whole, of), whole);
    }

    #[test]
    fn rejects_one_too_small_or_over_the_edge_by_moving_and_growing_it() {
        let of = (1920, 1080);
        assert_eq!(
            encodable(Rect::new(1915, 1075, 3, 3), of),
            Rect::new(1760, 1016, 160, 64)
        );
        assert_eq!(
            encodable(Rect::new(-20, 5, 3000, 100), of),
            Rect::new(0, 5, 1920, 100)
        );
    }
}
