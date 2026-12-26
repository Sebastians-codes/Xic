//! What the loop writes down while recording, and its state as text.

use std::fmt::Write;

use wire::conn::Conn;

use super::{EventLoop, Input};
use crate::log::Level;
use crate::record::Record;
use crate::server::{Answer, Answers, ClientId, Trust};
use crate::surface::Kind;

impl EventLoop {
    pub(super) fn record(&mut self, record: &Record<'_>) {
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        if let Err(error) = recorder.write(record) {
            crate::log!(Level::Error, "recording stopped: {error}");
            self.recorder = None;
        }
    }

    /// Records what the system answered since the last record that made it
    /// be asked.
    pub(super) fn record_answers(&mut self) {
        let Answers::Kept(kept) = &mut self.server.shared.answers else {
            return;
        };
        let mut kept = std::mem::take(kept);
        for answer in kept.drain(..) {
            self.record(&Record::Answer(answer));
        }
        if let Answers::Kept(empty) = &mut self.server.shared.answers {
            *empty = kept;
        }
    }

    /// From now on what the system would be asked is answered by
    /// [`EventLoop::give_answers`].
    pub(crate) fn answer_from_a_recording(&mut self) -> std::io::Result<()> {
        self.server.shared.answers = Answers::given()?;
        Ok(())
    }

    /// The answers recorded for what runs next; those left over are dropped.
    pub(crate) fn give_answers(&mut self, answers: Vec<Answer>) {
        if let Answers::Given(given) = &mut self.server.shared.answers {
            given.queue.clear();
            given.queue.extend(answers);
        }
    }

    /// Records the inputs that are complete as they arrive. Sockets are
    /// recorded by what is read from them, and the host by the events it
    /// turns into.
    pub(super) fn record_input(&mut self, input: &Input) {
        if self.recorder.is_none() {
            return;
        }
        match *input {
            Input::Clock(now) => self.record(&Record::Clock(now)),
            Input::Due => self.record(&Record::Due),
            Input::Backend(event) => self.record(&Record::Event(event)),
            Input::Monitor(monitor, event) => self.record(&Record::Monitor { monitor, event }),
            Input::Plug(ref plug) => self.record(&Record::Plug(plug.clone())),
            Input::Unplug(number) => self.record(&Record::Unplug(number)),
            Input::Modes(monitor, ref modes) => {
                let modes = modes.clone();
                self.record(&Record::Modes { monitor, modes });
            }
            Input::Frame => self.record(&Record::Frame),
            Input::Ready(client, surface) => {
                if let Some(client) = self.server.client(client) {
                    let number = client.number;
                    self.record(&Record::Ready { number, surface });
                }
            }
            Input::Keymap(_, size) => self.record(&Record::Keymap(size)),
            Input::HostSelection(board, ref types) => self.record(&Record::HostSelection {
                board: board as u8,
                types: types.clone(),
            }),
            Input::HostWants(board, ref kind, _) => self.record(&Record::HostWants {
                board: board as u8,
                kind: kind.clone(),
            }),
            Input::HostDrag(ref said) => {
                if let Ok(said) = said.with(|_| Ok(())) {
                    self.record(&Record::HostDrag(said));
                }
            }
            Input::Entropy(bytes) => self.record(&Record::Entropy(bytes)),
            Input::RendererBlurs(can) => self.record(&Record::Blurs(can)),
            Input::Cover => self.record(&Record::Cover),
            Input::Rules => self.record(&Record::Rules),
            Input::Proxy(client) => {
                if let Some(client) = self.server.client(client) {
                    let number = client.number;
                    self.record(&Record::Proxy { number });
                }
            }
            Input::Reopen(ref session) => self.record(&Record::Reopen(session.clone())),
            Input::Started(client, start) => {
                if let Some(client) = self.server.client(client) {
                    let number = client.number;
                    self.record(&Record::Started { number, start });
                }
            }
            Input::Set { ref key, ref value } => self.record(&Record::Set {
                key: key.clone(),
                value: value.clone(),
            }),
            Input::Shown {
                client,
                surface,
                shown,
            } => {
                // For a client already gone it changes nothing.
                if let Some(client) = self.server.client(client) {
                    let number = client.number;
                    self.record(&Record::Shown {
                        number,
                        surface,
                        shown,
                    });
                }
            }
            _ => {}
        }
    }

    pub(super) fn add(&mut self, conn: Conn, trust: Trust) -> ClientId {
        let id = self.server.add(conn, trust);
        if let Some(client) = self.server.client(id) {
            let number = client.number;
            self.record(&Record::Connect { number, trust });
        }
        id
    }

    pub(super) fn note_departures(&mut self) {
        if self.recorder.is_none() {
            if self.server.departed().count() > 0 {
                self.rest.closed();
            }
            return;
        }
        let gone: Vec<u64> = self.server.departed().collect();
        if !gone.is_empty() {
            self.rest.closed();
        }
        for number in gone {
            self.record(&Record::Gone { number });
        }
    }

    /// The state as text (`xic dump`): the layout, then every client's
    /// objects.
    pub fn dump(&self) -> String {
        let mut text = self.desktop.layout().dump();
        for (_, client) in self.server.clients() {
            // Writing to a String cannot fail.
            let _ = write!(text, "client {} {:?}:", client.number, client.trust);
            for (id, object) in client.objects.iter() {
                let _ = write!(text, " {}@{id}v{}", object.iface.name(), object.version);
            }
            let surfaces = client.resources.surfaces.iter();
            for (_, surface) in surfaces.filter(|(_, s)| s.current.asynchronous) {
                let _ = write!(text, " tearing:{}", surface.object);
            }
            let surfaces = client.resources.surfaces.iter();
            for (_, surface) in surfaces.filter(|(_, s)| s.current.kind != Kind::Unsaid) {
                let _ = write!(text, " {:?}:{}", surface.current.kind, surface.object);
            }
            text.push('\n');
        }
        text
    }
}
