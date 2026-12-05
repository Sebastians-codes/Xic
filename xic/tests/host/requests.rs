//! What the fake host does with each request.

use super::*;

impl Host {
    pub(super) fn take(
        &mut self,
        iface: Iface,
        id: u32,
        opcode: u16,
        args: &mut wire::codec::Args<'_, '_>,
        replies: &mut VecDeque<Reply>,
    ) -> Result<(), Error> {
        match iface {
            Iface::WlDisplay => match wl_display::Request::parse(opcode, args)? {
                wl_display::Request::Sync { callback } => {
                    self.add(callback, Iface::WlCallback);
                    replies.push_back(Reply::Done(callback));
                }
                wl_display::Request::GetRegistry { registry } => {
                    self.add(registry, Iface::WlRegistry);
                    replies.push_back(Reply::Globals(registry));
                }
            },
            Iface::WlRegistry => {
                let wl_registry::Request::Bind { name, id: new } =
                    wl_registry::Request::parse(opcode, args)?;
                let global = (name as usize).checked_sub(1);
                let display = (name == PRESENTATION && self.display.refresh.is_some())
                    .then_some((Iface::WpPresentation, 1));
                let found = global.and_then(|at| GLOBALS.get(at)).copied();
                let Some((iface, newest)) = found.or(display) else {
                    self.rules.violate(id, 0, format!("no global {name}"));
                    return Ok(());
                };
                let offered = 1..=newest.min(iface.version());
                if new.interface != iface.name() || !offered.contains(&new.version) {
                    let why = format!("cannot bind {} {}", new.interface, new.version);
                    self.rules.violate(id, 0, why);
                    return Ok(());
                }
                self.rules.making = new.version;
                self.add(new.id, iface);
                self.seen.bound.push((iface.name(), new.version));
                if iface == Iface::XdgWmBase {
                    self.wm_base = new.id;
                }
                if iface == Iface::WlSeat {
                    replies.push_back(Reply::Seat(new.id));
                }
                if iface == Iface::WpPresentation {
                    replies.push_back(Reply::Clock(new.id));
                }
            }
            Iface::WlCompositor => {
                let request = wl_compositor::Request::parse(opcode, args)?;
                let wl_compositor::Request::CreateSurface { id } = request else {
                    panic!("regions are not used");
                };
                // A later one is the cursor's.
                if self.surface == 0 {
                    self.surface = id;
                }
                self.add(id, Iface::WlSurface);
            }
            Iface::WlSurface if id == self.surface => {
                self.surface_request(opcode, args, replies)?;
            }
            Iface::WlSurface => match wl_surface::Request::parse(opcode, args)? {
                wl_surface::Request::Attach { buffer, .. } => {
                    self.attached_elsewhere.push((id, buffer));
                }
                wl_surface::Request::Offset { x, y } => self.offsets.push((id, x, y)),
                _ => {}
            },
            Iface::WlDataDeviceManager
            | Iface::WlDataSource
            | Iface::WlDataDevice
            | Iface::WlDataOffer
            | Iface::WlPointer => self.sharing_request(iface, id, opcode, args)?,
            Iface::ZwpPointerConstraintsV1
            | Iface::ZwpLockedPointerV1
            | Iface::ZwpConfinedPointerV1
            | Iface::ZwpRelativePointerManagerV1
            | Iface::ZwpKeyboardShortcutsInhibitManagerV1
            | Iface::ZwpKeyboardShortcutsInhibitorV1 => self.holds_request(iface, opcode, args)?,
            Iface::XdgWmBase | Iface::XdgSurface | Iface::XdgToplevel => {
                self.shell_request(iface, id, opcode, args)?;
            }
            Iface::WpPresentation => self.presentation_request(opcode, args)?,
            Iface::WlShm | Iface::WlShmPool | Iface::WlBuffer => {
                self.memory_request(iface, opcode, args)?;
            }
            _ => self.input_request(iface, opcode, args)?,
        }
        Ok(())
    }

    fn surface_request(
        &mut self,
        opcode: u16,
        args: &mut wire::codec::Args<'_, '_>,
        replies: &mut VecDeque<Reply>,
    ) -> Result<(), Error> {
        match wl_surface::Request::parse(opcode, args)? {
            wl_surface::Request::Attach { buffer, .. } => self.attached = buffer,
            wl_surface::Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => self.damage.push([x, y, width, height]),
            wl_surface::Request::Frame { callback } => {
                self.add(callback, Iface::WlCallback);
                self.seen.frame_requests += 1;
                self.seen.callbacks.push(callback);
            }
            wl_surface::Request::Commit if !self.configured => {
                self.configured = true;
                replies.push_back(Reply::Configure);
            }
            wl_surface::Request::Commit => {
                assert!(!self.seen.acked.is_empty(), "a frame before the ack");
                let damage = std::mem::take(&mut self.damage);
                match self.attached.take() {
                    Some(buffer) => {
                        self.committed();
                        self.seen.frames.push((buffer, damage));
                        replies.push_back(Reply::Shown);
                    }
                    None => self.seen.bare_commits += 1,
                }
            }
            // A test of the rules alone sends whatever it likes.
            _ if self.lenient => {}
            other => panic!("unexpected {other:?}"),
        }
        Ok(())
    }

    fn shell_request(
        &mut self,
        iface: Iface,
        id: u32,
        opcode: u16,
        args: &mut wire::codec::Args<'_, '_>,
    ) -> Result<(), Error> {
        match iface {
            Iface::XdgWmBase => match xdg_wm_base::Request::parse(opcode, args)? {
                xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                    assert_eq!(surface, self.surface);
                    self.shell = id;
                    self.add(id, Iface::XdgSurface);
                }
                xdg_wm_base::Request::Pong { serial } => self.seen.pongs.push(serial),
                other => panic!("unexpected {other:?}"),
            },
            Iface::XdgSurface => match xdg_surface::Request::parse(opcode, args)? {
                xdg_surface::Request::GetToplevel { id } => {
                    self.toplevel = id;
                    self.add(id, Iface::XdgToplevel);
                }
                xdg_surface::Request::AckConfigure { serial } => self.seen.acked.push(serial),
                other => panic!("unexpected {other:?} on @{id}"),
            },
            _ => match xdg_toplevel::Request::parse(opcode, args)? {
                xdg_toplevel::Request::SetTitle { title } => self.seen.title = title.to_owned(),
                xdg_toplevel::Request::SetAppId { .. } => {}
                other => panic!("unexpected {other:?}"),
            },
        }
        Ok(())
    }

    fn memory_request(
        &mut self,
        iface: Iface,
        opcode: u16,
        args: &mut wire::codec::Args<'_, '_>,
    ) -> Result<(), Error> {
        match iface {
            Iface::WlShm => match wl_shm::Request::parse(opcode, args)? {
                wl_shm::Request::CreatePool { id, fd, .. } => {
                    self.pool = Some(File::from(fd));
                    self.add(id, Iface::WlShmPool);
                }
                other => panic!("unexpected {other:?}"),
            },
            Iface::WlShmPool => match wl_shm_pool::Request::parse(opcode, args)? {
                wl_shm_pool::Request::CreateBuffer {
                    id,
                    offset,
                    width,
                    height,
                    stride,
                    ..
                } => {
                    assert_eq!(stride, width * 4);
                    self.add(id, Iface::WlBuffer);
                    let buffer = Buffer {
                        offset,
                        width,
                        height,
                    };
                    self.buffers.push((id, buffer));
                }
                wl_shm_pool::Request::Destroy => {}
                other => panic!("unexpected {other:?}"),
            },
            _ => {
                wl_buffer::Request::parse(opcode, args)?;
            }
        }
        Ok(())
    }

    /// The seat, its devices, decorations and cursor shapes.
    fn input_request(
        &mut self,
        iface: Iface,
        opcode: u16,
        args: &mut wire::codec::Args<'_, '_>,
    ) -> Result<(), Error> {
        match iface {
            Iface::WlSeat => match wl_seat::Request::parse(opcode, args)? {
                wl_seat::Request::GetKeyboard { id } => {
                    self.keyboard = id;
                    self.add(id, Iface::WlKeyboard);
                }
                wl_seat::Request::GetPointer { id } => {
                    self.pointer = id;
                    self.add(id, Iface::WlPointer);
                }
                other => panic!("unexpected {other:?}"),
            },
            Iface::ZxdgDecorationManagerV1 => {
                use zxdg_decoration_manager_v1::Request as R;
                let R::GetToplevelDecoration { id, .. } = R::parse(opcode, args)? else {
                    panic!("destroyed the decoration manager");
                };
                self.add(id, Iface::ZxdgToplevelDecorationV1);
            }
            Iface::ZxdgToplevelDecorationV1 => {
                use zxdg_toplevel_decoration_v1::Request as R;
                if let R::SetMode { mode } = R::parse(opcode, args)? {
                    let wanted = zxdg_toplevel_decoration_v1::mode::SERVER_SIDE;
                    self.seen.server_side_decoration = mode == wanted;
                }
            }
            Iface::WpCursorShapeManagerV1 => {
                use wp_cursor_shape_manager_v1::Request as R;
                let R::GetPointer {
                    cursor_shape_device,
                    ..
                } = R::parse(opcode, args)?
                else {
                    panic!("unexpected cursor request");
                };
                self.add(cursor_shape_device, Iface::WpCursorShapeDeviceV1);
            }
            Iface::WpCursorShapeDeviceV1 => {
                use wp_cursor_shape_device_v1::Request as R;
                if let R::SetShape { shape, .. } = R::parse(opcode, args)? {
                    self.seen.cursor_shape = Some(shape);
                }
            }
            other => panic!("request to {}", other.name()),
        }
        Ok(())
    }
}
