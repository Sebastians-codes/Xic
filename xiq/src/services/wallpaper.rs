//! Wallpaper images, off the main thread: listing the folder, decoding a
//! wallpaper cover-scaled to a screen, and thumbnails for the carousel
//! (cached raw in `~/.cache/xiq/thumbs`, so reopening it is instant).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use super::arrival::{Arrival, Field};
use crate::config::{accents::Colours, Rgba};

/// Thumbnail size (16:9).
pub const THUMB_W: u32 = 512;
pub const THUMB_H: u32 = 288;

pub enum Job {
    /// Decode `path` cover-scaled to `w`×`h` for output `out`.
    Full { path: PathBuf, w: u32, h: u32, out: usize },
    /// Works out how the next picture comes to output `out`, `w`×`h`: from
    /// there, in shares of it.
    Field { way: Arrival, w: u32, h: u32, out: usize, from: (f32, f32), seed: u32 },
    /// Thumbnails for these, in order.
    Thumbs(Vec<PathBuf>),
    /// This one so large, for the picker.
    Sharp { path: PathBuf, w: u32, h: u32 },
}

pub enum Done {
    /// `pal`: from its thumbnail — what the picker computes too, so the
    /// candidates match.
    Full { path: PathBuf, out: usize, px: Option<Arc<Vec<u32>>>, w: u32, h: u32, pal: Option<Palette> },
    Field { out: usize, w: u32, h: u32, field: Arc<Field> },
    Thumb { path: PathBuf, px: Option<Arc<Vec<u32>>> },
    Sharp { path: PathBuf, px: Arc<Vec<u32>> },
}

pub struct Loader {
    tx: Sender<Job>,
    rx: Receiver<Done>,
    wake: OwnedFd,
}

/// Image files in `dir`, sorted by name.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
        })
        .collect();
    v.sort();
    v
}

/// Box-filtered cover scale of RGBA `src` (`sw`×`sh`) to `w`×`h`,
/// premultiplied, opaque.
pub fn cover_scale(src: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u32> {
    let mut out = vec![0u32; (w * h) as usize];
    if sw == 0 || sh == 0 || w == 0 || h == 0 {
        return out;
    }
    // Source window with the target's aspect, centred.
    let (sa, ta) = (sw as f64 / sh as f64, w as f64 / h as f64);
    let (cw, ch) = if sa > ta { ((sh as f64 * ta) as u32, sh) } else { (sw, (sw as f64 / ta) as u32) };
    let (ox, oy) = ((sw - cw) / 2, (sh - ch) / 2);
    let (kx, ky) = (cw as f64 / w as f64, ch as f64 / h as f64);
    for y in 0..h {
        let y0 = oy + (y as f64 * ky) as u32;
        let y1 = (oy + ((y + 1) as f64 * ky).ceil() as u32).min(oy + ch).max(y0 + 1);
        for x in 0..w {
            let x0 = ox + (x as f64 * kx) as u32;
            let x1 = (ox + ((x + 1) as f64 * kx).ceil() as u32).min(ox + cw).max(x0 + 1);
            // Box filter, sampled sparsely for big downscales (≤ 4×4 taps).
            let (stx, sty) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut sy = y0;
            while sy < y1 {
                let mut sx = x0;
                while sx < x1 {
                    let i = ((sy.min(sh - 1) * sw + sx.min(sw - 1)) * 4) as usize;
                    r += src[i] as u32;
                    g += src[i + 1] as u32;
                    b += src[i + 2] as u32;
                    n += 1;
                    sx += stx;
                }
                sy += sty;
            }
            out[(y * w + x) as usize] = 0xFF00_0000 | (r / n) << 16 | (g / n) << 8 | (b / n);
        }
    }
    out
}

/// A colour's hue and chroma in OKLCH (perceptual: equal steps look
/// equal). Lightness is chosen where it's used, against the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HueChroma {
    /// Degrees.
    pub h: f32,
    pub c: f32,
}

/// A wallpaper's colours: accent candidates (best first, up to 3) and the
/// secondary.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub accents: Vec<HueChroma>,
    pub secondary: HueChroma,
}

/// Colours for a wallpaper (`px`: opaque 0xAARRGGBB), found in OKLCH. Accent
/// candidates are colourful hues that are *present but not dominant* (an
/// accent stands out against the picture), most colourful first; the
/// dominant hue is the secondary (ties the theme to it) and the last
/// candidate. `None` without real colour.
pub fn palette(px: &[u32]) -> Option<Palette> {
    const BINS: usize = 36; // 10° each
    let step = (px.len() / 40_000).max(1);
    let mut n = [0f64; BINS];
    let mut wc = [0f64; BINS]; // chroma-weighted presence
    let mut vec_ab = [(0f64, 0f64); BINS]; // for the circular mean hue
    for &p in px.iter().step_by(step) {
        let (l, a, b) = oklab([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        let c = (a * a + b * b).sqrt();
        // Greys and near-black carry no hue worth taking.
        if c < 0.045 || l < 0.2 {
            continue;
        }
        let h = b.atan2(a).to_degrees().rem_euclid(360.0);
        let k = ((h / 360.0 * BINS as f64) as usize).min(BINS - 1);
        n[k] += 1.0;
        wc[k] += c;
        vec_ab[k].0 += a;
        vec_ab[k].1 += b;
    }
    let colourful: f64 = n.iter().sum();
    let samples = (px.len() / step) as f64;
    if colourful < 0.01 * samples {
        return None;
    }
    let around = |v: &[f64; BINS], k: usize| v[k] + 0.5 * (v[(k + BINS - 1) % BINS] + v[(k + 1) % BINS]);
    let dominant = (0..BINS).max_by(|x, y| around(&wc, *x).total_cmp(&around(&wc, *y)))?;
    let hue_dist = |x: usize, y: usize| {
        let d = (x as i64 - y as i64).unsigned_abs() as usize;
        d.min(BINS - d)
    };
    // Mean hue / chroma of a bin and its neighbours.
    let colour = |k: usize| {
        let (mut a, mut b, mut c, mut m) = (0.0, 0.0, 0.0, 0.0);
        for j in [(k + BINS - 1) % BINS, k, (k + 1) % BINS] {
            a += vec_ab[j].0;
            b += vec_ab[j].1;
            c += wc[j];
            m += n[j];
        }
        HueChroma { h: b.atan2(a).to_degrees().rem_euclid(360.0) as f32, c: (c / m.max(1.0)) as f32 }
    };
    // Candidates: hues ≥ 40° from the dominant one and from each other,
    // with a real presence (≥ 1% of the colourful part).
    let score = |k: usize| (wc[k] / n[k]) * (n[k] / colourful).powf(0.25);
    let mut ks: Vec<usize> = (0..BINS).filter(|k| hue_dist(*k, dominant) >= 4 && n[*k] >= 0.01 * colourful).collect();
    ks.sort_by(|x, y| score(*y).total_cmp(&score(*x)));
    let mut picked: Vec<usize> = Vec::new();
    for k in ks {
        if picked.len() < 2 && picked.iter().all(|p| hue_dist(*p, k) >= 4) {
            picked.push(k);
        }
    }
    // Too few: relax (a smaller presence, closer hues).
    if picked.len() < 2 {
        let mut more: Vec<usize> = (0..BINS)
            .filter(|k| hue_dist(*k, dominant) >= 3 && n[*k] >= 0.005 * colourful && !picked.contains(k))
            .collect();
        more.sort_by(|x, y| score(*y).total_cmp(&score(*x)));
        for k in more {
            if picked.len() < 2 && picked.iter().all(|p| hue_dist(*p, k) >= 3) {
                picked.push(k);
            }
        }
    }
    picked.push(dominant);
    let mut accents: Vec<HueChroma> = picked.into_iter().map(colour).collect();
    // Always three: what's still missing comes from colour harmony with
    // the dominant hue — its complement, then a triad partner.
    let dom = colour(dominant);
    for turn in [180.0f32, 120.0, 240.0, 60.0, 300.0] {
        if accents.len() >= 3 {
            break;
        }
        let h = (dom.h + turn).rem_euclid(360.0);
        let far = |a: &HueChroma| ((a.h - h + 540.0) % 360.0 - 180.0).abs() >= 40.0;
        if accents.iter().all(far) {
            accents.insert(accents.len() - 1, HueChroma { h, c: dom.c.max(0.1) });
        }
    }
    Some(Palette { accents, secondary: dom })
}

/// Final colours on a background: the accent at a lightness that stands
/// off `bg` the same for every hue (light on dark, dark on light), as
/// colourful as sRGB allows there; the secondary quiet, near the background.
pub fn tones(accent: HueChroma, secondary: HueChroma, bg: [u8; 3]) -> ([u8; 3], [u8; 3]) {
    let dark = oklab(bg).0 < 0.6;
    let (la, ls) = if dark { (0.75, 0.40) } else { (0.52, 0.82) };
    let a = from_lch(la, (accent.c * 1.3).clamp(0.10, 0.20) as f64, accent.h as f64);
    let s = from_lch(ls, (secondary.c * 0.6).clamp(0.03, 0.07) as f64, secondary.h as f64);
    (a, s)
}

/// Less chroma than this is no colour to see.
const GREY: f64 = 0.03;

/// Two more to go with an accent that no wallpaper gave: as light and as
/// colourful, a third of the way round the wheel each. A grey one has paler
/// ones of itself.
pub fn beside(accent: [u8; 3], bg: [u8; 3]) -> [[u8; 3]; 2] {
    let (l, a, b) = oklab(accent);
    let c = a.hypot(b);
    if c < GREY {
        let paler = |part: f32| std::array::from_fn(|k| (f32::from(accent[k]) + (f32::from(bg[k]) - f32::from(accent[k])) * part).round() as u8);
        return [0.3, 0.55].map(paler);
    }
    let h = b.atan2(a).to_degrees();
    [120.0, 240.0].map(|turn| from_lch(l, c, h + turn))
}

fn to_lin(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_lin(c: f64) -> f64 {
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB -> Oklab (L, a, b).
pub fn oklab(c: [u8; 3]) -> (f64, f64, f64) {
    let (r, g, b) = (to_lin(c[0]), to_lin(c[1]), to_lin(c[2]));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    (
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    )
}

/// Oklab -> linear sRGB (may be out of gamut).
fn oklab_lin(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let l_ = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m_ = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s_ = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    (
        4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_,
        -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_701 * s_,
    )
}

/// OKLCH -> sRGB, lowering chroma (keeping lightness and hue) until it fits.
fn from_lch(l: f64, mut c: f64, h: f64) -> [u8; 3] {
    let (sh, ch) = h.to_radians().sin_cos();
    loop {
        let (r, g, b) = oklab_lin(l, c * ch, c * sh);
        let ok = |v: f64| (-1e-4..=1.0001).contains(&v);
        if (ok(r) && ok(g) && ok(b)) || c <= 0.0 {
            let q = |v: f64| (from_lin(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
            return [q(r), q(g), q(b)];
        }
        c = (c - 0.005).max(0.0);
    }
}

fn thumb_cache(path: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok()?.hash(&mut h);
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join(format!("xiq/thumbs/{:016x}-{THUMB_W}x{THUMB_H}.raw", h.finish())))
}

fn decode(path: &Path) -> Option<crate::bar::art::Image> {
    crate::bar::art::decode(&std::fs::read(path).ok()?)
}

impl Palette {
    /// What xiq is drawn in with this wallpaper: the accent that was picked
    /// for it, else its first, and the two that are left, as light as `bg`
    /// asks for; the secondary as see-through as `track` is.
    pub fn taken(&self, picked: Option<u8>, [r, g, b, _]: Rgba, track: Rgba) -> Option<Colours> {
        let at = Some(usize::from(picked.unwrap_or(0))).filter(|at| *at < self.accents.len()).unwrap_or(0);
        let tone = |of: &HueChroma| tones(*of, self.secondary, [r, g, b]);
        let solid = |[r, g, b]: [u8; 3]| [r, g, b, 255];
        let (accent, [sr, sg, sb]) = tone(self.accents.get(at)?);
        let mut all = Colours::with(solid(accent), [sr, sg, sb, track[3]]);
        let left = self.accents.iter().enumerate().filter(|(k, _)| *k != at);
        for (other, (_, left)) in all.others.iter_mut().zip(left) {
            *other = solid(tone(left).0);
        }
        Some(all)
    }
}

/// It small (`THUMB_W` by `THUMB_H`), if it was ever made so.
pub fn small(path: &Path) -> Option<Arc<Vec<u32>>> {
    let bytes = std::fs::read(thumb_cache(path)?).ok()?;
    let whole = bytes.len() == (THUMB_W * THUMB_H * 4) as usize;
    whole.then(|| Arc::new(bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()))
}

fn thumb(path: &Path) -> Option<Arc<Vec<u32>>> {
    if let Some(px) = small(path) {
        return Some(px);
    }
    let cache = thumb_cache(path);
    let img = decode(path)?;
    let px = cover_scale(&img.rgba, img.w, img.h, THUMB_W, THUMB_H);
    if let Some(c) = cache {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
        let _ = std::fs::write(c, bytes);
    }
    Some(Arc::new(px))
}

impl Loader {
    pub fn spawn() -> Option<Self> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, jobs) = channel::<Job>();
        let (done_tx, rx) = channel();
        std::thread::Builder::new()
            .name("xiq-wallpaper".into())
            .spawn(move || {
                let poke = || unsafe { libc::write(wake_w.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
                for job in jobs {
                    match job {
                        Job::Full { path, w, h, out } => {
                            let px = decode(&path).map(|img| Arc::new(cover_scale(&img.rgba, img.w, img.h, w, h)));
                            let pal = thumb(&path).and_then(|t| palette(&t));
                            if done_tx.send(Done::Full { path, out, px, w, h, pal }).is_err() {
                                break;
                            }
                            poke();
                        }
                        Job::Field { way, w, h, out, from, seed } => {
                            let field = Arc::new(Field::new(way, (w, h), from, seed));
                            if done_tx.send(Done::Field { out, w, h, field }).is_err() {
                                break;
                            }
                            poke();
                        }
                        Job::Sharp { path, w, h } => {
                            let Some(img) = decode(&path) else { continue };
                            let px = Arc::new(cover_scale(&img.rgba, img.w, img.h, w, h));
                            if done_tx.send(Done::Sharp { path, px }).is_err() {
                                break;
                            }
                            poke();
                        }
                        Job::Thumbs(paths) => {
                            for path in paths {
                                let px = thumb(&path);
                                if done_tx.send(Done::Thumb { path, px }).is_err() {
                                    return;
                                }
                                poke();
                            }
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { tx, rx, wake })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    pub fn send(&self, j: Job) {
        let _ = self.tx.send(j);
    }

    pub fn take(&self) -> Vec<Done> {
        let mut sink = [0u8; 64];
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_scale_crops_to_aspect_and_averages() {
        // 4x2 source: left half black, right half white -> 2x2 crops the
        // middle: one black, one white column.
        let mut src = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            for x in 2..4 {
                let i = (y * 4 + x) * 4;
                src[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let out = cover_scale(&src, 4, 2, 2, 2);
        assert_eq!(out, [0xFF000000, 0xFFFFFFFF, 0xFF000000, 0xFFFFFFFF]);
    }

    #[test]
    fn palette_picks_a_standout_accent_and_skips_grey() {
        let hue = |c: [u8; 3]| {
            let (_, a, b) = oklab(c);
            b.atan2(a).to_degrees().rem_euclid(360.0) as f32
        };
        let near = |x: f32, y: f32| ((x - y + 540.0) % 360.0 - 180.0).abs() < 20.0;
        let (orange, blue, green) = (0xFFE0_6020u32, 0xFF20_60E0u32, 0xFF30_C050u32);
        // Grey, lots of orange, some blue, a bit less green: blue first,
        // then green, then the orange; orange is the secondary.
        let mut px = vec![0xFF80_8080u32; 1000];
        px[..300].fill(orange);
        px[300..340].fill(blue);
        px[340..360].fill(green);
        let p = palette(&px).unwrap();
        assert_eq!(p.accents.len(), 3);
        assert!(near(p.accents[2].h, hue([0xE0, 0x60, 0x20])), "dominant last: {p:?}");
        assert!(p.accents[..2].iter().any(|a| near(a.h, hue([0x20, 0x60, 0xE0]))), "blue offered: {p:?}");
        assert!(p.accents[..2].iter().any(|a| near(a.h, hue([0x30, 0xC0, 0x50]))), "green offered: {p:?}");
        assert!(near(p.secondary.h, hue([0xE0, 0x60, 0x20])));
        // One colour family: that's the (only) accent. A speck doesn't count.
        let mut one = vec![0xFF80_8080u32; 1000];
        one[..300].fill(orange);
        one[999] = blue;
        let p = palette(&one).unwrap();
        assert_eq!(p.accents.len(), 3, "always three");
        assert!(near(p.accents[2].h, hue([0xE0, 0x60, 0x20])), "the dominant last");
        assert!(near(p.accents[0].h, (hue([0xE0, 0x60, 0x20]) + 180.0) % 360.0), "then its complement: {p:?}");
        // All grey: nothing.
        assert!(palette(&vec![0xFF60_6060u32; 1000]).is_none());
    }

    #[test]
    fn a_wallpaper_s_picked_accent_is_taken_or_else_its_first() {
        let hue = |h| HueChroma { h, c: 0.15 };
        let palette = Palette { accents: vec![hue(30.0), hue(150.0), hue(260.0)], secondary: hue(30.0) };
        let (dark, track) = ([0x1c, 0x1c, 0x22, 255], [1, 2, 3, 77]);
        let tone = |k: usize| {
            let ([r, g, b], _) = tones(palette.accents[k], palette.secondary, [0x1c, 0x1c, 0x22]);
            [r, g, b, 255]
        };
        let taken = |picked| palette.taken(picked, dark, track).map(|c| (c.accent, c.others));
        assert_eq!(taken(None), Some((tone(0), [tone(1), tone(2)])));
        assert_eq!(taken(Some(1)), Some((tone(1), [tone(0), tone(2)])), "the others are those that are left");
        assert_eq!(taken(Some(2)), Some((tone(2), [tone(0), tone(1)])));
        assert_eq!(taken(Some(9)), taken(None), "one it no longer offers");
        assert_eq!(palette.taken(None, dark, track).map(|c| c.track[3]), Some(77));
    }

    #[test]
    fn two_more_are_as_light_as_the_accent_and_far_from_it_and_a_grey_one_has_greys() {
        let hue = |c| {
            let (_, a, b) = oklab(c);
            b.atan2(a).to_degrees()
        };
        for accent in [[0xd8, 0x64, 0x7e], [0x8f, 0xb0, 0xe8], [0x7f, 0xc0, 0x6a]] {
            let all = beside(accent, [0x1c, 0x1c, 0x22]);
            let apart = |x: f64, y: f64| ((x - y + 540.0) % 360.0 - 180.0).abs();
            for other in all {
                assert!((oklab(other).0 - oklab(accent).0).abs() < 0.03, "{accent:?} {other:?}");
                assert!(apart(hue(other), hue(accent)) > 90.0, "{accent:?} {other:?}");
            }
            assert!(apart(hue(all[0]), hue(all[1])) > 90.0);
        }
        let [one, two] = beside([0xe1; 3], [0x1c; 3]);
        assert!(one[0] == one[1] && one[1] == one[2] && 0xe1 > one[0] && one[0] > two[0] && two[0] > 0x50, "{one:?} {two:?}");
    }

    #[test]
    fn every_accent_is_equally_light_on_the_panel() {
        let dark = [0x1c, 0x1c, 0x22];
        let l = |h: f32| oklab(tones(HueChroma { h, c: 0.15 }, HueChroma { h, c: 0.05 }, dark).0).0;
        for h in [30.0, 100.0, 150.0, 260.0, 320.0] {
            assert!((l(h) - 0.75).abs() < 0.02, "hue {h}: L {}", l(h));
        }
        // On a light background the accent goes dark instead.
        let light = oklab(tones(HueChroma { h: 260.0, c: 0.15 }, HueChroma { h: 260.0, c: 0.05 }, [0xf0, 0xf0, 0xf0]).0).0;
        assert!(light < 0.6);
    }

    #[test]
    fn oklab_round_trips() {
        for c in [[0u8, 0, 0], [255, 255, 255], [200, 30, 90], [10, 200, 120]] {
            let (l, a, b) = oklab(c);
            let (r, g, bb) = oklab_lin(l, a, b);
            let q = |v: f64| (from_lin(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
            assert_eq!([q(r), q(g), q(bb)], c);
        }
    }

    #[test]
    fn lists_images_only_sorted() {
        let dir = std::env::temp_dir().join(format!("xiq-wp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["b.png", "a.JPG", "notes.txt", "c.jpeg"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let names: Vec<String> = list(&dir).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.JPG", "b.png", "c.jpeg"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod palette_sheet {
    use super::*;

    /// `XIQ_PREVIEW=/tmp/p.ppm cargo test --release palette_sheet -- --ignored`:
    /// every wallpaper's thumbnail with its accent and secondary swatches.
    #[test]
    #[ignore]
    fn palette_sheet() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let home = std::env::var("HOME").unwrap();
        let dir = crate::config::WALLPAPER_DIRS.iter().map(|d| Path::new(&home).join(d)).find(|d| !list(d).is_empty()).unwrap();
        let files = list(&dir);
        let (tw, th, sw) = (256u32, 144u32, 60u32);
        let cols = 4u32;
        let rows = (files.len() as u32).div_ceil(cols);
        let (w, h) = (cols * (tw + 2 * sw + 10), rows * (th + 10));
        let mut out = vec![0x20u8; (w * h * 3) as usize];
        let mut put = |x: u32, y: u32, c: [u8; 3]| {
            let i = ((y * w + x) * 3) as usize;
            out[i..i + 3].copy_from_slice(&c);
        };
        for (n, f) in files.iter().enumerate() {
            let Some(t) = thumb(f) else { continue };
            let (ox, oy) = ((n as u32 % cols) * (tw + 2 * sw + 10), (n as u32 / cols) * (th + 10));
            for y in 0..th {
                for x in 0..tw {
                    let p = t[((y * 2) * THUMB_W + x * 2) as usize];
                    put(ox + x, oy + y, [(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
            }
            if let Some(p) = palette(&t) {
                // Candidates stacked in the first column, the secondary next.
                let bg = [0x1c, 0x1c, 0x22];
                let k = p.accents.len() as u32;
                for (j, a) in p.accents.iter().enumerate() {
                    let (c, s) = tones(*a, p.secondary, bg);
                    for y in (j as u32 * th / k)..((j as u32 + 1) * th / k) {
                        for x in 0..sw {
                            put(ox + tw + x, oy + y, c);
                            put(ox + tw + sw + x, oy + y, s);
                        }
                    }
                }
            }
        }
        let mut file = format!("P6 {w} {h} 255\n").into_bytes();
        file.extend(out);
        std::fs::write(path, file).unwrap();
    }
}
