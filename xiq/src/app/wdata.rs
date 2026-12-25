//! Data and motion for the sys widgets: 2 s samples into the graph
//! histories (CPU, RAM, network rates, CPU clock), the eased values the
//! widgets animate with (graph scroll, charging pulse, VPN lock, sliding
//! highlights, Bluetooth arcs) and the output level meter (the default
//! sink's monitor, captured in-process, only while a widget shows it).
//!
//! Nothing here runs unless a widget needs it.

use std::collections::HashMap;
use std::sync::Arc;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};

use super::*;
use crate::bar::syspanel::PROFILES;
use crate::ui::anim::{Anim, Tween};
use crate::widgets::{Clock, Live, Series};

/// The graphs' newest point eases in over this long.
const SCROLL_S: f32 = 0.6;
/// What moves by itself (record, spectrum bars, level meter, graphs, rings)
/// redraws at most this often, all of it on one beat: 30 fps looks smooth,
/// and on beats of their own each would have the compositor compose the
/// monitor once more.
const VIS_FRAME: Duration = Duration::from_millis(33);
/// The vinyl record alone (no spectrum bars) at 20 fps: it turns once every
/// 10 s, so that still reads as smooth, for two thirds of the redraws.
const VINYL_FRAME: Duration = Duration::from_millis(50);
/// Vinyl: one turn every 10 s.
const SPIN_RAD_S: f32 = std::f32::consts::TAU / 10.0;
/// Charging pulse: one breath this long, every `PULSE_EVERY`.
const PULSE_S: f32 = 1.4;
const PULSE_EVERY: Duration = Duration::from_millis(2800);

/// Local time for the night widget.
pub fn local_clock() -> Clock {
    unsafe {
        let t = crate::tick::now();
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        Clock {
            minutes: tm.tm_hour as f32 * 60.0 + tm.tm_min as f32 + tm.tm_sec as f32 / 60.0,
            day_of_year: tm.tm_yday as u32 + 1,
            utc_offset: tm.tm_gmtoff as f32 / 3600.0,
            year: tm.tm_year + 1900,
            month: tm.tm_mon as u32 + 1,
            day: tm.tm_mday as u32,
            weekday: tm.tm_wday as u32,
        }
    }
}

/// How long a second hand's tick takes (it rests the rest of the second).
const TICK_S: f64 = 0.28;

/// The wall clock's seconds (local) with their fraction.
fn now_secs() -> f64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    d.as_secs_f64()
}

/// How far into this second's tick (0..1; 1 = resting).
fn tick_progress() -> f32 {
    ((now_secs().fract() / TICK_S).min(1.0)) as f32
}

/// How long until the next second starts (the next tick).
pub fn until_next_second() -> Duration {
    Duration::from_secs_f64((1.0 - now_secs().fract()).max(0.001))
}

/// The second hand (0..60): springs from the last second to this one with
/// a slight overshoot (like a quartz movement), then rests.
fn second_hand(still: bool) -> f32 {
    let t = now_secs();
    let s = (t.floor() as u64 % 60) as f32;
    if still {
        return s;
    }
    let p = tick_progress();
    // OutBack: past the mark a touch, then back.
    let (c1, c3) = (1.70158f32, 2.70158f32);
    let e = 1.0 + c3 * (p - 1.0).powi(3) + c1 * (p - 1.0).powi(2);
    let v = s - 1.0 + e;
    let v = if v < 0.0 { v + 60.0 } else { v };
    // (Quantised to 1/240 of the turn's tenths: identical frames are skipped.)
    (v * 40.0).round() / 40.0
}

/// `/proc/net/dev` -> (rx, tx) bytes of interface `iface`.
pub fn parse_net_dev(text: &str, iface: &str) -> Option<(u64, u64)> {
    text.lines().find_map(|l| {
        let (name, rest) = l.trim_start().split_once(':')?;
        if name != iface {
            return None;
        }
        let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        Some((*f.first()?, *f.get(8)?))
    })
}

/// Average current CPU clock and the fastest any core may go, GHz.
fn cpu_freq() -> (f32, f32) {
    let (mut sum, mut n, mut max) = (0u64, 0u64, 0u64);
    for e in std::fs::read_dir("/sys/devices/system/cpu").into_iter().flatten().flatten() {
        let p = e.path().join("cpufreq");
        let read = |f: &str| std::fs::read_to_string(p.join(f)).ok().and_then(|s| s.trim().parse::<u64>().ok());
        if let Some(cur) = read("scaling_cur_freq") {
            sum += cur;
            n += 1;
            max = max.max(read("cpuinfo_max_freq").unwrap_or(0));
        }
    }
    let ghz = |khz: u64| khz as f32 / 1e6;
    (if n > 0 { ghz(sum / n) } else { 0.0 }, ghz(max))
}

/// Peak level of the default output (and its samples, for the spectrum),
/// captured in-process (`services::capture`, no helper program).
pub struct PeakReader {
    out: std::fs::File,
    buf: Vec<u8>,
    /// A sample's first byte left over from an odd-length read.
    carry: Option<u8>,
}

impl PeakReader {
    pub fn spawn() -> Option<Self> {
        let out = crate::services::capture::spawn(crate::services::spectrum::RATE)?;
        Some(Self { out, buf: vec![0; 4096], carry: None })
    }

    pub fn fd(&self) -> RawFd {
        self.out.as_raw_fd()
    }

    /// Append what arrived to `samples` (-1..1); returns its peak. Err
    /// when the capture stopped.
    pub fn read(&mut self, samples: &mut Vec<f32>) -> Result<Option<f32>, ()> {
        let mut peak: Option<f32> = None;
        loop {
            match self.out.read(&mut self.buf) {
                Ok(0) => return Err(()),
                Ok(n) => {
                    let mut bytes: Vec<u8> = self.carry.take().into_iter().collect();
                    bytes.extend_from_slice(&self.buf[..n]);
                    if bytes.len() % 2 == 1 {
                        self.carry = bytes.pop();
                    }
                    let mut p = 0.0f32;
                    for c in bytes.as_chunks::<2>().0 {
                        let v = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
                        p = p.max(v.abs());
                        samples.push(v);
                    }
                    peak = Some(peak.unwrap_or(0.0).max(p));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(peak),
                Err(_) => return Err(()),
            }
        }
    }
}

/// Widget data and animations.
pub struct WData {
    pub series: Series,
    prev_net: Option<(String, u64, u64, Instant)>,
    scroll: Tween,
    pulse: Tween,
    pulse_at: Option<Instant>,
    lock: Tween,
    audio_sel: Tween,
    power_sel: Tween,
    level: Anim,
    bt: HashMap<String, Tween>,
    /// Stat rings (cpu, ram, disk, battery), gliding between samples.
    rings: [Tween; 4],
    /// They jumped to a new sample, still to be drawn.
    stepped: bool,
    /// An analog clock shows: its second hand ticks.
    pub clock_secs: bool,
    /// A game has the focus: what changes steps there instead of gliding,
    /// which takes up to sixty pictures a second.
    pub still: bool,
    /// The second hand's last drawn position (a change = a redraw).
    sec_drawn: f32,
    /// The album art the players show (its URL), the one before it while
    /// the new one fades in, and that fade.
    pub art_shown: Option<(String, Arc<Vec<u32>>)>,
    art_prev: Option<Arc<Vec<u32>>>,
    art_fade: Tween,
    pub peak: Option<PeakReader>,
    /// A capture ended: no new one before this.
    capture_after: Option<Instant>,
    /// Bands for the wave player (fed by the same reader).
    spectrum: crate::services::spectrum::Spectrum,
    /// A wave player is out (only then is the spectrum fed and stepped).
    bands_on: bool,
    /// The last beat: when what moves by itself was last redrawn.
    beat_at: Option<Instant>,
    /// What moved by itself since, to be drawn on the next one.
    owed: Vec<W>,
    /// What a click or the clock's tick moved: drawn at once.
    hurried: Vec<W>,
    /// A level meter shows: only then is the level followed.
    pub meter_on: bool,
    /// Vinyl spin: angle, angular velocity, and whether it should turn.
    spin: f32,
    spin_vel: f32,
    spin_on: bool,
    /// This frame's values (rebuilt by `step`).
    pub live: Live,
}

impl Default for WData {
    fn default() -> Self {
        Self {
            series: Series::default(),
            prev_net: None,
            scroll: Tween::out_cubic(1.0, SCROLL_S),
            pulse: Tween::new(0.0, PULSE_S),
            pulse_at: None,
            lock: Tween::out_cubic(0.0, 0.35),
            audio_sel: Tween::new(0.0, 0.28),
            power_sel: Tween::new(0.0, 0.28),
            level: Anim::spring(0.0, 900.0, 1.0),
            bt: HashMap::new(),
            rings: std::array::from_fn(|_| Tween::out_cubic(0.0, 0.6)),
            clock_secs: false,
            still: false,
            stepped: false,
            sec_drawn: -1.0,
            art_shown: None,
            art_prev: None,
            art_fade: Tween::out_cubic(1.0, 0.5),
            peak: None,
            capture_after: None,
            spectrum: Default::default(),
            bands_on: false,
            beat_at: None,
            owed: Vec::new(),
            hurried: Vec::new(),
            meter_on: false,
            spin: 0.0,
            spin_vel: 0.0,
            spin_on: false,
            live: Live { scroll: 1.0, ..Default::default() },
        }
    }
}

/// How long after the audio capture ends before another is tried: without a
/// sound server each one ends at once.
pub(super) const CAPTURE_RETRY: Duration = Duration::from_secs(10);

impl WData {
    pub(super) fn may_capture(&self, now: Instant) -> bool {
        self.capture_after.is_none_or(|after| now >= after)
    }

    /// A 2 s sample: append to the histories and scroll it in.
    pub fn push_sample(&mut self, s: &crate::services::sys::Stats) {
        self.series.cpu.push(s.cpu);
        self.series.ram.push(s.ram);
        let now = Instant::now();
        let dev = std::fs::read_to_string("/proc/net/dev").unwrap_or_default();
        match parse_net_dev(&dev, &s.route) {
            Some((rx, tx)) => {
                if let Some((iface, prx, ptx, t)) = &self.prev_net {
                    let dt = now.duration_since(*t).as_secs_f32().max(0.1);
                    if *iface == s.route {
                        self.series.rx.push(rx.saturating_sub(*prx) as f32 / dt);
                        self.series.tx.push(tx.saturating_sub(*ptx) as f32 / dt);
                    }
                }
                self.prev_net = Some((s.route.clone(), rx, tx, now));
            }
            None => {
                self.series.rx.push(0.0);
                self.series.tx.push(0.0);
            }
        }
        let (f, max) = cpu_freq();
        self.series.freq.push(f);
        self.series.freq_max = max;
        if self.series.cpu.len() > 1 {
            self.scroll.set(0.0);
            self.scroll.to(1.0);
            if self.still {
                self.scroll.set(1.0);
            }
        }
    }

    /// Point the animations at the current state.
    pub fn retarget(&mut self, stats: &crate::services::sys::Stats, snap: &crate::services::sys::Snapshot, pulse: bool) {
        self.lock.to(snap.vpns.iter().any(|v| v.active) as u8 as f32);
        if let Some(i) = snap.sinks.iter().position(|d| d.name == snap.sink) {
            self.audio_sel.to(i as f32);
        }
        if let Some(i) = PROFILES.iter().position(|(id, _)| *id == snap.profile) {
            self.power_sel.to(i as f32);
        }
        for d in &snap.bt {
            let target = if d.connected { d.battery.map_or(1.0, |b| b as f32 / 100.0) } else { 0.0 };
            self.bt.entry(d.mac.clone()).or_insert_with(|| Tween::out_cubic(0.0, 0.7)).to(target);
        }
        self.bt.retain(|m, _| snap.bt.iter().any(|d| d.mac == *m));
        // (CPU from the graphs' sampler when it runs, as the widget shows.)
        let cpu = if self.series.cpu.len() > 0 { self.series.cpu.last() } else { stats.cpu };
        let targets = [cpu, stats.ram, stats.disk, stats.battery.map_or(0.0, |b| b.0)];
        for (t, v) in self.rings.iter_mut().zip(targets) {
            t.to(v.clamp(0.0, 1.0));
            if self.still && t.is_active() {
                self.stepped = true;
                t.set(v.clamp(0.0, 1.0));
            }
        }
        let charging = pulse && !self.still && stats.battery.is_some_and(|(_, c)| c);
        if charging && !self.pulse.is_active() && self.pulse_at.is_none_or(|t| Instant::now() >= t) {
            self.pulse.set(0.0);
            self.pulse.to(1.0);
            self.pulse_at = Some(Instant::now() + PULSE_EVERY);
        }
        if !charging {
            self.pulse_at = None;
        }
    }

    /// The current track's art (`cur`, once scaled) for track `url`: a new
    /// track's art fades in over the old one; while it loads the old one
    /// stays (no placeholder flash); no art at all clears it.
    pub fn track_art(&mut self, url: &str, cur: Option<&Arc<Vec<u32>>>) {
        if url.is_empty() {
            self.art_shown = None;
            self.art_prev = None;
            return;
        }
        let Some(c) = cur else { return };
        match &self.art_shown {
            Some((u, p)) if u == url => {
                // The same track at another size: swap in, no fade.
                if !Arc::ptr_eq(p, c) {
                    self.art_shown = Some((url.to_string(), c.clone()));
                }
            }
            _ => {
                self.art_prev = self.art_shown.take().map(|(_, p)| p);
                self.art_shown = Some((url.to_string(), c.clone()));
                if self.art_prev.is_some() {
                    self.art_fade.set(0.0);
                    self.art_fade.to(1.0);
                }
            }
        }
    }

    /// A new peak level from the meter.
    pub fn set_level(&mut self, peak: f32) {
        // Perceptual-ish: a square root lifts quiet passages.
        self.level.to(peak.clamp(0.0, 1.0).sqrt());
    }

    /// Advance the record; true while it turns.
    pub fn step_spin(&mut self, dt: f32) -> bool {
        let target = if self.spin_on { SPIN_RAD_S } else { 0.0 };
        // Spins up / coasts down over about a second.
        self.spin_vel += (target - self.spin_vel) * (1.0 - (-dt * 2.2).exp());
        if !self.spin_on && self.spin_vel < 0.005 {
            self.spin_vel = 0.0;
        }
        self.spin = (self.spin + self.spin_vel * dt).rem_euclid(std::f32::consts::TAU);
        self.live.spin = self.spin;
        self.spin_vel > 0.0
    }

    /// Advance the spectrum; true if the bars moved.
    pub fn step_bands(&mut self, dt: f32) -> bool {
        let moved = self.spectrum.step(dt);
        if moved {
            self.live.bands = self.spectrum.bands.to_vec();
        }
        moved
    }

    pub fn set_spin(&mut self, on: bool) {
        self.spin_on = on;
    }

    /// What the capture heard: the level for a meter, samples for the bands.
    fn heard(&mut self, level: f32, samples: &[f32]) {
        if self.meter_on {
            self.set_level(level);
        }
        if self.bands_on {
            self.spectrum.push(samples);
        }
    }

    /// Something other than the record and the bars moves by itself.
    fn ambient(&self) -> bool {
        [&self.scroll, &self.pulse].into_iter().chain(&self.rings).any(|t| t.is_active()) || self.level.is_active()
    }

    /// How far apart the beats are: slower for a record turning alone.
    fn beat(&self) -> Duration {
        if self.bands_on || self.ambient() {
            VIS_FRAME
        } else {
            VINYL_FRAME
        }
    }

    /// Until the next beat; nothing where the last is long past.
    fn until_beat(&self, now: Instant) -> Duration {
        self.beat_at.map_or(Duration::ZERO, |t| self.beat().saturating_sub(now.saturating_duration_since(t)))
    }

    /// The widgets to draw at `now`, of all that moved: what a click moved at
    /// once, the rest on the beat, and none of it left out.
    fn due(&mut self, now: Instant) -> Vec<W> {
        let mut draw = std::mem::take(&mut self.hurried);
        if !self.owed.is_empty() && self.until_beat(now).is_zero() {
            self.beat_at = Some(now);
            draw.append(&mut self.owed);
        }
        self.owed.retain(|w| !draw.contains(w));
        draw
    }

    /// Advance; the widgets whose look moved (`due` says when to draw them).
    pub fn step(&mut self, dt: f32) -> Vec<W> {
        let mut ambient = Vec::new();
        for (moved, ws) in [
            (self.scroll.step(dt), &[W::Stats, W::Net, W::Power][..]),
            (self.pulse.step(dt), &[W::Stats]),
            (self.level.step(dt), &[W::Audio]),
            (self.rings.iter_mut().fold(std::mem::take(&mut self.stepped), |m, t| t.step(dt) | m), &[W::Stats]),
        ] {
            ambient.extend(ws.iter().filter(|_| moved));
        }
        let mut moved = Vec::new();
        let mut mark = |m: bool, ws: &[W]| moved.extend(ws.iter().filter(|_| m));
        mark(self.lock.step(dt), &[W::Net]);
        mark(self.audio_sel.step(dt), &[W::Audio]);
        mark(self.power_sel.step(dt), &[W::Power]);
        let mut bt = false;
        for t in self.bt.values_mut() {
            bt |= t.step(dt);
        }
        mark(bt, &[W::Bt]);
        let sec = self.clock_secs.then(|| second_hand(self.still));
        if let Some(s) = sec {
            if s != self.sec_drawn {
                self.sec_drawn = s;
                mark(true, &[W::Clock]);
            }
        }
        mark(self.art_fade.step(dt), &[W::Np]);
        if !self.art_fade.is_active() {
            self.art_prev = None;
        }
        let pulse = if self.pulse.is_active() { self.pulse.value() } else { 0.0 };
        self.live = Live {
            scroll: self.scroll.value(),
            pulse,
            lock: self.lock.value(),
            audio_sel: self.audio_sel.value(),
            power_sel: self.power_sel.value(),
            level: self.level.value(),
            bt: self.bt.iter().map(|(m, t)| (m.clone(), t.value())).collect(),
            spin: self.spin,
            bands: self.spectrum.bands.to_vec(),
            rings: Some(std::array::from_fn(|k| self.rings[k].value())),
            sec,
            art_prev: self.art_prev.clone(),
            art_fade: self.art_fade.value(),
        };
        self.hurried.extend(&moved);
        self.owed.extend(&ambient);
        moved.extend(ambient);
        moved
    }

    /// A glide that follows a click (highlight, lock, Bluetooth arc), a new
    /// track or the clock's tick. New readings are none: what they move goes
    /// by the beat.
    pub fn interactive_active(&self) -> bool {
        self.audio_sel.is_active()
            || self.power_sel.is_active()
            || self.lock.is_active()
            || self.bt.values().any(|t| t.is_active())
            || self.art_fade.is_active()
            || (self.clock_secs && !self.still && tick_progress() < 1.0)
    }

    pub fn debug(&self) -> String {
        format!(
            "scroll={} pulse={} lock={} asel={} psel={} level={} bt={} spin={}/{} bands={}",
            self.scroll.is_active(),
            self.pulse.is_active(),
            self.lock.is_active(),
            self.audio_sel.is_active(),
            self.power_sel.is_active(),
            self.level.is_active(),
            self.bt.values().any(|t| t.is_active()),
            self.spin_on,
            self.spin_vel,
            self.bands_on && self.peak.is_some() && self.spectrum.busy()
        )
    }

    pub fn active(&self) -> bool {
        self.interactive_active()
            || self.ambient()
            || !self.owed.is_empty()
            || self.spin_on
            || self.spin_vel > 0.0
            || (self.bands_on && self.peak.is_some() && self.spectrum.busy())
    }
}

impl AppState {
    /// Per frame: start/stop the level meter with the audio widget, aim
    /// the animations, advance them, redraw the sys widgets if they moved.
    pub(super) fn step_wdata(&mut self, dt: f32) -> bool {
        let needs = self.widget_needs();
        let wave = needs.wave;
        // Audio capture only runs for the designs that show live audio: the wave
        // player and the audio meter.
        let want_peak = needs.capture;
        if want_peak && self.wdata.peak.is_none() && self.wdata.may_capture(Instant::now()) {
            self.wdata.peak = PeakReader::spawn();
        } else if !want_peak && self.wdata.peak.is_some() {
            self.wdata.peak = None;
            self.wdata.set_level(0.0);
        }
        let url = self.model.np.art_url.clone();
        let cur = self.art_scaled.iter().filter(|(u, _, _)| *u == url).max_by_key(|(_, s, _)| *s).map(|(_, _, px)| px.clone());
        self.wdata.track_art(&url, cur.as_ref());
        self.wdata.clock_secs = needs.second_hand;
        self.wdata.still = self.model.comp.fullscreen;
        self.wdata.meter_on = needs.meter;
        if !needs.meter {
            self.wdata.set_level(0.0);
        }
        self.wdata.retarget(&self.sys_stats, &self.sys_snap, needs.stats);
        let moved_ws = self.wdata.step(dt);
        let moved = !moved_ws.is_empty();
        let round = wave || needs.vinyl;
        self.wdata.set_spin(round && self.model.np.playing);
        let spun = self.wdata.step_spin(dt);
        self.wdata.bands_on = wave;
        let bars = wave && self.wdata.step_bands(dt);
        if spun || bars {
            self.wdata.owed.push(W::Np);
        }
        for w in self.wdata.due(Instant::now()) {
            self.outs.iter_mut().for_each(|o| o.drop_mut(Kind::W(w)).surf.change = Change::Full);
        }
        moved || spun || bars
    }

    /// How long the main loop may sleep while only ambient motion runs
    /// (record, bars, meter, graph scroll): until the next of their capped
    /// frames is due — not every display frame. Never under 8 ms (a frame
    /// that comes due but has nothing new mustn't turn into a busy loop).
    pub fn ambient_wait_ms(&self) -> i32 {
        let d = &self.wdata;
        let vis = d.spin_on || d.spin_vel > 0.0 || (d.bands_on && d.peak.is_some() && d.spectrum.busy());
        if d.interactive_active() || !(vis || d.ambient() || !d.owed.is_empty()) {
            return 16;
        }
        // (Rounded up: woken just short of the beat, it would miss it.)
        (d.until_beat(Instant::now()).as_micros().div_ceil(1000) as i32).clamp(8, 50)
    }

    /// An analog clock shows: wake when the next second starts (its tick).
    pub fn next_clock_deadline(&self) -> Option<Duration> {
        self.wdata.clock_secs.then(until_next_second)
    }

    pub(super) fn dirty_sys_widgets(&mut self) {
        for o in &mut self.outs {
            for w in Kind::Sys.widgets() {
                o.drop_mut(Kind::W(*w)).surf.change = Change::Full;
            }
        }
    }

    pub fn peak_fd(&self) -> Option<RawFd> {
        self.wdata.peak.as_ref().map(|p| p.fd())
    }

    /// The level meter has data.
    pub fn on_peak_readable(&mut self) {
        let Some(p) = self.wdata.peak.as_mut() else { return };
        let mut samples = Vec::new();
        match p.read(&mut samples) {
            Ok(Some(level)) => {
                self.wdata.heard(level, &samples);
            }
            Ok(None) => {}
            Err(()) => {
                eprintln!("xiq: audio capture stopped");
                self.capture_ended();
            }
        }
    }

    /// The level meter rests, and a new capture waits a while.
    pub(super) fn capture_ended(&mut self) {
        self.wdata.peak = None;
        self.wdata.set_level(0.0);
        self.wdata.capture_after = Some(Instant::now() + CAPTURE_RETRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_dev_counters() {
        let t = "Inter-|   Receive  |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets\n\
                 lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\n enp2s0: 123456 10 0 0 0 0 0 0 654321 20 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(t, "enp2s0"), Some((123456, 654321)));
        assert_eq!(parse_net_dev(t, "wlan0"), None);
    }

    /// What a charging machine's new sample sets going on a clock with a
    /// second hand, rings and graphs.
    fn sampled(still: bool) -> WData {
        let mut d = WData { still, clock_secs: true, ..Default::default() };
        let s = crate::services::sys::Stats { cpu: 0.5, ram: 0.4, battery: Some((0.7, true)), ..Default::default() };
        d.push_sample(&s);
        d.push_sample(&s);
        d.retarget(&s, &Default::default(), true);
        d
    }

    #[test]
    fn accepts_a_new_sample_during_a_game_as_one_picture() {
        let mut d = sampled(true);
        assert!(!d.active(), "nothing glides");
        assert!(d.step(0.0).contains(&W::Stats), "drawn once");
        assert_eq!(d.live.rings.unwrap()[1], 0.4);
        assert!(!d.step(0.01).contains(&W::Stats), "and no more");
        assert_eq!(second_hand(true).fract(), 0.0);
    }

    #[test]
    fn rejects_stepping_outside_a_game() {
        let mut d = sampled(false);
        assert!(d.active());
        assert!(d.step(0.01).contains(&W::Stats));
        assert!(d.live.rings.unwrap()[1] < 0.4, "still on its way");
    }

    /// How often stats and the clock are drawn in the second after a sample,
    /// stepped at 160 Hz, a click's glide going on as well if `clicked`.
    fn drawn(clicked: bool) -> (usize, usize) {
        let (mut d, t0) = (sampled(false), Instant::now());
        let (mut stats, mut power) = (0, 0);
        for k in 0..160 {
            if clicked && k % 40 == 0 {
                d.power_sel.set(0.0);
                d.power_sel.to(1.0);
            }
            d.step(1.0 / 160.0);
            let due = d.due(t0 + Duration::from_micros(6250) * k);
            stats += due.contains(&W::Stats) as usize;
            power += due.contains(&W::Power) as usize;
        }
        (stats, power)
    }

    #[test]
    fn accepts_new_readings_at_the_beat_even_as_something_clicked_glides() {
        assert!((15..=31).contains(&drawn(false).0), "{:?}", drawn(false));
        assert!(drawn(true).0 <= 31, "{:?}", drawn(true));
    }

    #[test]
    fn rejects_a_click_from_waiting_for_the_beat() {
        assert!(drawn(true).1 > 120, "every step while it glides: {:?}", drawn(true));
    }

    #[test]
    fn the_last_of_a_glide_is_drawn_though_it_ends_between_beats() {
        let (mut d, t0) = (WData::default(), Instant::now());
        d.owed.push(W::Stats);
        assert_eq!(d.due(t0), [W::Stats]);
        d.owed.push(W::Stats);
        assert!(d.due(t0 + Duration::from_millis(5)).is_empty());
        assert!(d.active(), "still owed");
        assert_eq!(d.due(t0 + Duration::from_millis(60)), [W::Stats]);
        assert!(!d.active());
    }

    #[test]
    fn accepts_the_level_for_a_meter_that_shows() {
        let mut d = WData { meter_on: true, ..Default::default() };
        d.heard(0.5, &[0.0; 8]);
        assert!(d.active());
    }

    #[test]
    fn rejects_the_level_with_no_meter_to_show_it() {
        let mut d = WData::default();
        d.heard(0.5, &[0.0; 8]);
        assert!(!d.active(), "nothing moves");
    }

    #[test]
    fn samples_scroll_in_and_highlights_glide() {
        let mut d = WData::default();
        let s = crate::services::sys::Stats { cpu: 0.5, ..Default::default() };
        d.push_sample(&s);
        d.push_sample(&s);
        assert!(d.active(), "second sample scrolls in");
        let snap = crate::services::sys::Snapshot { profile: "power-saver".into(), ..Default::default() };
        d.retarget(&s, &snap, false);
        assert!(d.step(0.05).contains(&W::Power), "the power widget moves");
        assert!(d.live.power_sel > 0.0 && d.live.power_sel < 2.0, "glides toward the 3rd pill");
        for _ in 0..60 {
            d.step(1.0 / 60.0);
        }
        assert_eq!((d.live.scroll, d.live.power_sel), (1.0, 2.0));
    }

    /// Nothing that moves by itself waits for an applet's slower beat.
    #[test]
    fn a_wallpaper_arriving_is_not_held_to_a_record_s_beat() {
        let mut app = AppState::default();
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        app.wdata.spin_vel = 1.0;
        for _ in 0..60 {
            app.step_colours(0.05); // (until it rests on the theme's)
        }
        assert!(app.only_visualizer());
        app.wall.match_colours = true;
        app.outs[0].wall.colours = crate::services::wallpaper::palette(&[0xffe06020; 1000]);
        app.step_colours(0.0);
        assert!(!app.only_visualizer(), "its colours turn");
    }
}
