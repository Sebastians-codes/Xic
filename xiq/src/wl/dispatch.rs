//! Wayland protocol plumbing: `Dispatch` implementations that translate
//! compositor events into state changes on [`AppState`].
//!
//! This is the only module (besides `main`) that names protocol event enums.
//! It keeps no logic of its own beyond decoding events.

use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{self, ZwpRelativePointerV1};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};

use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};

use crate::app::{unsid, AppState, Kind, Out};
use crate::services::compositor::xic;
use crate::wl::shm::BufKey;

/// Clamp an advertised global version to what our generated bindings know.
fn bindable_ver<T: Proxy>(advertised: u32) -> u32 {
    advertised.min(T::interface().version)
}

impl AppState {
    /// React to a registry global advertisement (startup and hotplug).
    pub fn on_global(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        iface: &str,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        match iface {
            xic::GLOBAL => self.backend = Some(Box::new(xic::Xic::bind(registry, name, version, qh, xic::saved::Saved::load(self.xic_store.clone())))),
            "wl_compositor" => {
                self.comp = Some(registry.bind(name, bindable_ver::<WlCompositor>(version), qh, ()));
            }
            "wl_shm" => {
                self.shm = Some(registry.bind(name, bindable_ver::<WlShm>(version), qh, ()));
            }
            "zwlr_layer_shell_v1" => {
                self.layer_shell =
                    Some(registry.bind(name, bindable_ver::<ZwlrLayerShellV1>(version), qh, ()));
            }
            "ext_background_effect_manager_v1" => {
                self.blur_mgr = Some(registry.bind(name, 1, qh, ()));
            }
            "wp_alpha_modifier_v1" => {
                self.fade_mgr = Some(registry.bind(name, 1, qh, ()));
            }
            "zwp_relative_pointer_manager_v1" => {
                self.rel_mgr = Some(registry.bind(name, 1, qh, ()));
            }
            "wl_seat" => {
                self.seat = Some(registry.bind(name, bindable_ver::<WlSeat>(version), qh, ()));
                self.setup_idle(qh);
            }
            "wl_data_device_manager" => {
                // Version 3: a drag says what it may be.
                self.xlip.manager = Some(registry.bind(name, version.min(3), qh, ()));
            }
            "ext_data_control_manager_v1" => {
                self.xlip.clipboard = Some(registry.bind(name, 1, qh, ()));
            }
            "zwlr_output_power_manager_v1" => {
                let there = self.outs.iter().filter(|o| !o.gone).map(|o| (o.global, &o.output));
                self.power.found(registry.bind(name, 1, qh, ()), there, qh);
            }
            "ext_idle_notifier_v1" => {
                self.idle_mgr = Some(registry.bind(name, 1, qh, ()));
                self.setup_idle(qh);
            }
            "zxdg_output_manager_v1" => {
                let places: ZxdgOutputManagerV1 = registry.bind(name, bindable_ver::<ZxdgOutputManagerV1>(version), qh, ());
                for (i, o) in self.outs.iter_mut().enumerate().filter(|(_, o)| !o.gone) {
                    o.places = Some(places.get_xdg_output(&o.output, qh, i as u32));
                }
                self.places = Some(places);
            }
            "wl_output" => {
                let idx = self.outs.len();
                let output: WlOutput =
                    registry.bind(name, bindable_ver::<WlOutput>(version), qh, idx as u32);
                self.power.add(name, &output, qh);
                let mut out = Out::new(output);
                out.global = name;
                out.places = self.places.as_ref().map(|p| p.get_xdg_output(&out.output, qh, idx as u32));
                self.outs.push(out);
            }
            _ => {}
        }
        self.setup_surfaces(qh);
    }

    /// A monitor was unplugged: tear down every surface on it and leave the
    /// slot in place (indices are surface ids and are held by hover, drag
    /// and launcher state), marked gone so nothing is created there again.
    pub fn on_output_removed(&mut self, name: u32) {
        let Some(i) = self.outs.iter().position(|o| o.global == name && !o.gone) else { return };
        let o = &mut self.outs[i];
        o.gone = true;
        self.power.remove(name);
        let surfs = std::iter::once(&mut o.bar).chain(o.drops.iter_mut().map(|d| &mut d.surf));
        for s in surfs {
            // Destroy the role object before its wl_surface.
            if let Some(layer) = s.layer.take() {
                layer.destroy();
            }
            if let Some(surface) = s.surface.take() {
                surface.destroy();
            }
            s.reset();
        }
        if let Some(places) = o.places.take() {
            places.destroy();
        }
        if o.output.version() >= 3 {
            o.output.release();
        }
        if self.l_out == Some(i) {
            self.l_out = None;
        }
        if self.active_out == i {
            self.active_out = self.outs.iter().position(|o| !o.gone).unwrap_or(0);
            self.redraw_all();
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for AppState {
    fn event(
        state: &mut Self,
        proxy: &WlRegistry,
        event: <WlRegistry as Proxy>::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } => {
                state.on_global(proxy, name, &interface, version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.on_output_removed(name);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlOutput,
        event: <WlOutput as Proxy>::Event,
        data: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let Some(out) = state.outs.get_mut(*data as usize) else { return };
        match event {
            wl_output::Event::Mode { flags, width, height, refresh } => {
                // `Mode` is sent for every supported mode; only the current
                // one matters. It is just a fallback — the full-width layer
                // Configure is authoritative for the logical width.
                let current = matches!(flags, WEnum::Value(f) if f.contains(wl_output::Mode::Current));
                if current {
                    out.geom_w = width.max(0) as u32;
                    out.geom_h = height.max(0) as u32;
                    out.rate = refresh;
                }
            }
            wl_output::Event::Geometry { model, .. } => out.model = model.trim().to_string(),
            wl_output::Event::Description { description } => out.identity = description,
            wl_output::Event::Name { name } => {
                out.name = name;
                out.dirty_all(); // widgets are per monitor (by name)
                state.scale_for_name(*data as usize);
            }
            wl_output::Event::Done => out.output_changed(),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for AppState {
    fn event(state: &mut Self, _: &ZxdgOutputV1, event: zxdg_output_v1::Event, data: &u32, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => state.screen_lies(*data as usize, Some((x, y)), None),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                state.screen_lies(*data as usize, None, Some((width.max(0) as u32, height.max(0) as u32)));
            }
            // (Its name and what it is come from the output itself.)
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u32> for AppState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrLayerSurfaceV1,
        event: <ZwlrLayerSurfaceV1 as Proxy>::Event,
        data: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // User data is the surface id: output index + surface kind.
        let (idx, kind) = unsid(*data);
        let panel = kind != Kind::Bar;
        let Some(out) = state.outs.get_mut(idx) else { return };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                proxy.ack_configure(serial);
                if !panel {
                    out.bar_configured(width);
                }
                let s = if kind == Kind::Wall { 1.0 } else { out.ui_scale() };
                let fallback_w = if panel { 0 } else { out.geom_w };
                let w = if width > 0 { width } else { fallback_w };
                let h = if height > 0 { height } else if panel { 0 } else { crate::app::up(out.surface_h(), s) };
                if w == 0 || h == 0 {
                    return; // wait for geometry
                }
                // Size change forces a full redraw (buffers reallocate).
                let surf = out.surf_mut(kind);
                surf.awaiting_conf = false;
                surf.scale = s;
                // (The same size again asks for the previews to be drawn anew:
                // xic keeps them out of captures until they are, once a window
                // that is hidden from those is gone from them.)
                if surf.conf_px != Some((w, h)) || kind == Kind::Previews {
                    surf.resized(w, h);
                }
            }
            zwlr_layer_surface_v1::Event::Closed => out.surf_mut(kind).reset(),
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, u32> for AppState {
    fn event(
        _state: &mut Self,
        _proxy: &WlSurface,
        _event: <WlSurface as Proxy>::Event,
        _data: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlBuffer, BufKey> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlBuffer,
        event: <WlBuffer as Proxy>::Event,
        data: &BufKey,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            // Mark the slot reusable. Do NOT force a redraw here: that would
            // spin release->commit->release at the compositor's frame rate.
            let (idx, kind) = unsid(data.surf);
            if let Some(o) = state.outs.get_mut(idx) {
                if let Some(b) = o.surf_mut(kind).buffers.as_mut() {
                    b.mark_free(data.slot);
                }
            }
        }
    }
}

impl Dispatch<WlCallback, u32> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlCallback,
        _event: <WlCallback as Proxy>::Event,
        data: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let (idx, kind) = unsid(*data);
        if let Some(o) = state.outs.get_mut(idx) {
            o.surf_mut(kind).frame_cb = None;
        }
    }
}

/// A widget move has been applied by the compositor (see `MoveSync`).
impl Dispatch<WlCallback, crate::app::MoveSync> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlCallback,
        _event: <WlCallback as Proxy>::Event,
        data: &crate::app::MoveSync,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let (idx, kind) = unsid(data.sid);
        if let Some(o) = state.outs.get_mut(idx) {
            o.drop_mut(kind).applied = Some(data.pos);
        }
    }
}

impl Dispatch<WlSeat, ()> for AppState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: <WlSeat as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(cap) } = event {
            if cap.contains(wl_seat::Capability::Pointer) {
                state.wl_pointer = Some(seat.get_pointer(qh, ()));
            }
            if cap.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlKeyboard,
        event: <WlKeyboard as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // We get the keyboard on the panels that ask for it while they are
        // open. Most keep it; xlip and the soundboard have it only while
        // the user works in them.
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                state.keyboard.set_keymap(fd, size);
            }
            wl_keyboard::Event::Enter { surface, .. } => state.keyboard_entered(surface.data::<u32>().copied()),
            wl_keyboard::Event::Key { key, state: WEnum::Value(ks), .. } => match ks {
                wl_keyboard::KeyState::Pressed => {
                    // A page capturing the keyboard (Keybinds recording) takes
                    // the raw key as a combo; else it goes to the launcher path.
                    if !state.settings_key_raw(key) && !state.xlip_key_raw(key) && !state.xsboard_key_raw(key) {
                        if let Some(k) = state.keyboard.press(key) {
                            state.on_key(k);
                        }
                    }
                }
                wl_keyboard::KeyState::Released => state.keyboard.release(key),
                _ => {}
            },
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.keyboard.set_modifiers(mods_depressed, mods_latched, mods_locked, group);
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => state.keyboard.set_repeat(rate, delay),
            wl_keyboard::Event::Leave { .. } => state.keyboard_left(),
            _ => {}
        }
    }
}

/// Which effects the compositor offers (we only use blur).
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for AppState {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: <ExtBackgroundEffectManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.blur_ok = flags.into_result().is_ok_and(|f| f.contains(ext_background_effect_manager_v1::Capability::Blur));
            eprintln!("xiq: compositor blur {}", if state.blur_ok { "available" } else { "unavailable" });
            crate::config::set_blur_offered(state.blur().is_some());
            state.rebackground();
        }
    }
}

impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for AppState {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectSurfaceV1,
        _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZxdgOutputManagerV1, ()> for AppState {
    fn event(_: &mut Self, _: &ZxdgOutputManagerV1, _: <ZxdgOutputManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwpRelativePointerManagerV1, ()> for AppState {
    fn event(
        _: &mut Self,
        _: &ZwpRelativePointerManagerV1,
        _: <ZwpRelativePointerManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Pointer motion as deltas (only while dragging a widget): independent of
/// where the compositor has the surface, so moving it can't feed back.
impl Dispatch<ZwpRelativePointerV1, ()> for AppState {
    fn event(
        state: &mut Self,
        _: &ZwpRelativePointerV1,
        event: <ZwpRelativePointerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event {
            state.on_relative_motion(dx, dy);
        }
    }
}

impl Dispatch<WlPointer, ()> for AppState {
    fn event(
        state: &mut Self,
        _proxy: &WlPointer,
        event: <WlPointer as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // We only receive enter/leave for our own surfaces (and only inside
        // their input regions). Surfaces carry their id (`app::sid`: output
        // index + surface kind) as user data.
        match event {
            wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } => {
                if let Some(&id) = surface.data::<u32>() {
                    state.on_enter(id, surface_x, surface_y);
                }
            }
            wl_pointer::Event::Leave { surface, .. } => state.on_leave(surface.data::<u32>().copied()),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => state.on_motion(surface_x, surface_y),
            wl_pointer::Event::Button { button, state: WEnum::Value(bs), serial, .. } => {
                state.press_serial = serial;
                // linux/input-event-codes.h
                const BTN_LEFT: u32 = 0x110;
                const BTN_RIGHT: u32 = 0x111;
                const BTN_MIDDLE: u32 = 0x112;
                if !matches!(button, BTN_LEFT | BTN_RIGHT | BTN_MIDDLE) {
                    return;
                }
                match bs {
                    wl_pointer::ButtonState::Pressed => state.on_press(button == BTN_LEFT),
                    wl_pointer::ButtonState::Released => state.on_release(),
                    _ => {}
                }
            }
            // (Said before the scrolling itself.)
            wl_pointer::Event::AxisSource { axis_source: WEnum::Value(by) } => state.by_fingers = by == wl_pointer::AxisSource::Finger,
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } => match axis {
                wl_pointer::Axis::VerticalScroll => state.on_scroll(value),
                wl_pointer::Axis::HorizontalScroll => state.on_scroll_sideways(value),
                _ => {}
            },
            _ => {}
        }
    }
}

// Ignored event sources.
impl Dispatch<WlShm, ()> for AppState {
    fn event(_: &mut Self, _: &WlShm, _: <WlShm as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlCompositor, ()> for AppState {
    fn event(_: &mut Self, _: &WlCompositor, _: <WlCompositor as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrLayerShellV1, ()> for AppState {
    fn event(_: &mut Self, _: &ZwlrLayerShellV1, _: <ZwlrLayerShellV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlRegion, ()> for AppState {
    fn event(_: &mut Self, _: &WlRegion, _: <WlRegion as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WlShmPool, ()> for AppState {
    fn event(_: &mut Self, _: &WlShmPool, _: <WlShmPool as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
