//! Desktop widget contents (pure): what each widget draws and where its
//! pointer targets are, from data the app gathers. `app::widget` hosts
//! them on surfaces (placement, dragging, the detach animation, the menu).
//!
//! Every widget draws a body `body_w` wide starting at x = `F` (the surface
//! has room for the detach morph's fillets on both sides), and its first
//! item is the card shape (`Item::Droplet`, turned into a card by
//! `app::widget::card`).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::app::Hit;
use crate::bar::nowplaying::F;
use crate::config as N;
use crate::model::Target;
use crate::services::nightlight::NightLight;
use crate::services::sys::{Snapshot, Stats, Topics};
use crate::services::NowPlaying;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, HAlign, Item, Style};

pub mod audio;
pub mod bt;
pub mod cal;
pub mod clock;
pub mod net;
pub mod night;
pub mod player;
pub mod power;
pub mod ws;
pub mod stats;

/// Which desktop widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum W {
    /// Now playing (several styles).
    Np,
    Cal,
    Stats,
    Net,
    Bt,
    Audio,
    Night,
    Power,
    /// The bar's clock.
    Clock,
    /// Plain backgrounds to build your own clusters of applets on.
    Backdrop1,
    Backdrop2,
    Backdrop3,
    /// This monitor's workspaces.
    Ws,
}

impl W {
    pub const ALL: [W; 13] = [
        W::Np, W::Cal, W::Stats, W::Net, W::Bt, W::Audio, W::Night, W::Power, W::Clock, W::Backdrop1, W::Backdrop2, W::Backdrop3, W::Ws,
    ];
    pub const BACKDROPS: [W; 3] = [W::Backdrop1, W::Backdrop2, W::Backdrop3];

    pub fn is_backdrop(self) -> bool {
        W::BACKDROPS.contains(&self)
    }

    pub fn idx(self) -> usize {
        W::ALL.iter().position(|w| *w == self).unwrap()
    }

    /// Key in the saved state.
    pub fn key(self) -> &'static str {
        match self {
            W::Np => "np",
            W::Cal => "cal",
            W::Stats => "stats",
            W::Net => "net",
            W::Bt => "bt",
            W::Audio => "audio",
            W::Night => "night",
            W::Power => "power",
            W::Clock => "clock",
            W::Backdrop1 => "backdrop1",
            W::Backdrop2 => "backdrop2",
            W::Backdrop3 => "backdrop3",
            W::Ws => "workspaces",
        }
    }

    pub fn from_key(k: &str) -> Option<W> {
        W::ALL.into_iter().find(|w| w.key() == k)
    }

    /// What it shows of the sys worker's snapshot (networks, Bluetooth,
    /// sound, ...).
    pub fn topics(self) -> Topics {
        match self {
            W::Net => Topics::NET,
            W::Bt => Topics::BLUETOOTH,
            W::Audio => Topics::SOUND,
            W::Power => Topics::POWER,
            _ => Topics::NONE,
        }
    }

    /// Needs the 2 s samples (stats, network rates, CPU frequency).
    pub fn needs_samples(self) -> bool {
        matches!(self, W::Stats | W::Net | W::Power)
    }
}

// ------------------------------------------------------------------ data --

/// History length of the graphs (one sample every `app` tick period).
pub const HIST: usize = 40;

/// A fixed-length history, oldest first.
#[derive(Clone, Debug, Default)]
pub struct Hist(VecDeque<f32>);

impl Hist {
    pub fn push(&mut self, v: f32) {
        if self.0.len() == HIST {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }

    pub fn last(&self) -> f32 {
        self.0.back().copied().unwrap_or(0.0)
    }

    pub fn max(&self) -> f32 {
        self.0.iter().copied().fold(0.0, f32::max)
    }

    /// Values scaled by `1/scale` (clamped to 0..=1), for a graph.
    pub fn scaled(&self, scale: f32) -> Arc<Vec<f32>> {
        let s = if scale > 0.0 { 1.0 / scale } else { 0.0 };
        Arc::new(self.0.iter().map(|v| (v * s).clamp(0.0, 1.0)).collect())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Sampled series for the graphs.
#[derive(Clone, Debug, Default)]
pub struct Series {
    pub cpu: Hist,
    pub ram: Hist,
    /// Bytes per second on the default-route interface.
    pub rx: Hist,
    pub tx: Hist,
    /// Average CPU frequency, GHz, and the fastest a core can go.
    pub freq: Hist,
    pub freq_max: f32,
}

/// Animated values for this frame.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// 0..1: how far the newest sample has scrolled into the graphs.
    pub scroll: f32,
    /// 0..1 phase of the charging pulse (0 = none).
    pub pulse: f32,
    /// VPN lock: 0 = open, 1 = shut.
    pub lock: f32,
    /// Sliding highlights: default sink row, power profile pill.
    pub audio_sel: f32,
    pub power_sel: f32,
    /// Output level 0..1 (peak meter).
    pub level: f32,
    /// Animated battery fraction per Bluetooth device (by MAC).
    pub bt: Vec<(String, f32)>,
    /// The vinyl record's turn, radians.
    pub spin: f32,
    /// Spectrum bands 0..1 (bass first) for the wave player.
    pub bands: Vec<f32>,
    /// The stat rings, eased toward each sample (cpu, ram, disk, battery);
    /// `None` (previews, tests): the raw values.
    pub rings: Option<[f32; 4]>,
    /// The analog clock's second hand (0..60, eased through each tick);
    /// `None`: no live seconds (previews).
    pub sec: Option<f32>,
    /// The previous track's art while the new one fades in over it (0..1).
    pub art_prev: Option<Arc<Vec<u32>>>,
    pub art_fade: f32,
}

/// Local time for the night and date widgets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    /// Minutes since local midnight.
    pub minutes: f32,
    pub day_of_year: u32,
    /// UTC offset, hours.
    pub utc_offset: f32,
    pub year: i32,
    /// 1..=12, 1..=31, 0 = Sunday.
    pub month: u32,
    pub day: u32,
    pub weekday: u32,
}

/// Everything a widget may draw from.
pub struct Ctx<'a> {
    pub fonts: &'a FontSet,
    pub hover: Option<Target>,
    pub stats: &'a Stats,
    pub snap: &'a Snapshot,
    pub night: Option<&'a NightLight>,
    pub series: &'a Series,
    pub live: &'a Live,
    pub clock: Clock,
    pub np: &'a NowPlaying,
    pub np_pos: f64,
    pub art: Option<&'a Arc<Vec<u32>>>,
    /// The workspaces of the monitor being drawn (workspaces applet).
    pub ws: &'a [ws::WsView],
}

// --------------------------------------------------------------- drawing --

pub const PAD: u32 = 16;
pub const RADIUS: f32 = 18.0;

pub fn with_alpha(c: [u8; 4], a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)).round() as u8]
}

pub fn mix(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Display-list builder shared by the widgets.
pub struct B<'a> {
    pub out: Vec<Item>,
    pub hits: Vec<Hit>,
    pub fonts: &'a FontSet,
    pub hover: Option<Target>,
    /// Content left edge and width (inside the padding).
    pub x: u32,
    pub w: u32,
}

impl<'a> B<'a> {
    /// A card `body_w` × `h`; `fillet` > 0 for widgets that detach from a
    /// droplet panel (the morph starts from the panel's shape).
    pub fn new(ctx: &Ctx<'a>, body_w: u32, h: u32, fillet: f32) -> Self {
        let out = vec![Item::Droplet {
            x: F as f32,
            y: 0.0,
            w: body_w as f32,
            ext: h as f32,
            fillet,
            radius: RADIUS,
            color: N::bg(),
        }];
        B { out, hits: Vec::new(), fonts: ctx.fonts, hover: ctx.hover, x: F + PAD, w: body_w - 2 * PAD }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, r: Rect, s: &str, color: [u8; 4], size: f32, family: Family, tracking: f32, halign: HAlign) {
        let s = self.fonts.elide(family, s, size, r.w);
        self.out.push(Item::Text { rect: r, text: s, color, size, family, tracking, halign, valign: Align::Center, clip: false, tag: None });
    }

    /// An uppercase section label.
    pub fn label(&mut self, x: u32, y: u32, h: u32, s: &str) {
        self.text(Rect::new(x, y, 200, h), &s.to_uppercase(), N::dim(), 11.0, Family::Sans, 1.5, HAlign::Left);
    }

    pub fn rect(&mut self, r: Rect, color: [u8; 4], radius: f32) {
        self.out.push(Item::Panel { rect: r, style: Style::default().bg(color).radius(radius), tag: None });
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: [u8; 4]) {
        let d = (2.0 * r).round() as u32;
        self.rect(Rect::new((cx - r).round().max(0.0) as u32, (cy - r).round().max(0.0) as u32, d, d), color, r);
    }

    pub fn hit(&mut self, area: Rect, target: Target) {
        self.hits.push(Hit { area, track: area, target });
    }

    pub fn hovered(&self, t: Target) -> bool {
        self.hover == Some(t)
    }

    /// A scrolling area graph of `values` in `r`.
    pub fn graph(&mut self, r: Rect, values: Arc<Vec<f32>>, scroll: f32, color: [u8; 4]) {
        let step = r.w as f32 / (HIST - 2) as f32;
        self.out.push(Item::Graph {
            rect: r,
            values,
            step,
            shift: (1.0 - scroll.clamp(0.0, 1.0)) * step,
            line: color,
            fill: with_alpha(color, 0.13),
        });
    }

    /// A ring gauge: track plus `frac` of the circle from 12 o'clock.
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, width: f32, frac: f32, color: [u8; 4]) {
        let color = N::solid(color);
        let tau = std::f32::consts::TAU;
        self.out.push(Item::Arc { cx, cy, r, width, start: 0.0, sweep: tau, color: N::track() });
        if frac > 0.005 {
            self.out.push(Item::Arc { cx, cy, r, width, start: 0.0, sweep: tau * frac.min(1.0), color });
        }
    }

    pub fn done(self) -> (Vec<Item>, Vec<Hit>) {
        (self.out, self.hits)
    }
}

/// The 22×6 on/off pill at (x, y) in a row `h` tall, with a roomy target.
pub fn toggle(b: &mut B, x: u32, y: u32, h: u32, on: bool, t: Target) {
    let c = if on { N::accent() } else if b.hovered(t) { with_alpha(N::fg(), 0.3) } else { N::track() };
    b.rect(Rect::new(x, y + (h - 6) / 2, 22, 6), c, 3.0);
    b.hit(Rect::new(x.saturating_sub(8), y, 30, h), t);
}

pub fn pct(f: f32) -> String {
    format!("{}%", (f * 100.0).round() as u32)
}

/// A new backdrop's size, and the limits Ctrl+drag keeps it in.
pub const BACKDROP_SIZE: (u32, u32) = (420, 260);
pub const BACKDROP_MIN: (u32, u32) = (80, 60);

/// The designs a widget can take (pick one from its right-click menu).
pub fn styles(w: W) -> &'static [&'static str] {
    match w {
        W::Np => &player::STYLES,
        W::Cal => &["Month", "Date"],
        W::Stats => &["Graphs", "Rings", "Bars"],
        W::Net => &["Graphs", "Compact", "Networks"],
        W::Bt => &["List", "Rings"],
        W::Audio => &["List", "Meter"],
        W::Night => &["Arc", "Dial", "Compact"],
        W::Power => &["Graph", "Compact", "Gauge"],
        W::Clock => &clock::STYLES,
        W::Ws => &ws::STYLES,
        W::Backdrop1 | W::Backdrop2 | W::Backdrop3 => &["Backdrop"],
    }
}

/// Body size of a widget (the now-playing "Full" and calendar "Month"
/// designs are sized like their panels by `app`).
pub fn body_size(w: W, style: u8, ctx: &Ctx) -> (u32, u32) {
    match w {
        W::Stats => stats::size(style, ctx),
        W::Net => net::size(style, ctx),
        W::Bt => bt::size(style, ctx),
        W::Audio => audio::size(style, ctx),
        W::Night => night::size(style),
        W::Power => power::size(style),
        W::Np => player::size(style),
        W::Cal => cal::size(ctx),
        W::Clock => clock::size(style, ctx),
        W::Ws => ws::size(style, ctx),
        // (A backdrop's size is its own setting; `app` passes it.)
        W::Backdrop1 | W::Backdrop2 | W::Backdrop3 => BACKDROP_SIZE,
    }
}

/// Items and pointer targets of a widget at `body_w` × `h`.
pub fn build(w: W, style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    match w {
        W::Stats => stats::build(style, body_w, h, ctx),
        W::Net => net::build(style, body_w, h, ctx),
        W::Bt => bt::build(style, body_w, h, ctx),
        W::Audio => audio::build(style, body_w, h, ctx),
        W::Night => night::build(style, body_w, h, ctx),
        W::Power => power::build(style, body_w, h, ctx),
        W::Np => player::build(style, body_w, h, ctx),
        W::Cal => cal::build(body_w, h, ctx),
        W::Clock => clock::build(style, body_w, h, ctx),
        W::Ws => ws::build(style, body_w, h, ctx),
        // Just the card.
        W::Backdrop1 | W::Backdrop2 | W::Backdrop3 => B::new(ctx, body_w, h, 0.0).done(),
    }
}

/// A sliding-highlight segmented control over `labels` in `r`: `sel` is
/// the (animated) highlight position, `targets[i]` each segment's target.
pub fn segmented(b: &mut B, r: Rect, labels: &[&str], sel: f32, active: bool, targets: &[Target]) {
    b.rect(r, N::track(), (r.h / 2) as f32);
    let seg = r.w / labels.len() as u32;
    if active {
        b.out.push(Item::Pill { x: r.x as f32 + sel * seg as f32 + 2.0, y: r.y as f32 + 2.0, w: seg as f32 - 4.0, h: r.h as f32 - 4.0, color: N::accent() });
    }
    for (i, label) in labels.iter().enumerate() {
        let sr = Rect::new(r.x + seg * i as u32, r.y, seg, r.h);
        let under = (1.0 - (sel - i as f32).abs()).clamp(0.0, 1.0);
        let base = if b.hovered(targets[i]) { N::fg_on(&[N::track()]) } else { N::quiet_on(&[N::track()], mix(N::dim(), N::fg(), 0.6)) };
        let c = if active { mix(base, N::on_accent(), under) } else { N::dim_on(&[N::track()]) };
        b.text(sr, &label.to_uppercase(), c, 12.0, Family::Sans, 1.2, HAlign::Center);
        b.hit(sr, targets[i]);
    }
}

/// A slider: track, fill to `frac`, knob; its target carries the track.
pub fn slider(b: &mut B, area: Rect, frac: f32, color: [u8; 4], target: Target) {
    let color = N::solid(color);
    let track = Rect::new(area.x + 6, area.y + area.h / 2 - 3, area.w - 12, 6);
    b.rect(track, N::track(), 3.0);
    let fill = (track.w as f32 * frac.clamp(0.0, 1.0)).round() as u32;
    if fill > 0 {
        b.rect(Rect::new(track.x, track.y, fill, track.h), color, 3.0);
    }
    let knob = if b.hovered(target) { 7.0 } else { 6.0 };
    b.circle((track.x + fill) as f32, (track.y + 3) as f32, knob, color);
    b.hits.push(Hit { area, track, target });
}

#[cfg(test)]
static SAMPLE_WS: std::sync::LazyLock<Vec<ws::WsView>> = std::sync::LazyLock::new(ws::sample);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        FontSet::new(p(), p())
    }

    /// Builds every widget/style from rich sample data: items stay inside
    /// the card and targets inside the body.
    #[test]
    fn every_widget_lays_out_inside_its_card() {
        use crate::services::sys::{AudioDev, BtDevice, Net, Vpn};
        let fonts = fonts();
        let mut series = Series { freq_max: 4.5, ..Default::default() };
        for i in 0..HIST {
            let f = i as f32 / HIST as f32;
            series.cpu.push(f);
            series.ram.push(0.4);
            series.rx.push(1e6 * f);
            series.tx.push(2e5);
            series.freq.push(2.0 + f);
        }
        let stats = Stats { cpu: 0.3, ram: 0.4, disk: 0.5, battery: Some((0.8, true)), route: "wlan0".into() };
        let snap = Snapshot {
            wifi_on: true,
            nets: vec![Net { ssid: "Home".into(), signal: 80, connected: true, ..Default::default() }],
            vpns: vec![Vpn { name: "Proton".into(), active: true }],
            bt_on: Some(true),
            bt: vec![BtDevice { mac: "AA".into(), name: "Buds".into(), connected: true, battery: Some(70) }],
            sinks: vec![AudioDev { name: "a".into(), label: "Speakers".into() }, AudioDev { name: "b".into(), label: "Digital out".into() }],
            sink: "a".into(),
            sources: vec![AudioDev { name: "m".into(), label: "Mic".into() }],
            source: "m".into(),
            profile: "balanced".into(),
            ..Default::default()
        };
        let nl = NightLight::fixed(true, 3500);
        let np = NowPlaying { player: "p".into(), playing: true, title: "Song".into(), artist: "Artist".into(), length_us: 200_000_000, ..Default::default() };
        let live = Live { scroll: 0.5, pulse: 0.5, lock: 1.0, level: 0.6, bt: vec![("AA".into(), 0.7)], ..Default::default() };
        let ctx = Ctx {
            fonts: &fonts,
            hover: None,
            stats: &stats,
            snap: &snap,
            night: Some(&nl),
            series: &series,
            live: &live,
            clock: Clock { minutes: 12.0 * 60.0, day_of_year: 328, utc_offset: 1.0, year: 2026, month: 11, day: 24, weekday: 2 },
            np: &np,
            np_pos: 50.0,
            art: None,
            ws: &SAMPLE_WS,
        };
        // Every design, but the two drawn by the panels themselves.
        let cases: Vec<(W, u8)> = W::ALL
            .iter()
            .flat_map(|w| (0..styles(*w).len() as u8).map(move |s| (*w, s)))
            .filter(|c| *c != (W::Np, 0) && *c != (W::Cal, 0) && !c.0.is_backdrop())
            .collect();
        for (w, style) in cases {
            let (bw, h) = body_size(w, style, &ctx);
            let (items, hits) = build(w, style, bw, h, &ctx);
            assert!(items.len() >= 2, "{w:?} draws something");
            for it in &items {
                let b = crate::ui::scene::item_bounds(it, &fonts);
                // (bounds carry a 2 px anti-aliasing pad)
                assert!(b.bottom() <= h + 4 && b.right() <= bw + 2 * F + 4, "{w:?}/{style}: {it:?} ({b:?}) outside {bw}x{h}");
            }
            for hit in &hits {
                assert!(hit.area.x >= F && hit.area.right() <= F + bw && hit.area.bottom() <= h, "{w:?}: target {hit:?}");
            }
            // Free size: scaled, everything still fits the scaled card.
            for sc in [0.6f32, 1.7] {
                let mut scaled = items.clone();
                crate::ui::scene::scale_items(&mut scaled, sc);
                let (sw, sh) = (((bw + 2 * F) as f32 * sc).ceil() as u32, (h as f32 * sc).ceil() as u32);
                for it in &scaled {
                    let b = crate::ui::scene::item_bounds(it, &fonts);
                    assert!(b.bottom() <= sh + 5 && b.right() <= sw + 5, "{w:?}/{style} ×{sc}: {it:?} ({b:?}) outside {sw}x{sh}");
                }
            }
        }
    }

    fn ctx_base<'a>(c: &Ctx<'a>) -> Ctx<'a> {
        Ctx { fonts: c.fonts, hover: c.hover, stats: c.stats, snap: c.snap, night: c.night, series: c.series, live: c.live, clock: c.clock, np: c.np, np_pos: c.np_pos, art: c.art, ws: c.ws }
    }

    /// All widgets with this machine's live data, side by side:
    /// `XIQ_PREVIEW=/path.ppm cargo test widgets_preview -- --ignored`.
    #[test]
    #[ignore]
    fn widgets_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        if std::env::var_os("XIQ_LOUD").is_some() {
            // A theme where every role is unmistakable: anything drawn in a
            // colour that doesn't follow the theme stands out.
            use crate::config::Role;
            Role::Primary.set([0x40, 0xe0, 0x60, 0xff]);
            Role::Secondary.set([0x40, 0x80, 0xff, 0x70]);
            Role::Background.set([0x2a, 0x10, 0x3a, 0xff]);
            Role::Text.set([0xff, 0xa0, 0xd0, 0xff]);
        }
        N::accents::of_preview();
        let mut sampler = crate::services::sys::Sampler::default();
        let mut data = crate::app::wdata_for_preview();
        let worker = crate::services::sys::SysWorker::spawn().unwrap();
        worker.want(crate::services::sys::Wanted::of(Topics::ALL, Topics::NONE, false, Topics::NONE));
        let mut stats = sampler.sample();
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            stats = sampler.sample();
            data.push_sample(&stats);
        }
        let snap = loop {
            if let Some(s) = worker.take() {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        data.retarget(&stats, &snap, true);
        for _ in 0..120 {
            data.step(1.0 / 60.0);
        }
        let nl = NightLight::fixed(true, 3800);
        let np = NowPlaying { player: "p".into(), playing: true, title: "Freak Out".into(), artist: "Layto".into(), length_us: 200_000_000, ..Default::default() };
        let ctx = Ctx {
            fonts: &fonts,
            hover: None,
            stats: &stats,
            snap: &snap,
            night: Some(&nl),
            series: &data.series,
            live: &data.live,
            clock: crate::app::local_clock_for_preview(),
            np: &np,
            np_pos: 80.0,
            art: None,
            ws: &SAMPLE_WS,
        };
        let cases: Vec<(W, u8)> = W::ALL
            .iter()
            .flat_map(|w| (0..styles(*w).len() as u8).map(move |s| (*w, s)))
            .filter(|c| *c != (W::Np, 0) && *c != (W::Cal, 0) && !c.0.is_backdrop())
            .collect();
        // Stand-in art (a diagonal gradient) and a spectrum for the player.
        let mut live = data.live.clone();
        live.bands = (0..crate::services::spectrum::BANDS).map(|i| (0.9 - i as f32 * 0.02 + 0.25 * (i as f32 * 0.9).sin()).clamp(0.0, 1.0)).collect();
        live.spin = 0.6;
        let frames: Vec<_> = cases
            .iter()
            .map(|(w, st)| {
                let n = player::art_size(*st).max(1);
                let art = Arc::new((0..n * n).map(|i| {
                    let (x, y) = (i % n, i / n);
                    0xff00_0000 | ((x * 255 / n) << 16) | (((x + y) * 127 / n) << 8) | (y * 255 / n)
                }).collect::<Vec<u32>>());
                let ctx = Ctx { art: Some(&art), live: &live, ..Ctx { ..ctx_base(&ctx) } };
                let (bw, h) = body_size(*w, *st, &ctx);
                let (items, _) = build(*w, *st, bw, h, &ctx);
                let mut fb = crate::ui::render::fb::Framebuf::new(bw + 2 * F, h);
                crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
                fb
            })
            .collect();
        let (cols, gap) = (4usize, 16u32);
        let cw = frames.iter().map(|f| f.w).max().unwrap() + gap;
        let rows = frames.len().div_ceil(cols);
        let row_h: Vec<u32> = (0..rows).map(|r| frames.iter().skip(r * cols).take(cols).map(|f| f.h).max().unwrap() + gap).collect();
        let (tw, th) = (cw * cols as u32 + gap, row_h.iter().sum::<u32>() + gap);
        let mut px = vec![0x5a6a7au32; (tw * th) as usize];
        let mut y0 = gap;
        for (r, rh) in row_h.iter().enumerate() {
            for (c, f) in frames.iter().skip(r * cols).take(cols).enumerate() {
                let x0 = gap + c as u32 * cw;
                for y in 0..f.h {
                    for x in 0..f.w {
                        let p = f.pixel(x, y);
                        let a = p >> 24;
                        let i = ((y0 + y) * tw + x0 + x) as usize;
                        let bg = px[i];
                        let m = |sh: u32| (((p >> sh) & 255) + ((bg >> sh) & 255) * (255 - a) / 255).min(255) << sh;
                        px[i] = m(16) | m(8) | m(0);
                    }
                }
            }
            y0 += rh;
        }
        let mut out = format!("P6 {tw} {th} 255\n").into_bytes();
        for p in px {
            out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        std::fs::write(path, out).unwrap();
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `cargo test --release bench_vinyl -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_vinyl() {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let (stats, snap, series) = (Stats::default(), Snapshot::default(), Series::default());
        let np = NowPlaying { player: "p".into(), playing: true, title: "Song".into(), artist: "Artist".into(), length_us: 1, ..Default::default() };
        // (Twice its size, as the turning record has it.)
        let n = player::art_size(player::VINYL) * 2;
        let art = Arc::new(vec![0xff336699u32; (n * n) as usize]);
        let mut live = Live::default();
        let mut t = std::time::Duration::ZERO;
        let mut parts = [std::time::Duration::ZERO; 3];
        for k in 0..100 {
            live.spin = k as f32 * 0.05;
            let ctx = Ctx { fonts: &fonts, hover: None, stats: &stats, snap: &snap, night: None, series: &series, live: &live, clock: Clock::default(), np: &np, np_pos: 0.0, art: Some(&art), ws: &SAMPLE_WS };
            let (bw, h) = body_size(W::Np, player::VINYL, &ctx);
            let (items, _) = build(W::Np, player::VINYL, bw, h, &ctx);
            let mut fb = crate::ui::render::fb::Framebuf::new(bw + 2 * F, h);
            let t0 = std::time::Instant::now();
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
            t += t0.elapsed();
            for (i, it) in items.iter().enumerate() {
                let kind = match it { Item::Disc { .. } => 0, Item::Arc { .. } => 1, _ => 2 };
                let t1 = std::time::Instant::now();
                crate::ui::scene::CpuRenderer::new(&fonts).render(std::slice::from_ref(&items[i]), &mut fb.view());
                parts[kind] += t1.elapsed();
            }
        }
        eprintln!("vinyl frame: {:?} avg; disc {:?}, arcs {:?}, rest {:?}", t / 100, parts[0] / 100, parts[1] / 100, parts[2] / 100);
        // As the desktop draws it: larger, frosted and with an outline, and
        // only around what turned.
        use crate::ui::render::deco::{Cache, Open};
        const S: f32 = 1.45;
        let line = N::border::Line { from: [225, 225, 225, 56], to: [225, 225, 225, 56], width: 1.0 };
        let deco = crate::ui::render::deco::Deco { line: Some(line), shadow: false, sheen: true };
        let (mut dc, mut prev) = (Cache::default(), Vec::new());
        let mut steps = [std::time::Duration::ZERO; 7];
        let (w, h) = (354u32, 365u32);
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        for k in 0..100 {
            live.spin = k as f32 * 0.02;
            let ctx = Ctx { fonts: &fonts, hover: None, stats: &stats, snap: &snap, night: None, series: &series, live: &live, clock: Clock::default(), np: &np, np_pos: 0.0, art: Some(&art), ws: &SAMPLE_WS };
            let mut at = std::time::Instant::now();
            let mut lap = |n: usize, at: &mut std::time::Instant| {
                steps[n] += at.elapsed();
                *at = std::time::Instant::now();
            };
            let (bw, bh) = body_size(W::Np, player::VINYL, &ctx);
            let (mut items, _) = build(W::Np, player::VINYL, bw, bh, &ctx);
            crate::ui::scene::scale_items(&mut items, S);
            lap(0, &mut at);
            let clip = crate::ui::scene::damage(&prev, &items, &fonts).unwrap_or(Rect::new(0, 0, w, h));
            lap(1, &mut at);
            let mut whole = fb.view();
            let mut v = whole.clipped(clip);
            v.fill(0);
            dc.under(&mut v, &items[..1], deco, Open::NONE, &fonts);
            lap(2, &mut at);
            let r = crate::ui::scene::CpuRenderer::new(&fonts);
            r.render(&items[..1], &mut v);
            lap(3, &mut at);
            let texts: Vec<Item> = items.iter().filter(|it| matches!(it, Item::Text { .. })).cloned().collect();
            dc.text_shadow(&mut v, &texts, &fonts);
            lap(4, &mut at);
            r.render(&items[1..], &mut v);
            lap(5, &mut at);
            dc.over(&mut v, deco);
            lap(6, &mut at);
            prev = items;
            if k == 99 { eprintln!("clip {clip:?} of {w}x{h}"); }
        }
        eprintln!("as drawn: build, damage, under, card, text shadow, content, over: {:?}", steps.map(|s| s / 100));
    }
}

#[cfg(test)]
mod balance {
    use super::*;

    /// `cargo test ink_margins -- --ignored --nocapture`: where the ink
    /// sits inside the card for a few designs (left, top, right, bottom).
    #[test]
    fn ink_margins() {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let (stats, snap, series) = (Stats { battery: Some((1.0, false)), ..Default::default() }, Snapshot::default(), Series::default());
        let np = NowPlaying::default();
        let live = Live::default();
        let ctx = Ctx { fonts: &fonts, hover: None, stats: &stats, snap: &snap, night: None, series: &series, live: &live, clock: Clock { minutes: 21.0 * 60.0 + 38.0, day: 24, month: 11, year: 2026, weekday: 2, ..Default::default() }, np: &np, np_pos: 0.0, art: None, ws: &SAMPLE_WS };
        for (w, st) in [(W::Clock, 1u8), (W::Clock, 0), (W::Cal, 1), (W::Stats, 1)] {
            let (bw, h) = body_size(w, st, &ctx);
            let (items, _) = build(w, st, bw, h, &ctx);
            assert!(
                !items.iter().any(|it| matches!(it, Item::Text { text, .. } if text.contains('\u{2026}'))),
                "{w:?}/{st}: nothing elided"
            );
            // Content only (skip the card), on black.
            let mut fb = crate::ui::render::fb::Framebuf::new(bw + 2 * F, h);
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items[1..], &mut fb.view());
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
            for y in 0..h {
                for x in 0..bw + 2 * F {
                    if fb.pixel(x, y) >> 24 > 40 {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
            }
            let m = [x0 as i32 - F as i32, y0 as i32, (bw + F - 1) as i32 - x1 as i32, (h - 1) as i32 - y1 as i32];
            println!("{w:?}/{st}: card {bw}x{h}  ink margins L{} T{} R{} B{}", m[0], m[1], m[2], m[3]);
            // Even all round (a few px of font rounding allowed).
            assert!(m.iter().all(|v| (12..=20).contains(v)), "{w:?}/{st}: unbalanced margins {m:?}");
        }
    }
}
