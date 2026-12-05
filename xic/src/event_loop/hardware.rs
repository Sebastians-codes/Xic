//! The session and the device messages, while xic runs on hardware: what
//! logind asks is answered and what udevd says is taken in. Nothing uses the
//! devices yet, so a pause is answered at once.

use std::os::fd::AsFd;
use std::time::Duration;

use super::EventLoop;
use super::sources::Source;
use crate::backend::session::{News, Session};
use crate::backend::udev::Monitor;
use crate::log::Level;

#[derive(Debug, Default)]
pub struct Hardware {
    pub session: Option<Session>,
    pub monitor: Option<Monitor>,
    /// Reused.
    news: Vec<News>,
}

impl Hardware {
    pub fn new(session: Option<Session>, monitor: Option<Monitor>) -> Self {
        Hardware {
            session,
            monitor,
            news: Vec::new(),
        }
    }

    fn hear(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let mut heard = session.flush().and_then(|()| session.hear(&mut self.news));
        for news in self.news.drain(..) {
            let level = match news {
                News::Refused(..) => Level::Warn,
                _ => Level::Info,
            };
            crate::log!(level, "logind: {news:?}");
            if let News::Stop(device, true) = news {
                heard = heard.and_then(|()| session.stopped(device));
            }
        }
        if let Err(error) = heard {
            crate::log!(Level::Error, "the session is lost: {error}");
            self.session = None;
        }
    }

    fn devices(&mut self) {
        let Some(monitor) = &self.monitor else {
            return;
        };
        loop {
            match monitor.next() {
                Ok(Some(event)) => crate::log!(Level::Debug, "udev: {event:?}"),
                Ok(None) => return,
                Err(error) => {
                    crate::log!(Level::Warn, "no more device messages: {error}");
                    self.monitor = None;
                    return;
                }
            }
        }
    }
}

impl EventLoop {
    /// Runs the session and the device messages with the loop from now on.
    pub fn use_hardware(&mut self, hardware: Hardware) {
        self.hardware = Some(Box::new(hardware));
    }
}

/// logind's bus and udevd's socket; due at once while something already read
/// from the bus waits.
pub(super) const HARDWARE: Source = Source {
    watch: |event_loop| {
        let Some(hardware) = &event_loop.hardware else {
            return;
        };
        if let Some(session) = &hardware.session {
            event_loop.polled.watch(session.as_fd(), session.unsent());
        }
        if let Some(monitor) = &hardware.monitor {
            event_loop.polled.watch(monitor.as_fd(), false);
        }
    },
    due: |event_loop| {
        let session = event_loop.hardware.as_ref()?.session.as_ref()?;
        session.waiting().then_some(Duration::ZERO)
    },
    ready: |event_loop, _| {
        if let Some(hardware) = &mut event_loop.hardware {
            hardware.hear();
            hardware.devices();
        }
    },
};
