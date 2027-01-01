//! Application state and render orchestration.
//!
//! Owns the Wayland objects (outputs, surfaces, buffers) and the pure
//! [`BarModel`]. Each frame it turns the model into a scene-graph tree via the
//! builder DSL, lays it out to a display list, and rasterizes it with the CPU
//! renderer. The event loop and `Dispatch` impls feed changes in; `render`
//! pushes frames out.
//!
//! Every output has three layer surfaces: the notch bar, and two droplet
//! panels (Droplet.qml) that unroll below it — now playing (left of the
//! clock) and the calendar (right of it). All share [`Surf`] (buffers, frame
//! pacing, input region).

use std::time::{Duration, Instant};

use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::QueueHandle;

use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1::ZxdgOutputManagerV1, zxdg_output_v1::ZxdgOutputV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use crate::services::compositor::Backend;
use crate::services::nightlight::Told;
use crate::model::{BarModel, Change, Target};
use crate::ui::render::fb::{Buf, Rect};
use crate::ui::render::font::{Family, FontSet};
use crate::config as N;
use crate::wl::shm::ShmBuffers;
pub use crate::widgets::W;


mod control;
mod launcher;
mod input;
mod render;
mod screen;
pub mod stand;
mod surface;
mod sys;
mod password;
mod pairing;
mod popups;
mod heart;
mod equalizer;
mod previews;
mod fullbar;
mod wdata;
mod sources;
mod needs;
pub use sources::Src;
#[cfg(test)]
pub fn wdata_for_preview() -> wdata::WData {
    wdata::WData::default()
}
#[cfg(test)]
pub fn local_clock_for_preview() -> crate::widgets::Clock {
    wdata::local_clock()
}
mod widget;
mod menu;
pub(crate) mod picker;
pub(crate) mod idle;
pub mod power;
mod session;
mod recording;
mod notifs;
mod wallpaper;
mod carousel;
mod fold;
mod passing;
mod veil;
mod xlip;
mod xsboard;
mod page;
mod files;
mod standing;
mod titles;
mod titlebars;
mod dock;
pub use dock::more::GAMES;
pub mod scale;
mod settings;

pub use crate::bar::notch::*;
pub use scale::{BAR_STYLES, STYLE_COMPACT, STYLE_CURVED, STYLE_FLOAT, STYLE_FULL, STYLE_ISLANDS, STYLE_NOTCH, STYLE_TABS};
pub use input::*;
pub use surface::*;

/// After a local change, skip volume polls this long so a stale read can't
/// snap the slider back while `wpctl` is still applying it.
const POLL_HOLD: Duration = Duration::from_millis(1500);
#[derive(Default)]
pub struct AppState {
    pub fonts: Option<FontSet>,
    pub shm: Option<WlShm>,
    pub comp: Option<WlCompositor>,
    pub layer_shell: Option<ZwlrLayerShellV1>,
    pub seat: Option<wayland_client::protocol::wl_seat::WlSeat>,
    /// Idle notifications (lock / screens off) and their settings.
    /// Switches the screens on and off.
    pub power: std::sync::Arc<power::Power>,
    pub idle_mgr: Option<wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1>,
    pub idle_notes: Vec<wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::ExtIdleNotificationV1>,
    pub idle_prefs: idle::IdlePrefs,
    pub display: Option<wayland_client::protocol::wl_display::WlDisplay>,
    pub wl_pointer: Option<wayland_client::protocol::wl_pointer::WlPointer>,
    pub rel_mgr: Option<wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    /// Compositor blur behind our surfaces (ext-background-effect), and
    /// whether it currently offers blur.
    pub blur_mgr: Option<wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
    pub blur_ok: bool,
    /// Shows surfaces fainter as a whole, where the compositor can (see
    /// `veil`).
    pub fade_mgr: Option<wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1>,
    /// Relative pointer, alive only during a widget drag.
    rel_ptr: Option<wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1>,
    /// Queue handle (to create the relative pointer when a drag starts).
    pub qh: Option<QueueHandle<AppState>>,
    pub outs: Vec<Out>,
    pub model: BarModel,
    /// 0 = collapsed (only the bump tab shows), 1 = expanded (bar flush at top).
    /// Reveal of the active output's bar (`active_out`).
    pub reveal: crate::ui::anim::Anim,
    /// The output whose bar and panels follow the pointer.
    pub active_out: usize,
    /// The previously active output's bar, collapsing.
    fading: Option<(usize, crate::ui::anim::Anim)>,
    /// Live workspace/title source (niri or Hyprland), if one was detected.
    pub backend: Option<Box<dyn Backend>>,
    /// Where what is changed on the xic page is saved.
    pub xic_store: Option<std::path::PathBuf>,
    pub pointer: Option<Ptr>,
    pub drag: Option<Drag>,
    scroll_acc: f64,
    /// What scrolls now is a touchpad, not a wheel.
    pub by_fingers: bool,
    /// Command worker for wpctl/brightnessctl/playerctl.
    pub runner: Option<crate::services::Runner>,
    pub backlight: Option<std::path::PathBuf>,
    hold_until: Option<Instant>,
    ticks: u32,
    /// Native MPRIS client (session D-Bus), if a session bus exists.
    pub mpris: Option<crate::services::mpris::Mpris>,
    /// Volume change events (`pactl subscribe`); `None` -> poll every 2 s.
    pub vol_events: Option<crate::services::VolumeEvents>,
    /// Backlight change notifications; `None` -> poll every 2 s.
    pub backlight_watch: Option<crate::services::BacklightWatch>,
    /// A local change's hold window ended: re-read once to confirm.
    resync_pending: bool,
    /// `xiq bar open`: hold the bar open regardless of the pointer.
    pub pinned: bool,
    /// 0 = droplet retracted, 1 = hanging fully out (springs on play/pause).
    pub drop_reveal: crate::ui::anim::Anim,
    /// Droplet width in px (animates on track change).
    pub drop_w: crate::ui::anim::Anim,
    /// The workspaces droplet's roll (0 up, 1 hanging).
    pub ws_drop: crate::ui::anim::Anim,
    /// Now-playing panel unroll, 0..=1 (320 ms InOutCubic, Droplet.qml).
    pub np_ext: crate::ui::anim::Tween,
    /// Calendar panel unroll, same animation.
    pub cal_ext: crate::ui::anim::Tween,
    /// What it was last opened from: the clock or the date.
    cal_from: Option<Target>,
    /// Workspaces droplet unroll (same animation).
    /// Playback position (s) shown in the panel; polled while it is open.
    pub np_pos: f64,
    /// Pointer over each surface kind (any output), indexed by `Kind as usize`.
    hover: [bool; KINDS],
    np_src_was: bool,
    cal_src_was: bool,
    any_was: bool,
    np_hold_until: Option<Instant>,
    cal_hold_until: Option<Instant>,
    latch_until: Option<Instant>,
    /// Droplet-panel target under the pointer (button/day highlight).
    drop_hover_target: Option<Target>,
    /// The power icon that was clicked once, and is to be again.
    power_sure: Option<u8>,
    /// The equalizer, as the sound popup shows it.
    eq: equalizer::Eq,
    /// Calendar month shown, relative to the current one (‹ / ›).
    pub cal_offset: i32,
    /// Today's date (refreshed on the 1 Hz tick; drives the calendar).
    pub today: crate::bar::calendar::Date,
    /// Album-art fetch/decode worker.
    pub art_loader: Option<crate::bar::art::ArtLoader>,
    /// Decoded art for the current `np.art_url`.
    art: Option<(String, crate::bar::art::Image)>,
    /// `art` cover-scaled for the panel: (url, size, premultiplied pixels).
    /// One per size in use (panel and widgets, monitors at different UI
    /// scales): (url, size, pixels). A single slot made sizes evict each
    /// other every frame (flicker).
    art_scaled: Vec<(String, u32, std::sync::Arc<Vec<u32>>)>,
    pub ws_anim: std::collections::HashMap<i64, WsAnim>,
    /// Sliding active-workspace indicator, per output name.
    pub ws_ind: std::collections::HashMap<String, Indicator>,
    /// Workspace dot under the pointer in the bar (hover tint).
    ws_hover: Option<i64>,
    pub vol_disp: crate::ui::anim::Tween,
    pub bright_disp: crate::ui::anim::Tween,
    pub mute_disp: crate::ui::anim::Tween,
    heart: heart::Heart,
    /// The app launcher and its animation: unroll, eased body height,
    /// gliding selection highlight; the output it's on.
    pub launcher: crate::launcher::Launcher,
    l_ext: crate::ui::anim::Tween,
    l_body: crate::ui::anim::Tween,
    l_sel: crate::ui::anim::Tween,
    /// Where on the screen the pointer was over the launcher when it last moved
    /// there.
    l_ptr: Option<(f64, f64)>,
    pub(crate) l_out: Option<usize>,
    pub icons: Option<crate::launcher::icons::Icons>,
    pub keyboard: crate::wl::keyboard::Keyboard,
    /// A window to focus once the launcher has let go of the keyboard.
    pending_focus: Option<(String, Instant)>,
    /// Launched programs not yet reaped.
    children: Vec<std::process::Child>,
    /// What was started, under test.
    #[cfg(test)]
    started: Vec<Vec<String>>,
    /// A burst of allocations just ended (art decoded, launcher closed,
    /// icons loaded): return freed memory to the OS on the next tick.
    pub(crate) trim_due: bool,
    /// Album art is being re-decoded for this panel size (scaled copy only
    /// kept; see `render_drop`).
    art_refetch: Option<u32>,
    // ---- sys panel
    pub sys_ext: crate::ui::anim::Tween,
    /// Panel height (eases when the lists change length while open).
    sys_body: crate::ui::anim::Tween,
    sys_src_was: bool,
    sys_hold_until: Option<Instant>,
    pub sys_worker: Option<crate::services::sys::SysWorker>,
    sys_snap: crate::services::sys::Snapshot,
    /// Which few of the networks the panel shows.
    net_page: usize,
    /// The network whose password is asked for.
    password: Option<password::Password>,
    /// New Bluetooth devices are searched for.
    adding: Option<pairing::Adding>,
    /// The panel gave the keyboard back: it is about to be told so.
    sys_gives_keys: bool,
    sys_stats: crate::services::sys::Stats,
    battery_more: Option<crate::services::sys::battery::More>,
    sampler: crate::services::sys::Sampler,
    pub night: Option<crate::services::nightlight::NightLight>,
    night_disp: crate::ui::anim::Tween,
    /// The part of the bar dragged about on its page.
    settings_carry: Option<settings::arrange::Carry>,
    // ---- the popups
    popups: popups::Popups,
    /// When the machine's stats were last taken.
    sampled_at: Option<Instant>,
    // ---- desktop widgets
    pub widgets: widget::Widgets,
    w_drag: Option<widget::WidgetDrag>,
    /// A panel detaching into its widget: which widget, progress 0..1.
    w_anim: Option<(Kind, usize, crate::ui::anim::Tween)>,
    /// Applets on their way in or out, and menus.
    passing: Vec<passing::Passing>,
    folds: fold::Folds,
    menu: Option<menu::Menu>,
    wdata: wdata::WData,
    /// The theme picker's state while open.
    pick: picker::Pick,
    // ---- wallpaper
    wall: wallpaper::WallSettings,
    pub wall_loader: Option<crate::services::wallpaper::Loader>,
    wall_next_at: Option<Instant>,
    /// Where on its screen the card is that was just taken, in shares of it.
    wall_from: Option<(f32, f32)>,
    carousel: Option<carousel::Carousel>,
    /// The clips of games.
    pub xlip: xlip::Xlip,
    pub xsboard: xsboard::Xsboard,
    /// What the user has keys start.
    commands: crate::services::commands::Commands,
    /// The pointer button pressed last, as the compositor numbers it.
    pub press_serial: u32,
    /// The surface of ours that has the keyboard, by its id.
    keys_on: Option<u32>,
    /// The windows the compositor shows as cards, whose titles we draw.
    cards: crate::services::compositor::Cards,
    titlebars: titlebars::Titlebars,
    // ---- dock
    pub dock: dock::DockSettings,
    dock_apps: Vec<crate::launcher::desktop::App>,
    dock_found: dock::Found,
    dock_scan: Option<Instant>,
    /// The bar wants to be open (it may wait for a top dock to dive).
    bar_wants: bool,
    /// Per-monitor bar parts switched off (now playing, clock).
    pub bar_prefs: scale::BarPrefs,
    /// Where the launcher, the picker and xlip stand.
    pub panels: stand::Panels,
    /// The monitor the settings panel is open on.
    settings: Option<usize>,
    /// The monitor tab it shows (None: its own monitor's).
    settings_tab: Option<usize>,
    /// Its page (Settings' sidebar): kept between openings.
    settings_page: u8,
    /// The page that the shortcuts were opened from.
    settings_before_keys: u8,
    /// What is being looked for on the settings panel.
    settings_find: settings::find::Find,
    /// xic's setting that the next key pressed is for.
    settings_key_for: Option<String>,
    /// The settings panel's motion (switches, rows, opening).
    settings_anim: settings::SetAnim,
    /// The shown page's scroll offset (its rows may exceed the viewport).
    settings_scroll: u32,
    /// The shown page's content height, as last laid out (scroll clamps).
    settings_page_h: u32,
    /// A pointer drag in progress on the settings panel.
    settings_drag: Option<settings::SettingsDrag>,
    /// The page capturing raw keys (a keybind being recorded); Escape
    /// cancels the capture, not the panel.
    settings_capture: Option<u8>,
    /// The Monitors page's state (niri outputs, draft arrangement, preview).
    settings_monitors: settings::monitors::State,
    /// The Screens page's.
    settings_screens: settings::screens::State,
    /// The folder of the wallpapers, and the one looked for.
    settings_walls: settings::walls::State,
    /// The Shortcuts page's: which is being changed, and to what.
    settings_shortcuts: settings::shortcuts::State,
    /// The Keyboard page's: the languages there are, and the one looked for.
    settings_keyboard: settings::keyboard::State,
    settings_copies: settings::copies::State,
    /// The Default apps page's: what opens what, and what can.
    settings_defaults: settings::defaults::State,
    /// A screen's size and rate that somebody has yet to say they can see.
    screen_trial: Option<settings::screens::trial::Trial>,
    /// Says where outputs lie among all.
    pub(crate) places: Option<ZxdgOutputManagerV1>,
    /// The Keybinds page's state (T4): list, search, edit form, capture.
    keybinds: settings::keybinds::State,
    /// The Effects page's state (T6): blur, opacity, exclusions, corner radius.
    effects: settings::effects::State,
    /// The Layout page's state (T6): gaps and column widths.
    layout: settings::layout::State,
    /// The Autostart page's state (T5): entries across sources, command editor.
    settings_autostart: settings::autostart::State,
    /// The Input page's state (T5): drafted input / cursor sections.
    settings_input: settings::input::State,
    /// Since when the pointer has been off every xiq surface while a menu
    /// is open (menus opened beside the pointer never get a leave).
    menu_away: Option<Instant>,
    /// A dock icon held down (click or reorder drag).
    dock_drag: Option<dock::DockDrag>,
    /// The windows of the icon under the pointer, small beside it.
    previews: previews::Previews,
    /// The dock icon whose menu is open.
    dock_menu_key: Option<String>,
    /// What that menu has of the app's own, and one that waits for it.
    dock_more: dock::more::More,
    dock_asked: Option<dock::more::Asked>,
    // ---- notifications
    pub notifier: Option<crate::services::notify::Notifier>,
    notes: Vec<notifs::NCard>,
    /// Those held back while a game is played.
    quiet: notifs::Quiet,
    /// Since when the compositor records something.
    recording: Option<Instant>,
    // ---- tray
    pub tray: Option<crate::services::tray::Tray>,
    /// `XIQ_DEBUG_ACTIVE`: step / render time and loop passes this second.
    dbg: (Duration, Duration, u32),
    tray_items: Vec<crate::services::tray::TrayItem>,
    /// Where the last tray click was (output, screen point): its menu
    /// opens there.
    tray_click: Option<(usize, f64, f64)>,
    /// The open tray menu's item and entries.
    tray_menu: Option<(String, Vec<crate::services::tray::MenuEntry>)>,
}

impl AppState {
    pub fn new(fonts: FontSet) -> Self {
        picker::load_theme();
        Self {
            fonts: Some(fonts),
            idle_prefs: idle::IdlePrefs::load(),
            model: BarModel::default(),
            reveal: crate::ui::anim::Anim::spring(0.0, N::REVEAL_K, 1.0), // start collapsed
            runner: Some(crate::services::Runner::new()),
            xic_store: crate::services::compositor::xic::saved::state_file(),
            backlight: crate::services::backlight_dir(),
            mpris: if N::NOW_PLAYING { crate::services::mpris::Mpris::connect() } else { None },
            vol_events: crate::services::VolumeEvents::spawn(),
            backlight_watch: crate::services::backlight_dir().and_then(|d| crate::services::BacklightWatch::open(&d)),
            // Critically damped: no overshoot. An overshoot extends the pill
            // past its height, which drags its top edge off the screen edge
            // and shows a gap.
            drop_reveal: crate::ui::anim::Anim::spring(0.0, N::DROP_K, 1.0),
            // (Hanging from the start; switching it on drops it in.)
            ws_drop: crate::ui::anim::Anim::spring(1.0, N::DROP_K, 1.0),
            // Notch.qml: 180 ms OutCubic on dropW.
            drop_w: crate::ui::anim::Anim::spring(N::DROP_PAD as f32 * 2.0, N::DROP_W_K, 1.0).with_eps(PX_EPS),
            np_ext: crate::ui::anim::Tween::new(0.0, N::UNROLL_S),
            cal_ext: crate::ui::anim::Tween::new(0.0, N::UNROLL_S),
            cal_from: None,
            today: crate::bar::calendar::today(),
            art_loader: crate::bar::art::ArtLoader::spawn(crate::bar::art::Reach::Web),
            vol_disp: crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S),
            bright_disp: crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S),
            mute_disp: crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S),
            heart: heart::Heart::default(),
            launcher: crate::launcher::Launcher::new(),
            dock: dock::DockSettings::load(),
            bar_prefs: scale::BarPrefs::load(),
            panels: stand::Panels::load(),
            l_ext: crate::ui::anim::Tween::new(0.0, N::UNROLL_S),
            l_body: crate::ui::anim::Tween::new(0.0, 0.22),
            l_sel: crate::ui::anim::Tween::out_cubic(0.0, 0.06),
            l_ptr: None,
            icons: crate::launcher::icons::Icons::spawn(crate::launcher::view::ICON),
            sys_ext: crate::ui::anim::Tween::new(0.0, N::UNROLL_S),
            sys_body: crate::ui::anim::Tween::new(0.0, 0.22),
            sys_worker: crate::services::sys::SysWorker::spawn(),
            night: Some(crate::services::nightlight::NightLight::load()),
            eq: equalizer::Eq::load(),
            night_disp: crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S),
            widgets: widget::Widgets::load(),
            tray: crate::services::tray::Tray::spawn(),
            notifier: crate::services::notify::Notifier::spawn(),
            wall: wallpaper::WallSettings::load(),
            wall_loader: crate::services::wallpaper::Loader::spawn(),
            xlip: xlip::Xlip::load(),
            xsboard: xsboard::Xsboard::load(),
            commands: crate::services::commands::Commands::load(),
            ..Default::default()
        }
    }

    /// Apply a now-playing update: the droplet springs out while playing
    /// and retracts on pause/stop; its width follows the song text.
    pub fn set_now_playing(&mut self, np: &crate::services::NowPlaying) {
        let art_changed = self.model.np.art_url != np.art_url;
        if !self.model.set_np(np) {
            return;
        }
        if art_changed {
            // Drop the old track's art right away (placeholder until the new
            // one arrives), then fetch.
            self.art = None;
            self.art_refetch = None;
            if !np.art_url.is_empty() {
                if let Some(l) = self.art_loader.as_ref() {
                    l.request(&np.art_url);
                }
            }
        }
        if let Some(f) = self.fonts.as_ref() {
            let tw = f.measure(Family::Mono, &np.song, N::DROP_SIZE, 0.0);
            let target = (tw + N::DROP_PAD * 2).min(N::DROP_RESERVE) as f32;
            // Hidden: jump straight to the new width so it doesn't visibly
            // resize as it drops in. Shown: animate (track change).
            if self.drop_reveal.value() < 0.01 {
                self.drop_w.set(target);
            } else {
                self.drop_w.to(target);
            }
        }
        self.drop_reveal.to(if np.playing { 1.0 } else { 0.0 });
        if self.np_ext.target() > 0.0 {
            self.refresh_position();
        }
        self.dirty();
        self.dirty_drop(Kind::Np);
    }

    /// The art worker finished something: keep it if it is still current.
    pub fn on_art_readable(&mut self) {
        let Some(l) = self.art_loader.as_ref() else { return };
        for (url, img) in l.take() {
            if url == self.model.np.art_url {
                self.art = img.map(|i| (url, i));
                self.dirty_drop(Kind::Np);
            }
            self.trim_due = true; // the decode's scratch memory
        }
    }

    /// The session bus has MPRIS signals for us.
    pub fn on_mpris_readable(&mut self) {
        let Some(m) = self.mpris.as_mut() else { return };
        match m.on_readable() {
            Ok(true) => {
                let np = m.now_playing();
                self.set_now_playing(&np);
                self.refresh_position(); // a Seeked signal moves it
            }
            Ok(false) => {}
            Err(()) => {
                eprintln!("xiq: session bus closed; now playing disabled");
                self.mpris = None;
            }
        }
    }

    /// Volume events from `pactl`: re-read only when a sink changed.
    pub fn on_volume_event(&mut self) {
        let Some(v) = self.vol_events.as_mut() else { return };
        match v.on_readable() {
            Ok((volume, devices)) => {
                if volume {
                    self.read_volume();
                }
                if let Some(w) = self.sys_worker.as_ref().filter(|_| devices) {
                    w.changed(crate::services::sys::Topics::SOUND);
                }
            }
            Err(e) => {
                eprintln!("xiq: pactl exited ({e}); polling volume instead");
                self.vol_events = None;
            }
        }
    }

    /// The kernel notified a backlight change.
    pub fn on_backlight_event(&mut self) {
        let b = self.backlight_watch.as_ref().and_then(|w| w.read());
        if self.held() || self.drag.map(|d| d.target) == Some(Target::Brightness) {
            return;
        }
        if self.model.set_brightness(b) {
            self.dirty();
        }
    }

    /// The playback position shown in the panel, extrapolated locally from
    /// the last MPRIS position/Seeked (no polling, no subprocess).
    fn refresh_position(&mut self) {
        let Some(m) = self.mpris.as_ref() else { return };
        if self.model.np.player.is_empty() {
            return;
        }
        let p = m.position(&self.model.np.player);
        if (p - self.np_pos).abs() > 0.05 {
            self.np_pos = p;
            self.dirty_drop(Kind::Np);
        }
    }

    fn dirty(&mut self) {
        self.outs.iter_mut().for_each(|o| o.bar.change = Change::Full);
    }

    /// Redraw panel `kind` everywhere, and the widgets showing its data.
    fn dirty_drop(&mut self, kind: Kind) {
        for o in &mut self.outs {
            o.drop_mut(kind).surf.change = Change::Full;
            for w in kind.widgets() {
                o.drop_mut(Kind::W(*w)).surf.change = Change::Full;
            }
        }
    }

    /// Inside the hold window after a local change (reads may be stale).
    fn held(&self) -> bool {
        self.hold_until.is_some_and(|t| Instant::now() < t)
    }

    fn read_volume(&mut self) {
        if self.held() || self.drag.map(|d| d.target) == Some(Target::Volume) {
            return;
        }
        if let Some((v, m)) = crate::services::read_volume() {
            if self.model.set_volume(v, m) {
                self.dirty();
            }
        }
    }

    fn read_brightness(&mut self) {
        if self.held() || self.drag.map(|d| d.target) == Some(Target::Brightness) {
            return;
        }
        let b = match self.backlight_watch.as_ref() {
            Some(w) => w.read(),
            None => self.backlight.as_deref().and_then(crate::services::read_brightness),
        };
        if self.model.set_brightness(b) {
            self.dirty();
        }
    }

    /// Read volume + brightness now (startup; and the 2 s fallback poll
    /// only for sources that have no change events on this system).
    pub fn poll_services(&mut self) {
        self.read_volume();
        self.read_brightness();
    }

    /// Apply a slider value locally (instant feedback) and send it out.
    /// Windows float from now on on the workspace that a monitor shows if
    /// they were tiled there, and the other way round. (The bar shows it once
    /// the compositor tells of it.)
    pub(crate) fn toggle_new_windows(&mut self, output: &str) {
        let turned = self.model.comp.turned_on(output);
        if let (Some((name, value)), Some(b)) = (turned, self.backend.as_mut()) {
            b.keep_setting(name, &value);
        }
    }

    fn toggle_mute(&mut self) {
        let muted = !self.model.muted;
        if let Some(r) = self.runner.as_ref() {
            crate::services::set_muted(r, muted);
        }
        self.hold_until = Some(Instant::now() + POLL_HOLD);
        self.resync_pending = true;
        let v = self.model.vol;
        if self.model.set_volume(v, muted) {
            self.dirty();
            self.dirty_drop(Kind::Sys);
        }
    }

    fn set_level(&mut self, target: Target, frac: f32) {
        let Some(r) = self.runner.as_ref() else { return };
        self.hold_until = Some(Instant::now() + POLL_HOLD);
        self.resync_pending = true;
        let pct = |f: f32| (f * 100.0).round() as i32;
        match target {
            Target::Volume => {
                // Dragging/scrolling the volume unmutes, like Notch.qml.
                if self.model.muted {
                    crate::services::set_muted(r, false);
                }
                if pct(frac) != pct(self.model.vol.min(1.0)) {
                    crate::services::set_volume(r, frac);
                }
                if self.model.set_volume(frac, false) {
                    self.dirty();
                }
            }
            Target::Brightness => {
                let frac = frac.max(0.01);
                if pct(frac) != pct(self.model.bright) {
                    crate::services::set_brightness(r, frac);
                }
                if self.model.set_brightness(Some(frac)) {
                    self.dirty();
                }
            }
            _ => {}
        }
    }

    /// Seek the panel's player to `frac` of the track (throttled to whole
    /// seconds while dragging; the bar updates instantly).
    fn seek_to(&mut self, frac: f32) {
        let len = self.model.np.length_us as f64 / 1e6;
        if len <= 0.0 {
            return;
        }
        let secs = frac as f64 * len;
        if secs.floor() != self.np_pos.floor() {
            let player = self.model.np.player.clone();
            if let Some(m) = self.mpris.as_mut() {
                m.seek(&player, secs);
            }
        }
        self.np_pos = secs;
        self.dirty_drop(Kind::Np);
    }

    /// The compositor backend's fd became readable: pull events, redraw on
    /// change. A dead connection drops the backend; the bar keeps running.
    pub fn on_backend_readable(&mut self) {
        let Some(b) = self.backend.as_mut() else { return };
        let first = b.settings().is_empty();
        match b.on_readable() {
            Ok(true) => {
                let ceiling = b.settings().iter().find(|s| s.name == "blur-ceiling");
                let ceiling = ceiling.and_then(|s| s.value.parse::<f32>().ok()).map_or(1.0, |percent| percent / 100.0);
                let brighter = ceiling != N::blur_ceiling();
                N::set_blur_ceiling(ceiling);
                let s = b.state().clone();
                let quiet = b.quiet();
                let recording = b.recording();
                // A window dragged about, at every picture: the dock and bar
                // look where it is as they step, and redraw as that changes.
                if b.only_moved() && !first {
                    self.model.comp = s;
                    return;
                }
                let cards = b.cards().clone();
                let bars = b.bar_titles().to_vec();
                let how = match (first, b.unlocked()) {
                    (true, _) => Told::First,
                    (_, true) => Told::Unlocked,
                    _ => Told::News,
                };
                self.set_quiet(quiet);
                self.set_recording(recording);
                self.set_cards(cards);
                self.set_bar_titles(bars);
                self.hear_night(how);
                // (What it has just told may be that it can be themed.)
                self.theme_backend();
                if brighter {
                    self.rebackground();
                }
                // (The xic page shows what only the backend holds.)
                self.dirty_settings();
                self.xlip_heard();
                self.xsboard_heard();
                if self.model.set_comp(&s) {
                    self.dirty();
                    // Workspaces applets and the dock follow windows and workspaces.
                    for o in &mut self.outs {
                        o.drop_mut(Kind::W(W::Ws)).surf.change = Change::Full;
                    }
                    self.dirty_dock();
                    self.dirty_previews();
                    if self.launcher.open {
                        self.launcher.set_windows(s.windows.clone());
                        self.dirty_launcher();
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                eprintln!("xiq: {} IPC closed: {e}", b.name());
                self.backend = None;
                self.set_quiet(false);
                self.set_recording(None);
                self.set_cards(Default::default());
                self.set_bar_titles(Vec::new());
            }
        }
    }

    /// Point the bar's value animations at the model. Cheap; runs every
    /// loop step so any model change (IPC, polling, input) animates.
    fn sync_looks(&mut self) {
        let dragging = self.drag.map(|d| d.target);
        let vol = self.model.vol.clamp(0.0, 1.0);
        // While dragging, the fill tracks the pointer exactly (no lag).
        if matches!(dragging, Some(Target::Volume | Target::SysVolume)) {
            self.vol_disp.set(vol);
        } else {
            self.vol_disp.to(vol);
        }
        if dragging == Some(Target::Brightness) {
            self.bright_disp.set(self.model.bright);
        } else {
            self.bright_disp.to(self.model.bright);
        }
        self.mute_disp.to(self.model.muted as u8 as f32);
        self.night_disp.to(self.night.as_ref().is_some_and(|n| n.enabled) as u8 as f32);

        let hover = self.ws_hover;
        let live: Vec<(i64, bool)> = self.model.comp.workspaces.iter().map(|w| (w.id, w.active)).collect();
        self.ws_anim.retain(|id, _| live.iter().any(|(l, _)| l == id));
        for (id, active) in live {
            // New workspaces appear in their final state (no animation).
            let a = self.ws_anim.entry(id).or_insert_with(|| WsAnim::new(active));
            a.active.to(active as u8 as f32);
            a.hover.to((hover == Some(id)) as u8 as f32);
        }

        for out in &self.outs {
            match indicator_target(&self.model, &out.name) {
                Some((l, r)) => match self.ws_ind.get_mut(&out.name) {
                    Some(ind) => ind.to(l, r),
                    // First sight of this output: appear in place.
                    None => {
                        self.ws_ind.insert(out.name.clone(), Indicator::at(l, r));
                    }
                },
                None => {
                    self.ws_ind.remove(&out.name);
                }
            }
        }
    }

    fn looks_active(&self) -> bool {
        self.vol_disp.is_active()
            || self.bright_disp.is_active()
            || self.mute_disp.is_active()
            || self.night_disp.is_active()
            || self.popups.is_active()
            || self.ws_anim.values().any(|a| a.active.is_active() || a.hover.is_active())
            || self.ws_ind.values().any(|i| i.is_active())
    }

    /// Advance animations by `dt` seconds; mark frames dirty while animating.
    /// Returns true if anything is still animating (loop should keep ticking).
    pub fn step(&mut self, dt: f32) -> bool {
        self.update_open();
        self.menu_away_check();
        self.previews_check(Instant::now());
        self.asked_check(Instant::now());
        self.trial_check(Instant::now());
        self.sync_looks();
        self.step_heart(Instant::now());
        let vol = self.vol_disp.step(dt);
        if vol && self.popup_open(crate::bar::parts::Popup::Sound) {
            self.dirty_drop(Kind::Sys);
        }
        let mut looks =
            [vol, self.bright_disp.step(dt), self.mute_disp.step(dt), self.night_disp.step(dt), self.step_popups(dt)]
                .contains(&true);
        let mut ws_moving = false;
        for a in self.ws_anim.values_mut() {
            let moved = a.active.step(dt);
            ws_moving |= moved;
            looks |= moved | a.hover.step(dt);
        }
        if ws_moving {
            // The workspaces applets ride the same switch animation.
            self.dirty_drop(Kind::W(W::Ws));
        }
        for i in self.ws_ind.values_mut() {
            looks |= i.step(dt);
        }
        // Step every animation (no short-circuit), then redraw what moved.
        let mut fading = false;
        if let Some((_, a)) = self.fading.as_mut() {
            fading = a.step(dt);
            if !a.is_active() {
                self.fading = None;
                fading = true; // draw the final closed frame
            }
        }
        // A top dock dives before the bar unrolls.
        let wait = self.bar_wants && self.reveal.value() < 0.001 && self.dock_in_the_way(self.active_out, dock::Edge::Top);
        let reveal = !wait && self.reveal.step(dt);
        let bar = [reveal, self.drop_reveal.step(dt), self.drop_w.step(dt), self.ws_drop.step(dt)].contains(&true)
            || wait
            || looks
            || fading;
        let np = self.np_ext.step(dt);
        let cal = self.cal_ext.step(dt);
        if self.settings_anim.step(dt) {
            if let Some(i) = self.settings {
                if let Some(o) = self.outs.get_mut(i) {
                    o.drop_mut(Kind::Settings).surf.change = Change::Full;
                }
            }
        }
        if self.settings_anim.closed() {
            self.finish_settings_close();
        }
        let launcher = self.step_launcher(dt);
        let sys = self.step_sys(dt) | self.step_tuck(dt);
        let widgets = self.step_widgets(dt) | self.step_passing(dt) | self.step_menu(dt) | self.step_wdata(dt) | self.step_notes(dt) | self.step_wallpaper_anim(dt);
        if bar {
            self.dirty();
        }
        if np {
            self.dirty_drop(Kind::Np);
        }
        if cal {
            self.dirty_drop(Kind::Cal);
        }
        if np || cal || sys {
            // The bar draws the panels' backgrounds (one silhouette, one
            // blur): it redraws as they unroll.
            self.dirty();
        }
        bar || np || cal || launcher || sys || widgets
    }

    /// True while anything animates or a hover timer is pending — the loop
    /// keeps waking then.
    /// Redraw every surface everywhere.
    /// Repaint every surface in full on its next frame — for a change the
    /// display lists don't show (outline / shadow): forget the last frames,
    /// so "nothing changed" can't skip the redraw.
    pub(super) fn forget_frames(&mut self) {
        for o in &mut self.outs {
            o.bar.prev_items.clear();
            o.bar.change = Change::Full;
            for d in o.drops.iter_mut() {
                d.surf.prev_items.clear();
                d.surf.change = Change::Full;
            }
        }
    }

    pub fn redraw_all(&mut self) {
        self.outs.iter_mut().for_each(|o| o.dirty_all());
    }

    /// The blur manager, if the compositor offers blur right now.
    pub(crate) fn blur(&self) -> Option<wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1> {
        self.blur_mgr.clone().filter(|_| self.blur_ok)
    }

    /// The bar family's background is see-through, by the theme or because
    /// the compositor blurs: ask for blur behind the bar, panels and menus.
    pub(super) fn frost_theme() -> bool {
        N::shell_blurred()
    }

    /// Draws every surface of the bar family anew: its background changed.
    pub(crate) fn rebackground(&mut self) {
        self.forget_frames();
        self.dirty_dock();
        self.redraw_all();
    }

    /// Some surface has a redraw it couldn't present yet.
    /// With a frame-rate cap: how long until the soonest surface waiting to
    /// redraw may (ms) — the loop sleeps exactly that, so capped frames come
    /// out evenly instead of on the next 8 ms tick after they're due.
    pub fn cap_wait_ms(&self) -> Option<i32> {
        let cap = N::fps_cap();
        if cap == 0 {
            return None;
        }
        let iv = Duration::from_secs_f32(1.0 / cap as f32);
        let surfs = self.outs.iter().flat_map(|o| std::iter::once(&o.bar).chain(o.drops.iter().map(|d| &d.surf)));
        surfs
            .filter(|s| s.change != Change::Nothing)
            .map(|s| s.frame_at.map_or(Duration::ZERO, |t| iv.saturating_sub(t.elapsed())))
            .min()
            .map(|d| (d.as_micros() as i32 + 999) / 1000)
            .map(|ms| ms.max(1))
    }

    pub fn frames_pending(&self) -> bool {
        self.outs.iter().any(|o| o.bar.change != Change::Nothing || o.drops.iter().any(|d| d.surf.change != Change::Nothing))
    }

    /// Only the visualizer (record spin, spectrum, level meter) animates:
    /// it redraws at 30 fps, so the loop needn't spin at display rate.
    pub fn only_visualizer(&self) -> bool {
        self.wdata.active()
            && !(self.settings_anim.active()
                || self.reveal.is_active()
                || self.fading.is_some()
                || self.drop_reveal.is_active()
                || self.drop_w.is_active()
                || self.np_ext.is_active()
                || self.cal_ext.is_active()
                || self.looks_active()
                || self.launcher_active()
                || self.sys_active()
                || self.w_anim.is_some()
                || !self.passing.is_empty()
                || self.folds.active()
                || self.notes_active()
                || self.tucking()
                || self.wallpaper_active()
                || self.drag.is_some()
                || self.w_drag.is_some())
    }

    pub fn any_active(&self) -> bool {
        self.settings_anim.active()
            || self.reveal.is_active()
            || self.fading.is_some()
            || self.drop_reveal.is_active()
            || self.drop_w.is_active()
            || self.np_ext.is_active()
            || self.cal_ext.is_active()
            || self.tucking()
            || self.timers_pending()
            || self.looks_active()
            || self.launcher_active()
            || self.sys_active()
            || self.w_anim.is_some()
            || !self.passing.is_empty()
            || self.folds.active()
            || self.wdata.active()
            || self.notes_active()
            || self.wallpaper_active()
    }

    /// The 1 Hz tick: update clock/date; mark dirty only when text changed.
    /// The panel's position advances (locally extrapolated) while open.
    /// Volume/brightness are only polled (every 2 s) where this system has no
    /// change events for them; otherwise they are read once after a local
    /// change's hold window ends, to confirm what the system settled on.
    pub fn dbg_time(&mut self, step: Duration, render: Duration) {
        self.dbg.0 += step;
        self.dbg.1 += render;
        self.dbg.2 += 1;
    }

    /// `XIQ_DEBUG_ACTIVE=1`: what keeps the loop awake (once a second).
    fn debug_active(&mut self) {
        let (s, r, n) = std::mem::take(&mut self.dbg);
        eprintln!("xiq time/s: step {:.1} ms, render {:.1} ms, {n} passes", s.as_secs_f64() * 1e3, r.as_secs_f64() * 1e3);
        let flags = [
            ("reveal", self.reveal.is_active()),
            ("fading", self.fading.is_some()),
            ("drop_reveal", self.drop_reveal.is_active()),
            ("drop_w", self.drop_w.is_active()),
            ("np_ext", self.np_ext.is_active()),
            ("cal_ext", self.cal_ext.is_active()),
            ("tuck", self.tucking()),
            ("timers", self.timers_pending()),
            ("looks", self.looks_active()),
            ("launcher", self.launcher_active()),
            ("sys", self.sys_active()),
            ("w_anim", self.w_anim.is_some()),
            ("passing", !self.passing.is_empty()),
            ("menu", self.folds.active()),
            ("wdata", self.wdata.active()),
            ("frames_pending", self.frames_pending()),
        ];
        let on: Vec<&str> = flags.iter().filter(|f| f.1).map(|f| f.0).collect();
        let pending: Vec<String> = self
            .outs
            .iter()
            .flat_map(|o| {
                let bar = (o.bar.change != Change::Nothing).then(|| format!("{}:bar", o.name));
                bar.into_iter().chain(
                    o.drops.iter().enumerate().filter(|(_, d)| d.surf.change != Change::Nothing).map(move |(i, _)| format!("{}:{:?}", o.name, Kind::from_code(i + 1))),
                )
            })
            .collect();
        eprintln!("xiq active: {on:?} pending: {pending:?} {}", self.wdata.debug());
    }

    pub fn on_tick(&mut self, clock: &str, date: &str) {
        if std::env::var_os("XIQ_DEBUG_ACTIVE").is_some() {
            self.debug_active();
        }
        self.ticks = self.ticks.wrapping_add(1);
        self.reap();
        self.xlip_tick();
        self.xlip_refresh();
        // niri / Hyprland follow the theme (rewritten only when it changes).
        self.export_theme();
        if std::mem::take(&mut self.trim_due) {
            unsafe { libc::malloc_trim(0) };
        }
        if self.resync_pending && !self.held() && self.drag.is_none() {
            self.resync_pending = false;
            self.poll_services();
        }
        if self.ticks.is_multiple_of(2) {
            if self.vol_events.is_none() {
                self.read_volume();
            }
            if self.backlight_watch.is_none() {
                self.read_brightness();
            }
        }
        self.sys_tick();
        // (A floating bar lines up with the compositor's gaps: they may change.)
        if self.ticks.is_multiple_of(10) && (0..self.outs.len()).any(|i| self.bar_style(i) != STYLE_NOTCH) && crate::bar::full::refresh_gaps() {
            self.dirty();
        }
        if (self.np_ext.target() > 0.0 || self.widget_needs().player) && self.model.np.playing {
            self.refresh_position();
        }
        let today = crate::bar::calendar::today();
        if today != self.today {
            self.today = today;
            self.dirty_drop(Kind::Cal);
        }
        let changed = self.model.set_clock(clock) | self.model.set_date(date) | self.tell_recorded();
        if changed {
            self.dirty();
            // Panel placement depends on the bump (clock) width.
            self.dirty_drop(Kind::Np);
            self.dirty_drop(Kind::Cal);
            self.dirty_sys_widgets(); // the night widget's clock
            for o in &mut self.outs {
                o.drop_mut(Kind::W(W::Clock)).surf.change = Change::Full;
            }
        }
    }
}

#[cfg(test)]
mod frost_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_switch_and_levels_animate_not_snap() {
        use crate::services::compositor::{CompState, Workspace};
        let ws = |id, active| Workspace { id, idx: id, name: id.to_string(), output: "A".into(), active, urgent: false };
        let mut app = AppState { runner: None, ..Default::default() };
        app.vol_disp = crate::ui::anim::Tween::out_cubic(0.0, 0.16);
        app.model.set_comp(&CompState { workspaces: vec![ws(1, true), ws(2, false)], title: String::new(), ..Default::default() });
        app.step(0.0);
        assert_eq!(app.ws_anim[&1].active.value(), 1.0, "initial state shows without animating");
        // Switch to 2: both pills move part-way after one frame, then settle.
        app.model.set_comp(&CompState { workspaces: vec![ws(1, false), ws(2, true)], title: String::new(), ..Default::default() });
        app.model.set_volume(0.8, false);
        app.step(1.0 / 60.0);
        let (a1, a2) = (app.ws_anim[&1].active.value(), app.ws_anim[&2].active.value());
        assert!(a1 > 0.0 && a1 < 1.0 && a2 > 0.0 && a2 < 1.0, "mid-animation: {a1} {a2}");
        assert!(app.any_active());
        let v = app.vol_disp.value();
        assert!(v > 0.0 && v < 0.8, "volume fill eases: {v}");
        for _ in 0..30 {
            app.step(1.0 / 60.0);
        }
        assert_eq!(app.ws_anim[&2].active.value(), 1.0);
        assert_eq!(app.vol_disp.value(), 0.8);
    }
}
