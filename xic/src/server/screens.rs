//! Telling clients about monitors and keyboards.

use std::os::fd::OwnedFd;

use wire::proto::{Iface, wl_output, wl_registry, zxdg_output_v1};

use super::outputs::Change;
use super::{ClientId, Cx, Data, Fault, OutputInfo, Server};
use crate::surface::shm::Memory;

/// The `wl_output` version served.
pub const OUTPUT_VERSION: u32 = 4;

impl Cx<'_> {
    /// Everything about the monitor behind a bound `wl_output`.
    pub fn describe_output(&mut self, object: u32, global: u32) -> Result<(), Fault> {
        let Some(info) = self.shared.outputs.get(global).map(|o| o.info.clone()) else {
            return Ok(());
        };
        let version = self.objects.get(object).map_or(1, |o| o.version);
        self.send(object, |out| {
            let (x, y) = info.position;
            // Unknown physical size, subpixel layout and no rotation.
            wl_output::ev::geometry(out, object, x, y, 0, 0, 0, &info.make, &info.model, 0)?;
            let current = wl_output::mode::CURRENT | wl_output::mode::PREFERRED;
            let (width, height) = info.window;
            wl_output::ev::mode(out, object, current, width, height, info.refresh)?;
            if version >= 2 {
                // Whole: a client that knows no fractions draws larger.
                let whole = info.scale.div_ceil(120);
                wl_output::ev::scale(out, object, i32::try_from(whole).unwrap_or(1))?;
            }
            if version >= 4 {
                wl_output::ev::name(out, object, &info.name)?;
                wl_output::ev::description(out, object, &info.identity())?;
            }
            if version >= 2 {
                wl_output::ev::done(out, object)?;
            }
            Ok(())
        })
    }

    /// Announces or withdraws an output on each of the client's registries.
    fn announce_output(&mut self, global: u32, there: bool) -> Result<(), Fault> {
        for object in self.registries_told() {
            self.send(object, |out| match there {
                true => {
                    let name = Iface::WlOutput.name();
                    wl_registry::ev::global(out, object, global, name, OUTPUT_VERSION)
                }
                false => wl_registry::ev::global_remove(out, object, global),
            })?;
        }
        Ok(())
    }

    /// The registries that hear of outputs: all, or of very many the first
    /// and the last. A client that has so many forgot most of them, and to
    /// tell each would be more than it can be sent.
    fn registries_told(&self) -> Vec<u32> {
        const EACH_END: usize = 64;
        let objects = self.objects.iter();
        let registries = objects.filter(|(_, o)| o.iface == Iface::WlRegistry);
        let mut told: Vec<_> = registries.map(|(object, _)| object).collect();
        if told.len() > 2 * EACH_END {
            told.drain(EACH_END..told.len() - EACH_END);
        }
        told
    }

    /// Everything about a monitor behind a new `zxdg_output_v1`, made for
    /// the `wl_output` object `of`.
    pub fn introduce_xdg_output(&mut self, object: u32, global: u32, of: u32) -> Result<(), Fault> {
        let Some(info) = self.shared.outputs.get(global).map(|o| o.info.clone()) else {
            return Ok(());
        };
        let version = self.objects.get(object).map_or(1, |o| o.version);
        if version >= 2 {
            self.send(object, |out| {
                zxdg_output_v1::ev::name(out, object, &info.name)?;
                zxdg_output_v1::ev::description(out, object, &info.identity())
            })?;
        }
        self.place_xdg_output(object, global)?;
        // From version 3 on `wl_output.done` ends what belongs together.
        let done = self.objects.get(of).is_some_and(|o| o.version >= 2);
        match version {
            ..3 => Ok(()),
            _ if done => self.send(of, |out| wl_output::ev::done(out, of)),
            _ => Ok(()),
        }
    }

    fn place_xdg_output(&mut self, object: u32, global: u32) -> Result<(), Fault> {
        let Some(info) = self.shared.outputs.get(global).map(|o| o.info.clone()) else {
            return Ok(());
        };
        let version = self.objects.get(object).map_or(1, |o| o.version);
        self.send(object, |out| {
            let ((x, y), (w, h)) = (info.position, info.size);
            zxdg_output_v1::ev::logical_position(out, object, x, y)?;
            zxdg_output_v1::ev::logical_size(out, object, w, h)?;
            match version {
                ..3 => zxdg_output_v1::ev::done(out, object),
                _ => Ok(()),
            }
        })
    }

    fn redescribe(&mut self, global: u32) -> Result<(), Fault> {
        // First what the `wl_output.done` below ends too.
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if matches!(self.resources.data(object), Data::XdgOutput(g) if *g == global) {
                self.place_xdg_output(object, global)?;
            }
        }
        let mut last = 0;
        while let Some(object) = self.resources.after(last) {
            last = object;
            if matches!(self.resources.data(object), Data::Output(g) if *g == global) {
                self.describe_output(object, global)?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// A client shrank the memory it was showing: it goes.
    pub(super) fn memory_gone(&mut self, id: ClientId) {
        self.on_client(id, |_| {
            Err(Fault::protocol(
                super::DISPLAY,
                wire::proto::wl_display::error::NO_MEMORY,
                "the pool's memory is gone",
            ))
        });
    }

    pub(super) fn each_client(&mut self, act: impl Fn(&mut Cx<'_>) -> Result<(), Fault>) {
        for index in 0..self.clients.capacity() {
            if let Some(id) = self.clients.handle_at(index) {
                self.on_client(id, &act);
            }
        }
    }

    /// A monitor appeared or changed.
    pub fn set_output(&mut self, info: OutputInfo) {
        self.set_outputs([info]);
    }

    /// Monitors appeared or changed together: those who arrange them hear of
    /// it as one change.
    pub fn set_outputs(&mut self, infos: impl IntoIterator<Item = OutputInfo>) {
        for info in infos {
            self.change_output(info);
        }
        self.tell_managers();
    }

    fn change_output(&mut self, info: OutputInfo) {
        match self.shared.outputs.set(info) {
            Change::None => {}
            Change::Added(global) => self.each_client(|cx| cx.announce_output(global, true)),
            Change::Updated(global) => self.each_client(|cx| {
                cx.redescribe(global)?;
                cx.resize_lock_surfaces(global)
            }),
        }
    }

    pub fn remove_output(&mut self, name: &str) {
        if let Some(global) = self.shared.outputs.remove(name) {
            self.each_client(|cx| cx.announce_output(global, false));
            self.shared.changed = true;
            self.tell_managers();
        }
    }

    /// Removes every monitor `keep` does not know by its name.
    pub fn retain_outputs(&mut self, keep: impl Fn(&str) -> bool) {
        loop {
            let all = self.shared.outputs.iter();
            let gone = all.map(|o| &o.info.name).find(|n| !keep(n)).cloned();
            let Some(gone) = gone else {
                let there = &self.shared.outputs;
                self.shared
                    .clocks
                    .retain(|global| there.get(global).is_some());
                return;
            };
            self.remove_output(&gone);
        }
    }

    /// The registry name of the monitor of this connector.
    pub fn output_global(&self, name: &str) -> Option<u32> {
        self.shared.outputs.named(name).map(|o| o.global)
    }

    /// Says which monitor has the keyboard's focus.
    pub fn focus_output(&mut self, name: Option<&str>) {
        self.shared.focused_output = name.and_then(|n| self.output_global(n));
    }

    /// The keymap new keyboards get, as a backend provides it.
    pub fn set_keymap(&mut self, keymap: OwnedFd, size: u32) {
        self.shared.keymap = Some((keymap.into(), size));
        self.each_client(|cx| {
            cx.each(
                |d| matches!(d, Data::Keyboard),
                |cx, object, _| crate::handlers::wl_seat::keymap(cx, object),
            )
        });
    }

    /// Reads a client's buffer as whatever displays it would. A client whose
    /// memory has gone is told so and dropped.
    pub fn read_buffer(&mut self, id: ClientId, buffer: u32, into: &mut Vec<u8>) -> bool {
        let mut read = false;
        self.on_client(id, |cx| {
            cx.read_buffer(buffer, into)?;
            read = true;
            Ok(())
        });
        read
    }
}

impl Cx<'_> {
    fn read_buffer(&mut self, buffer: u32, into: &mut Vec<u8>) -> Result<(), Fault> {
        let found = self.resources.buffer(buffer);
        let layout = found.and_then(|b| self.resources.shm.buffer(b));
        let found = layout.and_then(|b| match b.memory {
            Memory::Pool(pool) => Some((b.layout, pool)),
            Memory::Dmabuf(_) | Memory::Pixel(_) => None,
        });
        let Some((layout, pool)) = found else {
            return Err(Fault::invalid_object(buffer, "not a shared memory buffer"));
        };
        // Checked when the buffer was made, and pools never shrink here.
        into.resize(layout.stride as usize * layout.height as usize, 0);
        let pool = self.resources.shm.pool_mut(pool);
        let read = pool.map(|p| p.mapping.read(layout.offset as usize, into));
        match read {
            Some(Ok(())) => Ok(()),
            _ => Err(Fault::protocol(
                buffer,
                wire::proto::wl_shm::error::INVALID_FD,
                "the pool's memory is gone",
            )),
        }
    }
}
