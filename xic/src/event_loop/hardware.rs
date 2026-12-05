//! The session and the device messages, while xic runs on hardware: what
//! logind asks is done and answered, and what udevd says is taken in. Of the
//! devices only the display is used so far.

use std::os::fd::AsFd;
use std::time::Duration;

use super::EventLoop;
use super::sources::Source;
use crate::backend::session::{News, Session};
use crate::backend::udev::Monitor;
use crate::log::Level;
use crate::session::Device;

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

    /// What logind has said since the last call.
    fn hear(&mut self) -> Vec<News> {
        let Some(session) = &mut self.session else {
            return Vec::new();
        };
        let heard = session.flush().and_then(|()| session.hear(&mut self.news));
        self.session_result(heard);
        std::mem::take(&mut self.news)
    }

    /// Tells logind we stopped using a device.
    fn stopped(&mut self, device: Device) {
        let told = self.session.as_mut().map(|s| s.stopped(device));
        self.session_result(told.unwrap_or(Ok(())));
    }

    fn session_result(&mut self, result: std::io::Result<()>) {
        if let Err(error) = result {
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

    fn hear_hardware(&mut self) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let mut news = hardware.hear();
        for news in news.drain(..) {
            self.obey(news);
        }
        if let Some(hardware) = &mut self.hardware {
            // Emptied, to be filled again.
            hardware.news = news;
            hardware.devices();
        }
    }

    /// Does what logind asks of a device, and only then says so.
    fn obey(&mut self, news: News) {
        let level = match news {
            News::Refused(..) => Level::Warn,
            _ => Level::Info,
        };
        crate::log!(level, "logind: {news:?}");
        match news {
            News::Stop(device, waited) => {
                self.display_lost(device);
                if let Some(hardware) = self.hardware.as_mut().filter(|_| waited) {
                    hardware.stopped(device);
                }
            }
            News::Use(device, descriptor) => self.display_regained(device, descriptor),
            News::Forget(_) | News::Active(_) => {}
            // Nothing is taken or given back while the loop runs.
            News::Taken { .. } | News::Released(_) | News::Refused(..) => {}
        }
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
    ready: |event_loop, _| event_loop.hear_hardware(),
};
