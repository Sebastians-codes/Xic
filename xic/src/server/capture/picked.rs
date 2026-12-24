//! What the user lets a program capture (`xic_picker_v1`): who asks, one
//! question after the other, and what was picked. Asking the user is the
//! loop's (`event_loop/capture/share.rs`). A window picked is captured alone, in
//! pictures of its own size.

use layout::{Rect, Size, WindowId};
use wire::proto::xic_pick_v1::ev;
use wire::proto::xic_picker_v1::kind;

use super::Captures;
use crate::server::{ClientId, Cx, Data, Fault, Server};

/// Longer app ids are cut.
const LONGEST_APP: usize = 256;

/// What a source is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captured {
    /// A monitor, by registry name.
    Output(u32),
    Window(WindowId),
}

/// What there is to be to pick from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds {
    pub screens: bool,
    pub windows: bool,
}

/// A question the user has yet to answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub key: u64,
    pub kinds: Kinds,
    /// The app id of who will see it, if known.
    pub app: String,
}

/// The answer to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    /// A monitor, by registry name.
    Output(u32),
    Window {
        window: WindowId,
        /// In logical pixels, and in pixels.
        size: Size,
        pixels: (i32, i32),
    },
}

/// A question and whose it is.
#[derive(Debug)]
pub(super) struct Asked {
    client: ClientId,
    object: u32,
    question: Question,
}

/// A window some client may capture, and how large its pictures are.
#[derive(Debug)]
pub(super) struct Alone {
    client: ClientId,
    window: WindowId,
    size: (i32, i32),
}

impl Captures {
    pub(super) fn alone(&self, client: ClientId, window: WindowId) -> Option<(i32, i32)> {
        let mut all = self.alone.iter();
        let found = all.find(|a| (a.client, a.window) == (client, window));
        found.map(|a| a.size)
    }

    pub(super) fn asker_gone(&mut self, client: ClientId) {
        self.asked.retain(|a| a.client != client);
        self.alone.retain(|a| a.client != client);
    }
}

impl Cx<'_> {
    /// Has the user asked, unless this client waits for an answer already or
    /// nobody can be: the session is locked.
    pub fn ask_pick(&mut self, id: u32, kinds: Kinds, app: &str) -> Result<(), Fault> {
        self.resources.set(id, Data::Pick(None));
        let client = self.client;
        let waits = self.shared.captures.asked.iter();
        if self.shared.lock.covered() || { waits }.any(|a| a.client == client) {
            return self.send(id, |out| ev::cancelled(out, id));
        }
        let captures = &mut self.shared.captures;
        captures.made += 1;
        captures.asked.push(Asked {
            client,
            object: id,
            question: Question {
                key: captures.made,
                kinds,
                app: app.chars().take(LONGEST_APP).collect(),
            },
        });
        Ok(())
    }

    pub fn take_back_pick(&mut self, id: u32) {
        let own = (self.client, id);
        let asked = &mut self.shared.captures.asked;
        asked.retain(|a| (a.client, a.object) != own);
    }

    fn tell_picked(&mut self, id: u32, picked: Picked) -> Result<(), Fault> {
        let outputs = &self.shared.outputs;
        let (what, kind, name, place, refresh) = match picked {
            Picked::Output(global) => {
                let Some(info) = outputs.get(global).map(|o| &o.info) else {
                    return self.send(id, |out| ev::cancelled(out, id));
                };
                let what = Captured::Output(global);
                let name = info.name.clone();
                (what, kind::OUTPUT, name, info.bounds(), info.refresh)
            }
            Picked::Window { window, size, .. } => {
                // It may go to any of them.
                let fastest = outputs.iter().map(|o| o.info.refresh).max();
                let place = Rect::new(0, 0, size.w, size.h);
                let what = Captured::Window(window);
                let refresh = fastest.unwrap_or_default();
                (what, kind::WINDOW, String::new(), place, refresh)
            }
        };
        self.resources.set(id, Data::Pick(Some(what)));
        let refresh = u32::try_from(refresh).unwrap_or(0);
        let (at, size) = (place.loc, place.size);
        self.send(id, |out| {
            ev::picked(out, id, kind, &name, at.x, at.y, size.w, size.h, refresh)
        })
    }
}

impl Server {
    /// The question the user is to be asked now.
    pub fn question(&self) -> Option<&Question> {
        self.shared.captures.asked.first().map(|a| &a.question)
    }

    /// The user answered question `key`; with `None`, they picked nothing.
    pub fn answer_question(&mut self, key: u64, picked: Option<Picked>) {
        let captures = &mut self.shared.captures;
        let Some(at) = captures.asked.iter().position(|a| a.question.key == key) else {
            return;
        };
        let Asked { client, object, .. } = captures.asked.remove(at);
        if let Some(Picked::Window { window, pixels, .. }) = picked {
            let alone = &mut captures.alone;
            alone.retain(|a| (a.client, a.window) != (client, window));
            alone.push(Alone {
                client,
                window,
                size: pixels,
            });
        }
        self.on_client(client, |cx| match picked {
            Some(picked) => cx.tell_picked(object, picked),
            None => cx.send(object, |out| ev::cancelled(out, object)),
        });
    }

    /// Asks `size` how large the pictures of each window captured alone are
    /// to be by now, given how large they were; with `None` it is gone.
    pub fn size_alone(&mut self, size: impl Fn(WindowId, (i32, i32)) -> Option<(i32, i32)>) {
        self.shared.captures.alone.retain_mut(|alone| {
            let now = size(alone.window, alone.size);
            alone.size = now.unwrap_or(alone.size);
            now.is_some()
        });
    }
}
