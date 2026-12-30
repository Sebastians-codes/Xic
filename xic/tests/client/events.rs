//! What the server's events look like to a test.

use std::os::unix::fs::FileExt;

use wire::codec::Args;
use wire::proto::ext_background_effect_manager_v1 as effects;
use wire::proto::{
    Iface, wl_buffer, wl_callback, wl_display, wl_keyboard, wl_output, wl_registry, wl_seat,
    wl_shm, wl_surface, xdg_popup, xdg_surface, xdg_toplevel, xdg_wm_base, xic_press_drag_v1,
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_feedback_v1, zwp_linux_dmabuf_v1, zxdg_output_v1,
    zxdg_toplevel_decoration_v1,
};

use super::Seen;

fn words(bytes: &[u8]) -> Vec<u32> {
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&w| u32::from_ne_bytes(w)).collect()
}

/// `None` for events no test looks at.
pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::ZwpLinuxDmabufV1 | Iface::ZwpLinuxBufferParamsV1 => dmabuf(iface, opcode, args),
        Iface::ZwpLinuxDmabufFeedbackV1 => feedback(opcode, args),
        Iface::WlDisplay => Some(match wl_display::Event::parse(opcode, args).unwrap() {
            wl_display::Event::DeleteId { id } => Seen::Deleted(id),
            wl_display::Event::Error {
                object_id, code, ..
            } => Seen::Error {
                object: object_id,
                code,
            },
        }),
        Iface::WlRegistry => Some(match wl_registry::Event::parse(opcode, args).unwrap() {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => Seen::Global {
                name,
                interface: interface.to_owned(),
                version,
            },
            wl_registry::Event::GlobalRemove { name } => Seen::GlobalRemoved(name),
        }),
        Iface::WlCallback => {
            wl_callback::Event::parse(opcode, args).unwrap();
            Some(Seen::Done(object))
        }
        Iface::WlSurface => match wl_surface::Event::parse(opcode, args).unwrap() {
            wl_surface::Event::Enter { output } => Some(Seen::Onto {
                surface: object,
                output,
                entered: true,
            }),
            wl_surface::Event::Leave { output } => Some(Seen::Onto {
                surface: object,
                output,
                entered: false,
            }),
            _ => None,
        },
        Iface::ZxdgOutputV1 => match zxdg_output_v1::Event::parse(opcode, args).unwrap() {
            zxdg_output_v1::Event::LogicalPosition { x, y } => Some(Seen::LogicalPosition(x, y)),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                Some(Seen::LogicalSize(width, height))
            }
            _ => None,
        },
        Iface::WlShm => match wl_shm::Event::parse(opcode, args).unwrap() {
            wl_shm::Event::Format { format } => Some(Seen::Format(format)),
        },
        Iface::WlBuffer => {
            wl_buffer::Event::parse(opcode, args).unwrap();
            Some(Seen::Released(object))
        }
        Iface::ExtImageCopyCaptureSessionV1
        | Iface::ExtImageCopyCaptureFrameV1
        | Iface::XicPickV1 => super::capture::parse(iface, object, opcode, args),
        Iface::XicPressDragV1 => Some(
            match xic_press_drag_v1::Event::parse(opcode, args).unwrap() {
                xic_press_drag_v1::Event::Started => Seen::PressDragAnswered(true),
                xic_press_drag_v1::Event::Refused => Seen::PressDragAnswered(false),
            },
        ),
        Iface::ZwpPointerGestureSwipeV1 | Iface::ZwpPointerGesturePinchV1 => {
            super::gestures::parse(iface, object, opcode, args)
        }
        _ => shell(iface, object, opcode, args),
    }
}

fn shell(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::XdgWmBase => match xdg_wm_base::Event::parse(opcode, args).unwrap() {
            xdg_wm_base::Event::Ping { serial } => Some(Seen::Ping(serial)),
        },
        Iface::XdgSurface => match xdg_surface::Event::parse(opcode, args).unwrap() {
            xdg_surface::Event::Configure { serial } => Some(Seen::Configured { object, serial }),
        },
        Iface::XdgToplevel => match xdg_toplevel::Event::parse(opcode, args).unwrap() {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => Some(Seen::Shape {
                object,
                size: (width, height),
                states: words(states),
            }),
            xdg_toplevel::Event::Close => Some(Seen::CloseAsked(object)),
            _ => None,
        },
        Iface::XdgPopup => match xdg_popup::Event::parse(opcode, args).unwrap() {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => Some(Seen::Placed {
                object,
                at: [x, y, width, height],
            }),
            xdg_popup::Event::PopupDone => Some(Seen::PopupDone(object)),
            xdg_popup::Event::Repositioned { token } => Some(Seen::Repositioned(token)),
        },
        Iface::ZxdgToplevelDecorationV1 => {
            match zxdg_toplevel_decoration_v1::Event::parse(opcode, args).unwrap() {
                zxdg_toplevel_decoration_v1::Event::Configure { mode } => {
                    Some(Seen::Decoration(mode))
                }
            }
        }
        _ => input(iface, object, opcode, args),
    }
}

fn input(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::WlSeat => match wl_seat::Event::parse(opcode, args).unwrap() {
            wl_seat::Event::Capabilities { capabilities } => Some(Seen::Capabilities(capabilities)),
            wl_seat::Event::Name { .. } => None,
        },
        Iface::WlKeyboard => match wl_keyboard::Event::parse(opcode, args).unwrap() {
            wl_keyboard::Event::Keymap { format, size, .. } => Some(Seen::Keymap { format, size }),
            wl_keyboard::Event::Enter { surface, .. } => Some(Seen::Entered {
                keyboard: object,
                surface,
            }),
            wl_keyboard::Event::Leave { surface, .. } => Some(Seen::Left {
                keyboard: object,
                surface,
            }),
            wl_keyboard::Event::Key { key, state, .. } => Some(Seen::Key {
                key,
                pressed: state == wl_keyboard::key_state::PRESSED,
            }),
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => Some(Seen::Modifiers([
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            ])),
            wl_keyboard::Event::RepeatInfo { rate, delay } => Some(Seen::Repeat(rate, delay)),
        },
        Iface::ExtBackgroundEffectManagerV1 => {
            let effects::Event::Capabilities { flags } =
                effects::Event::parse(opcode, args).unwrap();
            Some(Seen::Effects(flags))
        }
        Iface::WlOutput => match wl_output::Event::parse(opcode, args).unwrap() {
            wl_output::Event::Mode {
                width,
                height,
                refresh,
                ..
            } => Some(Seen::Mode {
                refresh,
                output: object,
                size: (width, height),
            }),
            wl_output::Event::Geometry { x, y, .. } => Some(Seen::Geometry(x, y)),
            wl_output::Event::Scale { factor } => Some(Seen::OutputScale(factor)),
            _ => None,
        },
        _ => super::input::parse(iface, object, opcode, args),
    }
}

fn dmabuf(iface: Iface, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    use zwp_linux_buffer_params_v1::Event as Params;
    use zwp_linux_dmabuf_v1::Event as Global;
    if iface == Iface::ZwpLinuxBufferParamsV1 {
        return Some(match Params::parse(opcode, args).unwrap() {
            Params::Created { buffer } => Seen::Made(buffer),
            Params::Failed => Seen::PressDragAnswered(false),
        });
    }
    match Global::parse(opcode, args).unwrap() {
        Global::Modifier {
            format,
            modifier_hi,
            modifier_lo,
        } => {
            let modifier = u64::from(modifier_hi) << 32 | u64::from(modifier_lo);
            Some(Seen::Modifier(format, modifier))
        }
        Global::Format { .. } => None,
    }
}

fn feedback(opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    use zwp_linux_dmabuf_feedback_v1::Event;
    Some(match Event::parse(opcode, args).unwrap() {
        Event::FormatTable { fd, size } => {
            let mut bytes = vec![0; size as usize];
            std::fs::File::from(fd)
                .read_exact_at(&mut bytes, 0)
                .unwrap();
            let entries = bytes.as_chunks::<16>().0.iter();
            Seen::Table(
                entries
                    .map(|e| {
                        let format = u32::from_ne_bytes(e[..4].try_into().unwrap());
                        (format, u64::from_ne_bytes(e[8..].try_into().unwrap()))
                    })
                    .collect(),
            )
        }
        Event::MainDevice { device } => {
            Seen::MainDevice(u64::from_ne_bytes(device.try_into().unwrap()))
        }
        Event::TrancheFormats { indices } => {
            let indices = indices.as_chunks::<2>().0.iter();
            Seen::Tranche(indices.map(|&i| u16::from_ne_bytes(i)).collect())
        }
        Event::Done => Seen::FeedbackDone,
        _ => return None,
    })
}
