//! Frames that follow each other for as long as something of a widget moves.

use std::time::Duration;

use qxtui::anim::{AnimId, Repeat, Transition};
use qxtui::core::{App, Cx};

const KEY: u32 = 1;
/// How long something that begins to move has moved when it is first seen.
const FRAME: Duration = Duration::from_millis(8);

/// One of a widget's own, asked in its `prepare`: first how long it was, in the end whether it goes
/// on.
#[derive(Default)]
pub struct Beat {
    runs: Option<AnimId>,
    last: Duration,
}

impl Beat {
    /// The seconds since the last frame.
    pub fn since<A: App, E: 'static>(&mut self, cx: &mut Cx<'_, A, E>) -> f32 {
        let now = cx.ui.clock_mut().now();
        // what begins to move only now has not moved since it last did
        let since = if self.runs.is_some() { now.saturating_sub(self.last) } else { FRAME };
        self.last = now;
        since.as_secs_f32().min(0.1)
    }

    pub fn goes_on<A: App, E: 'static>(&mut self, cx: &mut Cx<'_, A, E>, moving: bool) {
        match (moving, self.runs) {
            (true, None) => {
                let endless = Transition {
                    duration: Duration::from_secs(1),
                    repeat: Repeat::Loop,
                    ..Transition::default()
                };
                self.runs = Some(cx.ui.animate(KEY, 0.0, 1.0, endless));
            }
            (false, Some(beat)) => {
                cx.ui.cancel(beat);
                self.runs = None;
            }
            _ => {}
        }
    }
}
