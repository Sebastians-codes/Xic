//! What the host sends, turned into backend events and answers.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use layout::Size;
use wire::codec::{Args, Error, Fixed};
use wire::proto::{
    wl_buffer, wl_callback, wl_data_device, wl_data_offer, wl_data_source, wl_display, wl_keyboard,
    wl_pointer, wl_registry, wl_seat, wl_shm, wl_surface, xdg_surface, xdg_toplevel, xdg_wm_base,
    zwp_confined_pointer_v1, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_feedback_v1,
    zwp_linux_dmabuf_v1, zwp_locked_pointer_v1, zwp_primary_selection_device_v1 as primary_device,
    zwp_primary_selection_offer_v1 as primary_offer,
    zwp_primary_selection_source_v1 as primary_source, zwp_relative_pointer_v1,
    zxdg_toplevel_decoration_v1,
};

use super::objects::Role;
use super::{Nested, broken, read_error};
use super::{drag, timing};
use crate::backend::Event;
use crate::backend::drm_node::DrmNode;
use crate::config;
use crate::server::{Board, Motion};

/// One host event, parsed and owning nothing borrowed from the connection.
pub(super) enum Heard {
    Nothing,
    Error(String),
    Freed(u32),
    Announced,
    Ping(u32),
    Proposed(i32, i32),
    Configure(u32),
    Seat(u32),
    PointerEntered(u32, Event),
    PointerLeft,
    /// Input that means nothing else to us.
    Serial(u32),
    /// Input with this serial, and what it means to us.
    Input(u32, Event),
    Offered(Board, u32),
    OfferType(String),
    Selected(Board, Option<u32>),
    Wants(Board, String, OwnedFd),
    Cancelled(Board),
    Drag(drag::Heard),
    BufferFree(u32),
    Keymap(OwnedFd, u32),
    FrameShown,
    /// The clock the host tells presentation times on.
    Clock(u32),
    FormatTable(OwnedFd, u32),
    Formats(Vec<u8>),
    Device(Vec<u8>),
    FeedbackDone,
    Event(Event),
    /// One host event that is two of ours.
    Pair(Event, Event),
    /// A wheel's clicks, horizontal or not, ahead of their scroll.
    Clicked(bool, i32),
}

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

impl Nested {
    /// Handles the next buffered message; false when there is none.
    pub(super) fn dispatch(&mut self, events: &mut Vec<Event>) -> io::Result<bool> {
        let (incoming, _) = self.conn.split();
        let Some(mut message) = incoming.next_message().map_err(read_error)? else {
            return Ok(false);
        };
        let id = message.object;
        let role = self
            .objects
            .role(id)
            .ok_or_else(|| broken("event from no object"))?;
        // Every message is parsed, so that its descriptors are claimed.
        let heard = match role {
            Role::Registry => {
                match wl_registry::Event::parse(message.opcode, &mut message.args) {
                    Ok(wl_registry::Event::Global {
                        name,
                        interface,
                        version,
                    }) => self.setup.announce(name, interface, version),
                    Ok(wl_registry::Event::GlobalRemove { .. }) => {}
                    Err(error) => return Err(malformed(error)),
                }
                Heard::Nothing
            }
            _ => hear(role, message.opcode, &mut message.args).map_err(malformed)?,
        };
        match heard {
            Heard::Drag(heard) => self.dragged(id, heard, events.len())?,
            heard => self.react(id, heard, events)?,
        }
        Ok(true)
    }

    fn react(&mut self, from: u32, heard: Heard, events: &mut Vec<Event>) -> io::Result<()> {
        match heard {
            Heard::Nothing => Ok(()),
            Heard::Error(what) => Err(broken(&format!("protocol error from the host: {what}"))),
            Heard::Freed(id) => self.objects.release(id),
            Heard::Announced => self.open_window(),
            Heard::Clock(clock) => {
                self.host_clock(clock);
                Ok(())
            }
            Heard::Ping(serial) => self.send(|out| xdg_wm_base::req::pong(out, from, serial)),
            Heard::Proposed(w, h) => {
                self.setup.proposed = (w, h);
                Ok(())
            }
            Heard::Configure(serial) => {
                self.send(|out| xdg_surface::req::ack_configure(out, from, serial))?;
                self.setup.configured = true;
                // A new size is answered by its frame; anything else (focus,
                // states) needs a commit for the ack to take effect.
                if self.shows(self.size()) {
                    let surface = self.setup.surface;
                    self.send(|out| wl_surface::req::commit(out, surface))?;
                }
                events.push(Event::Resized(self.size()));
                Ok(())
            }
            Heard::Seat(capabilities) => self.take_input(from, capabilities),
            Heard::PointerEntered(serial, at) => {
                events.push(at);
                self.input_serial = serial;
                self.cursors.entered = Some(serial);
                self.apply_cursor()
            }
            Heard::PointerLeft => {
                self.cursors.entered = None;
                events.push(Event::PointerLeft);
                Ok(())
            }
            Heard::Serial(serial) => {
                self.input_serial = serial;
                Ok(())
            }
            Heard::Input(serial, event) => {
                self.input_serial = serial;
                if matches!(event, Event::Button { pressed: true, .. }) {
                    self.drags.press = serial;
                }
                events.push(event);
                Ok(())
            }
            Heard::Offered(board, offer) => self.offered(board, offer),
            Heard::OfferType(kind) => {
                self.offer_type(from, kind);
                Ok(())
            }
            Heard::Selected(board, offer) => self.selected(board, offer),
            Heard::Wants(board, kind, into) => {
                self.wanted(board, from, kind, into);
                Ok(())
            }
            Heard::Cancelled(board) => self.cancelled(board, from),
            // Taken where the events are counted.
            Heard::Drag(_) => Ok(()),
            Heard::BufferFree(serial) => {
                self.release(serial);
                Ok(())
            }
            Heard::FormatTable(fd, size) => self.setup.feedback.table(fd, size),
            Heard::Formats(indices) => {
                self.setup.feedback.formats(&indices);
                Ok(())
            }
            Heard::Device(bytes) => {
                let bytes = bytes.try_into().map_err(|_| broken("odd device number"))?;
                let node = DrmNode::from_device(u64::from_ne_bytes(bytes));
                self.setup.feedback.device = Some(node);
                Ok(())
            }
            Heard::FeedbackDone => {
                self.start_vulkan();
                // A frame was waiting for this.
                events.push(Event::Frame);
                Ok(())
            }
            Heard::FrameShown => {
                self.waiting = false;
                events.push(Event::Frame);
                Ok(())
            }
            Heard::Event(event) => {
                events.push(self.wheel.told(event));
                Ok(())
            }
            Heard::Pair(first, second) => {
                events.extend([first, self.wheel.told(second)]);
                Ok(())
            }
            Heard::Clicked(horizontal, clicks) => {
                self.wheel.clicked(horizontal, clicks);
                Ok(())
            }
            Heard::Keymap(keymap, size) => {
                self.keymap = Some((keymap, size));
                Ok(())
            }
        }
    }

    /// The size the window should have: the host's, or ours if it leaves it
    /// open.
    fn size(&self) -> Size {
        let (w, h) = self.setup.proposed;
        let (default_w, default_h) = config::NESTED_SIZE;
        Size {
            w: if w > 0 { w } else { default_w },
            h: if h > 0 { h } else { default_h },
        }
    }

    fn take_input(&mut self, seat: u32, capabilities: u32) -> io::Result<()> {
        if capabilities & wl_seat::capability::KEYBOARD != 0 && self.setup.keyboard == 0 {
            let keyboard = self.objects.add(Role::Keyboard)?;
            self.setup.keyboard = keyboard;
            self.send(|out| wl_seat::req::get_keyboard(out, seat, keyboard))?;
        }
        if capabilities & wl_seat::capability::POINTER != 0 && self.setup.pointer == 0 {
            let pointer = self.objects.add(Role::Pointer)?;
            self.setup.pointer = pointer;
            self.send(|out| wl_seat::req::get_pointer(out, seat, pointer))?;
            self.hear_motion(pointer)?;
        }
        Ok(())
    }
}

/// Parses an event of any object but the registry.
fn hear(role: Role, opcode: u16, args: &mut Args<'_, '_>) -> Result<Heard, Error> {
    Ok(match role {
        Role::Display => match wl_display::Event::parse(opcode, args)? {
            wl_display::Event::Error {
                object_id,
                code,
                message,
            } => Heard::Error(format!("{code} on @{object_id}: {message}")),
            wl_display::Event::DeleteId { id } => Heard::Freed(id),
        },
        Role::Announced => {
            wl_callback::Event::parse(opcode, args)?;
            Heard::Announced
        }
        Role::FrameCallback => {
            wl_callback::Event::parse(opcode, args)?;
            Heard::FrameShown
        }
        Role::WmBase => match xdg_wm_base::Event::parse(opcode, args)? {
            xdg_wm_base::Event::Ping { serial } => Heard::Ping(serial),
        },
        Role::XdgSurface => match xdg_surface::Event::parse(opcode, args)? {
            xdg_surface::Event::Configure { serial } => Heard::Configure(serial),
        },
        Role::Toplevel => match xdg_toplevel::Event::parse(opcode, args)? {
            xdg_toplevel::Event::Configure { width, height, .. } => Heard::Proposed(width, height),
            xdg_toplevel::Event::Close => Heard::Event(Event::Closed),
            _ => Heard::Nothing,
        },
        Role::Seat => match wl_seat::Event::parse(opcode, args)? {
            wl_seat::Event::Capabilities { capabilities } => Heard::Seat(capabilities),
            wl_seat::Event::Name { .. } => Heard::Nothing,
        },
        Role::Keyboard => keyboard(wl_keyboard::Event::parse(opcode, args)?),
        Role::Pointer => pointer(wl_pointer::Event::parse(opcode, args)?),
        Role::RelativePointer => relative(zwp_relative_pointer_v1::Event::parse(opcode, args)?),
        // That a hold is in force changes nothing for us.
        Role::Locked => ignored(zwp_locked_pointer_v1::Event::parse(opcode, args))?,
        Role::Confined => ignored(zwp_confined_pointer_v1::Event::parse(opcode, args))?,
        // The sync behind the feedback: all of it has arrived.
        Role::FeedbackAsked => {
            wl_callback::Event::parse(opcode, args)?;
            Heard::FeedbackDone
        }
        Role::Feedback => feedback(zwp_linux_dmabuf_feedback_v1::Event::parse(opcode, args)?),
        Role::Presentation => timing::presentation(opcode, args)?,
        Role::Timing(picture) => timing::timing(picture, opcode, args)?,
        // Formats announced on binding, ahead of the feedback.
        Role::Dmabuf => ignored(zwp_linux_dmabuf_v1::Event::parse(opcode, args))?,
        // Buffers are made at once; a refusal ends the connection.
        Role::BufferParams => ignored(zwp_linux_buffer_params_v1::Event::parse(opcode, args))?,
        Role::CursorBuffer => {
            wl_buffer::Event::parse(opcode, args)?;
            Heard::Nothing
        }
        Role::Device(Board::Clipboard) => data_device(wl_data_device::Event::parse(opcode, args)?),
        Role::Device(Board::Primary) => {
            primary_selection(primary_device::Event::parse(opcode, args)?)
        }
        Role::Offer(Board::Clipboard) => match wl_data_offer::Event::parse(opcode, args)? {
            wl_data_offer::Event::Offer { mime_type } => Heard::OfferType(mime_type.to_owned()),
            wl_data_offer::Event::SourceActions { source_actions } => {
                Heard::Drag(drag::Heard::Allows(source_actions))
            }
            wl_data_offer::Event::Action { dnd_action } => {
                Heard::Drag(drag::Heard::Settled(dnd_action))
            }
        },
        Role::Offer(Board::Primary) => match primary_offer::Event::parse(opcode, args)? {
            primary_offer::Event::Offer { mime_type } => Heard::OfferType(mime_type.to_owned()),
        },
        Role::Source(Board::Clipboard) => match wl_data_source::Event::parse(opcode, args)? {
            wl_data_source::Event::Send { mime_type, fd } => {
                Heard::Wants(Board::Clipboard, mime_type.to_owned(), fd)
            }
            wl_data_source::Event::Cancelled => Heard::Cancelled(Board::Clipboard),
            _ => Heard::Nothing,
        },
        Role::Source(Board::Primary) => match primary_source::Event::parse(opcode, args)? {
            primary_source::Event::Send { mime_type, fd } => {
                Heard::Wants(Board::Primary, mime_type.to_owned(), fd)
            }
            primary_source::Event::Cancelled => Heard::Cancelled(Board::Primary),
        },
        Role::DragSource => Heard::Drag(drag::source(wl_data_source::Event::parse(opcode, args)?)),
        Role::Buffer(serial) => {
            wl_buffer::Event::parse(opcode, args)?;
            Heard::BufferFree(serial)
        }
        Role::Shm => ignored(wl_shm::Event::parse(opcode, args))?,
        Role::Surface => ignored(wl_surface::Event::parse(opcode, args))?,
        Role::Decoration => ignored(zxdg_toplevel_decoration_v1::Event::parse(opcode, args))?,
        // These have no events at all.
        Role::Registry
        | Role::Compositor
        | Role::Pool
        | Role::DecorationManager
        | Role::CursorManager
        | Role::CursorDevice
        | Role::DataManager(_)
        | Role::Constraints
        | Role::RelativeManager => return Err(Error::UnknownOpcode(opcode)),
    })
}

fn feedback(event: zwp_linux_dmabuf_feedback_v1::Event<'_>) -> Heard {
    use zwp_linux_dmabuf_feedback_v1::Event as Said;
    match event {
        Said::FormatTable { fd, size } => Heard::FormatTable(fd, size),
        Said::TrancheFormats { indices } => Heard::Formats(indices.to_vec()),
        Said::MainDevice { device } => Heard::Device(device.to_vec()),
        // `done` is followed by our sync; tranches need no telling apart.
        Said::Done | Said::TrancheDone | Said::TrancheTargetDevice { .. } => Heard::Nothing,
        Said::TrancheFlags { .. } => Heard::Nothing,
    }
}

fn relative(event: zwp_relative_pointer_v1::Event) -> Heard {
    let zwp_relative_pointer_v1::Event::RelativeMotion {
        utime_hi,
        utime_lo,
        dx,
        dy,
        dx_unaccel,
        dy_unaccel,
    } = event;
    Heard::Event(Event::Relative(Motion {
        time: u64::from(utime_hi) << 32 | u64::from(utime_lo),
        by: [dx.0, dy.0],
        raw: [dx_unaccel.0, dy_unaccel.0],
    }))
}

fn data_device(event: wl_data_device::Event) -> Heard {
    match event {
        wl_data_device::Event::DataOffer { id } => Heard::Offered(Board::Clipboard, id),
        wl_data_device::Event::Selection { id } => Heard::Selected(Board::Clipboard, id),
        event => drag::device(event).map_or(Heard::Nothing, Heard::Drag),
    }
}

fn primary_selection(event: primary_device::Event) -> Heard {
    match event {
        primary_device::Event::DataOffer { offer } => Heard::Offered(Board::Primary, offer),
        primary_device::Event::Selection { id } => Heard::Selected(Board::Primary, id),
    }
}

fn ignored<T>(parsed: Result<T, Error>) -> Result<Heard, Error> {
    parsed.map(|_| Heard::Nothing)
}

fn keyboard(event: wl_keyboard::Event<'_>) -> Heard {
    use wl_keyboard::Event as Key;
    match event {
        Key::Key {
            serial, key, state, ..
        } => Heard::Input(
            serial,
            Event::Key {
                code: key,
                pressed: state == wl_keyboard::key_state::PRESSED,
            },
        ),
        Key::Modifiers {
            mods_depressed,
            mods_latched,
            mods_locked,
            group,
            ..
        } => Heard::Pair(
            Event::Modifiers(mods_depressed | mods_latched),
            Event::ModifierState {
                depressed: mods_depressed,
                latched: mods_latched,
                locked: mods_locked,
                group,
            },
        ),
        Key::Leave { .. } => Heard::Event(Event::FocusLost),
        Key::RepeatInfo { rate, delay } => Heard::Event(Event::RepeatInfo {
            rate: u32::try_from(rate).unwrap_or(0),
            delay: Duration::from_millis(u64::try_from(delay).unwrap_or(0)),
        }),
        // xic binds physical keys; the keymap is for our clients.
        Key::Keymap { format, fd, size } => match format {
            wl_keyboard::keymap_format::XKB_V1 => Heard::Keymap(fd, size),
            _ => Heard::Nothing,
        },
        // Keys already down when we get the keyboard were not pressed for us.
        // The serial still counts: a selection can be set with it.
        Key::Enter { serial, .. } => Heard::Serial(serial),
    }
}

/// The whole logical pixel a surface coordinate lies in.
fn position(x: Fixed, y: Fixed) -> Event {
    Event::Pointer {
        x: x.0 >> 8,
        y: y.0 >> 8,
    }
}

fn pointer(event: wl_pointer::Event) -> Heard {
    match event {
        wl_pointer::Event::Enter {
            serial,
            surface_x,
            surface_y,
            ..
        } => Heard::PointerEntered(serial, position(surface_x, surface_y)),
        wl_pointer::Event::Motion {
            time,
            surface_x,
            surface_y,
        } => {
            // The host's own stamp, in milliseconds of its clock.
            crate::latency::note("host", format_args!("{time}"));
            Heard::Event(position(surface_x, surface_y))
        }
        wl_pointer::Event::Leave { .. } => Heard::PointerLeft,
        wl_pointer::Event::Button {
            serial,
            button,
            state,
            ..
        } => Heard::Input(
            serial,
            Event::Button {
                code: button,
                pressed: state == wl_pointer::button_state::PRESSED,
            },
        ),
        wl_pointer::Event::AxisDiscrete { axis, discrete } => {
            Heard::Clicked(axis == wl_pointer::axis::HORIZONTAL_SCROLL, discrete)
        }
        wl_pointer::Event::Axis { axis, value, .. } => {
            let scroll = Event::Axis {
                horizontal: axis == wl_pointer::axis::HORIZONTAL_SCROLL,
                value: value.0,
                v120: 0,
            };
            match axis == wl_pointer::axis::VERTICAL_SCROLL && value.0 != 0 {
                // First the step for the binds, then the scroll itself.
                true => Heard::Pair(Event::Wheel { down: value.0 > 0 }, scroll),
                false => Heard::Event(scroll),
            }
        }
        _ => Heard::Nothing,
    }
}
