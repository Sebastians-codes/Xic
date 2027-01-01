//! What the card says of flips done: when pictures were shown.

use std::io;

use wire::proto::wp_presentation_feedback::kind;

use super::Drm;
use crate::backend::Event;
use crate::backend::drm::flips::Source;
use crate::backend::drm::{choose, events};

impl Drm {
    /// The card has something to say.
    pub fn read(&mut self) -> io::Result<()> {
        let mut buffer = [0; 1024];
        for flip in events::flips(self.card.read(&mut buffer)?) {
            let (number, picture) = ((flip.token >> 32) as u32, flip.token as u32);
            let Some(screen) = self.screens.iter_mut().find(|s| s.number == number) else {
                continue;
            };
            if flip.crtc != 0 && flip.crtc != screen.plan.pipe.crtc {
                continue;
            }
            let Some(commit) = screen.flips.flipped(picture) else {
                continue;
            };
            // A flip that tore says nothing of when refreshes are.
            if !commit.tear {
                screen.vblank = Some(flip.at);
            }
            screen.flipped(&self.card);
            self.given_up.shows(screen.plan.pipe.connector);
            // Nobody's picture: only a small plane changed.
            if commit.source == Source::Kept {
                if commit.again {
                    self.heard.push((number, Event::Flipped { at: flip.at }));
                    self.heard.push((number, Event::Frame));
                }
                continue;
            }
            if !commit.tear {
                screen.small_paced(flip.at);
            }
            let (at, mut flags) = match commit.tear {
                // A flip that tore waited for no refresh, and the time the
                // kernel names may be the last one's: when we hear of it.
                true => (self.clock.now(), kind::HW_COMPLETION),
                false => (flip.at, kind::VSYNC | kind::HW_CLOCK | kind::HW_COMPLETION),
            };
            if screen.vrr.on() {
                flags |= kind::VARIABLE_RATE;
            }
            // The client's buffer itself was shown. Clients never hear it
            // (`server/presentation.rs`); the frame trace does.
            if matches!(commit.source, Source::Client { .. }) {
                flags |= kind::ZERO_COPY;
            }
            let presented = Event::Presented {
                picture: commit.picture,
                at,
                refresh: choose::refresh_ns(&screen.plan.mode),
                sequence: flip.sequence.into(),
                flags,
            };
            self.heard.push((number, presented));
            if commit.again {
                self.heard.push((number, Event::Flipped { at }));
                self.heard.push((number, Event::Frame));
            }
        }
        Ok(())
    }
}
