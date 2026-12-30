//! The pages of xic's settings: those that xic tells its shell of, each with
//! what its shape says it can be. What they are called and where they are is
//! [`super::known`]'s; xic owns the list. It keeps nothing itself, so what is
//! changed here xiq saves (`services::compositor::xic::saved`); such a row can
//! be put back.

use super::known::{self, Known, Unit};
use super::*;
use crate::services::compositor::{xic::theme, Setting};

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag, capture };

const RESET_W: u32 = 56;
/// A number's slider, between its two buttons.
const STEP_W: u32 = 30;
const TRACK_W: u32 = 150;
const TRACK_X: u32 = X1 - STEP_W - 10 - TRACK_W;
/// Swatches, and how far apart they are.
const DOT: u32 = 22;
const DOTS: u32 = 28;
const COLOURS: [&str; 10] = ["e5484d", "f76b15", "ffc53d", "46a758", "12a594", "0090ff", "8e4ec6", "e93d82", "ffffff", "000000"];
/// The widths that windows can be switched between.
const WIDTHS: [(f64, &str); 6] = [(0.25, "25%"), (1.0 / 3.0, "33%"), (0.5, "50%"), (2.0 / 3.0, "67%"), (0.75, "75%"), (1.0, "100%")];

/// What a setting's control offers.
#[derive(Debug, PartialEq)]
enum Control<'a> {
    Number { least: f64, most: f64, step: f64 },
    Switch,
    Choice(Vec<&'a str>),
    Colour,
    /// Some of [`WIDTHS`].
    Widths,
    /// A key, pressed to be it.
    Key,
    /// Shown, to be changed with `xic set`.
    Shown,
}

fn control(s: &Setting) -> Control<'_> {
    let mut words = s.shape.split(' ');
    match (words.next(), s.name.as_str()) {
        (Some("number"), _) => {
            let mut number = || words.next()?.parse::<f64>().ok();
            match (number(), number(), number()) {
                (Some(least), Some(most), Some(step)) if step > 0.0 && least < most => Control::Number { least, most, step },
                _ => Control::Shown,
            }
        }
        (Some("choice"), _) => match words.collect::<Vec<_>>() {
            two if two == ["off", "on"] => Control::Switch,
            all => Control::Choice(all),
        },
        (Some("colour"), _) => Control::Colour,
        (_, "presets") => Control::Widths,
        (_, "clip-key" | "record-key" | "sound-key") => Control::Key,
        _ => Control::Shown,
    }
}

/// As many decimals as are meant: 0.55, not 0.5500000000000001.
fn plain(n: f64) -> String {
    ((n * 10_000.0).round() / 10_000.0).to_string()
}

/// `value` one step up or down, kept in range.
fn stepped(value: &str, least: f64, most: f64, step: f64, up: bool) -> Option<String> {
    let now: f64 = value.parse().ok()?;
    Some(plain((now + if up { step } else { -step }).clamp(least, most)))
}

/// The step that is nearest to such a part of the way from the least to the
/// most.
fn slid(least: f64, most: f64, step: f64, part: f32) -> String {
    let steps = (f64::from(part) * (most - least) / step).round();
    plain((least + steps * step).clamp(least, most))
}

/// `value` with width `k` added, or taken away unless it is the only one.
fn with_width(value: &str, k: usize) -> Option<String> {
    let (width, _) = WIDTHS.get(k)?;
    let mut all: Vec<f64> = value.split(',').filter_map(|w| w.trim().parse().ok()).collect();
    match all.iter().position(|w| (w - width).abs() < 0.01) {
        Some(_) if all.len() == 1 => return None,
        Some(at) => drop(all.remove(at)),
        None => all.push(*width),
    }
    all.sort_by(f64::total_cmp);
    Some(all.iter().map(f64::to_string).collect::<Vec<_>>().join(","))
}

/// `#D8647E` and `d8647e` are one colour.
fn bare(colour: &str) -> String {
    colour.trim_start_matches('#').to_lowercase()
}

/// `value` as the page shows it: each number of a comma list with at most
/// three decimals and no trailing zeros; anything else as it is. For display
/// only: what is saved, sent and stepped keeps every digit.
pub(super) fn shown(value: &str) -> String {
    let short = |part: &str| {
        let decimal = part.contains('.') && part.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'-');
        match part.parse::<f64>() {
            Ok(n) if decimal => {
                let text = format!("{n:.3}");
                match text.trim_end_matches('0').trim_end_matches('.') {
                    "-0" => "0".to_string(),
                    text => text.to_string(),
                }
            }
            _ => part.to_string(),
        }
    };
    value.split(',').map(short).collect::<Vec<_>>().join(",")
}

/// The value setting `s` is to get from control `act`.
fn wanted(s: &Setting, act: Act) -> Option<String> {
    match (control(s), act) {
        (Control::Number { least, most, step }, Act::XicStep(_, up)) => stepped(&s.value, least, most, step, up != 0),
        (Control::Switch, Act::XicChoose(..)) => Some(if s.value == "on" { "off" } else { "on" }.into()),
        (Control::Choice(choices), Act::XicChoose(_, k)) => choices.get(k as usize).map(|c| c.to_string()),
        (Control::Colour, Act::XicColour(_, k)) => COLOURS.get(k as usize).map(|c| format!("#{c}")),
        (Control::Widths, Act::XicWidth(_, k)) => with_width(&s.value, k as usize),
        _ => None,
    }
}

/// How a value is said.
fn said(value: &str, unit: Unit) -> String {
    match unit {
        Unit::Share => value.parse::<f64>().map_or_else(|_| value.to_string(), |v| format!("{}%", (v * 100.0).round())),
        Unit::Of("\u{b0}") => format!("{}\u{b0}", shown(value)),
        Unit::Of("%") => format!("{}%", shown(value)),
        Unit::Of(what) => format!("{} {what}", shown(value)),
        Unit::None => shown(value),
    }
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let told = v.xic.as_deref().unwrap_or(&[]);
    if c.page == PAGE_LOOKS {
        c.group("Border");
        c.push("Border of windows", "one with the bar's and the panels'", ("Theme\u{2026}", 90), Act::Page(PAGE_THEME));
        c.also("focus ring frame outline line");
    }
    rows(c, told, v);
}

/// Those of the settings that are on this page.
pub(super) fn rows(c: &mut Ctx, told: &[Setting], v: &View) {
    for (group, rows) in known::on(c.page, told) {
        c.group(group);
        for (i, k) in rows {
            if let Ok(at) = u8::try_from(i) {
                row(c, v, at, &told[i], k);
            }
        }
    }
}

fn row(c: &mut Ctx, v: &View, i: u8, s: &Setting, known: Option<&Known>) {
    let y = c.y;
    let (title, says, unit) = known.map_or((s.name.as_str(), s.takes.as_str(), Unit::None), |k| (k.title, k.says, k.unit));
    c.label(y, title, says);
    // (By xic's own name for it too, as it is with `xic set`.)
    c.also(&format!("{} {}", s.name, known.map_or("", |k| k.words)));
    // What is changed can be put back, but for what is as easily chosen back.
    let reset = |c: &mut Ctx, right: u32| {
        if s.kept && s.default.is_some() {
            c.button(right - RESET_W, c.mid(y), RESET_W, SEG_H, "Reset", Act::XicReset(i));
        }
    };
    match control(s) {
        Control::Number { least, most, .. } => {
            let part = s.value.parse::<f64>().map_or(0.0, |v| (v - least) / (most - least));
            c.button(X1 - STEP_W, c.mid(y), STEP_W, SEG_H, "+", Act::XicStep(i, 1));
            c.slider((TRACK_X, TRACK_W), y, part as f32, true, Act::XicSlide(i).target());
            let less = TRACK_X - 10 - STEP_W;
            c.button(less, c.mid(y), STEP_W, SEG_H, "\u{2212}", Act::XicStep(i, 0));
            let (x, w) = (less - 10 - 76, 76);
            c.beside(x, y, ROW_H);
            if let Some(r) = c.vr(x, y, w, ROW_H) {
                c.text(r, &said(&s.value, unit), N::fg(), 14.0, 0.0, HAlign::Right);
            }
            reset(c, x - 4);
        }
        Control::Switch => c.switch(X1 - SWITCH_W, y, s.value == "on", Act::XicChoose(i, 0).target()),
        Control::Choice(choices) => {
            let on = choices.iter().position(|c| *c == s.value);
            let names = known.map(|k| k.choices).filter(|n| n.len() == choices.len()).unwrap_or(&choices);
            c.choice(y, names, on, &|k| Act::XicChoose(i, k as u8));
        }
        Control::Colour => colours(c, i, s, &reset),
        Control::Widths => {
            let on: Vec<f64> = s.value.split(',').filter_map(|w| w.trim().parse().ok()).collect();
            let (w, apart) = (50, 6);
            let x = X1 - WIDTHS.len() as u32 * (w + apart) + apart;
            for (k, (width, name)) in WIDTHS.iter().enumerate() {
                let (x, t) = (x + k as u32 * (w + apart), Act::XicWidth(i, k as u8).target());
                let there = c.anim.get(key_switch(t), on.iter().any(|o| (o - width).abs() < 0.01) as u8 as f32);
                c.beside(x, c.mid(y), SEG_H);
                let Some(r) = c.vr(x, c.mid(y), w, SEG_H) else { continue };
                let off = if c.hover == Some(t) { N::dot() } else { N::track() };
                c.items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: mix(off, N::accent(), there) });
                c.text(r, name, mix(N::dim_on(&[off]), N::on_accent(), there), 13.0, 0.0, HAlign::Center);
                c.hit(r, t);
            }
            reset(c, x - 10);
        }
        Control::Key => {
            let recording = v.recording.as_ref() == Some(&s.name);
            let now = if s.value == "none" { "" } else { &s.value };
            let (w, text) = (150, if recording { "Press a key\u{2026}" } else { now });
            c.field(X1 - w, c.mid(y), w, text, "None", recording, Act::XicKey(i));
            reset(c, X1 - w - 10);
        }
        Control::Shown => {
            c.beside(X1 - 220, y, ROW_H);
            if let Some(r) = c.vr(X1 - 220, y, 220, ROW_H) {
                c.text(r, &shown(&s.value), N::dim(), 13.0, 0.0, HAlign::Right);
            }
        }
    }
    c.y += ROW_I;
}

/// A few colours to take one of, the one it has first where it is another.
fn colours(c: &mut Ctx, i: u8, s: &Setting, reset: &dyn Fn(&mut Ctx, u32)) {
    let (y, now) = (c.y, bare(&s.value));
    let themed = s.name == theme::SHADOW;
    let (own, by_theme) = (!COLOURS.contains(&now.as_str()), themed && !s.kept);
    let mut x = X1 - COLOURS.len() as u32 * DOTS + (DOTS - DOT) - own as u32 * DOTS;
    let dots = own.then_some((None, now.as_str())).into_iter().chain(COLOURS.iter().enumerate().map(|(k, c)| (Some(k as u8), *c)));
    let first = x;
    for (k, colour) in dots {
        let Ok(rgb) = u32::from_str_radix(colour, 16) else { continue };
        let [_, red, green, blue] = rgb.to_be_bytes();
        let top = y + (ROW_H - DOT) as i32 / 2;
        c.beside(x, top, DOT);
        if let Some(r) = c.vr(x, top, DOT, DOT) {
            let (cx, cy) = ((x + DOT / 2) as f32, top as f32 + DOT as f32 / 2.0);
            let ring = |r: f32, width: f32, color| Item::Arc { cx, cy, r, width, start: 0.0, sweep: std::f32::consts::TAU, color };
            c.items.push(Item::Pill { x: r.x as f32, y: top as f32, w: DOT as f32, h: DOT as f32, color: [red, green, blue, 255] });
            c.items.push(ring(DOT as f32 / 2.0 - 0.5, 1.0, N::track()));
            if now == colour && !by_theme {
                c.items.push(ring(DOT as f32 / 2.0 + 2.0, 1.5, N::fg()));
            }
            if let Some(k) = k {
                c.hit(r, Act::XicColour(i, k).target());
            }
        }
        x += DOTS;
    }
    if themed {
        // The theme sees to it until one is taken.
        let labels = ["Theme".to_string()];
        c.seg(first - 10 - 72, c.mid(y), 72, &labels, by_theme.then_some(0), &|_| Act::XicReset(i));
    } else {
        reset(c, first - 10);
    }
}

pub(super) fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let row = match act {
        Act::XicStep(row, _) | Act::XicChoose(row, _) | Act::XicReset(row) | Act::XicColour(row, _) | Act::XicWidth(row, _) | Act::XicKey(row) => row as usize,
        _ => return false,
    };
    let Some(backend) = app.backend.as_mut() else { return false };
    let Some(s) = backend.settings().get(row).cloned() else { return false };
    match act {
        Act::XicReset(_) => backend.forget_setting(&s.name),
        Act::XicKey(_) => {
            app.settings_key_for = Some(s.name);
            app.settings_capture_keys(true);
        }
        _ => {
            if let Some(value) = wanted(&s, act) {
                backend.keep_setting(&s.name, &value);
            }
        }
    }
    true
}

/// The key that was pressed for one of them. (xic refuses one that is taken,
/// and goes on telling of the one it has.)
fn capture(app: &mut AppState, combo: String) -> bool {
    let Some(name) = app.settings_key_for.take() else { return false };
    if let Some(b) = app.backend.as_mut() {
        b.keep_setting(&name, &combo);
    }
    true
}

/// The slider follows the pointer, wherever it goes.
fn drag(app: &mut AppState, target: Target, phase: DragPhase) -> bool {
    let Target::Setting(k, row, _) = target else { return false };
    if k != Act::XicSlide(0).code().0 {
        return false;
    }
    let x = match phase {
        DragPhase::Start { x, .. } => x,
        DragPhase::Move { .. } => app.settings_drag.map_or(0.0, |d| d.last.0),
        DragPhase::End { .. } => return true,
    };
    let part = crate::app::slider_frac(Rect::new(TRACK_X, 0, TRACK_W, SEG_H), x);
    let Some(backend) = app.backend.as_mut() else { return true };
    let Some(s) = backend.settings().get(row as usize).cloned() else { return true };
    if let Control::Number { least, most, step } = control(&s) {
        let value = slid(least, most, step, part);
        // (Only what is another one: it is saved each time.)
        if s.value.parse::<f64>().ok() != value.parse().ok() {
            backend.keep_setting(&s.name, &value);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(value: &str, shape: &str) -> Setting {
        Setting { name: "n".into(), value: value.into(), takes: String::new(), shape: shape.into(), default: None, kept: false }
    }

    #[test]
    fn a_number_steps_within_its_range() {
        let s = setting("0.5", "number 0.1 1 0.05");
        assert_eq!(wanted(&s, Act::XicStep(0, 1)).as_deref(), Some("0.55"));
        assert_eq!(wanted(&s, Act::XicStep(0, 0)).as_deref(), Some("0.45"));
        let top = setting("3", "number 1 3 0.25");
        assert_eq!(wanted(&top, Act::XicStep(0, 1)).as_deref(), Some("3"));
    }

    #[test]
    fn long_numbers_are_shown_short_and_stepped_exact() {
        assert_eq!(shown("0.3333333333333333,0.5,0.6666666666666666,1"), "0.333,0.5,0.667,1");
        assert_eq!(shown("0.3333333333333333"), "0.333");
        assert_eq!(shown("1.0000001"), "1");
        assert_eq!(shown("-0.0001"), "0");
        for as_is in ["", "on", "250", "1e1e1e", "#d8647e", "a.b,c", "foot -e nvim"] {
            assert_eq!(shown(as_is), as_is);
        }
        let s = setting("0.3333333333333333", "number 0.1 1 0.05");
        assert_eq!(wanted(&s, Act::XicStep(0, 1)).as_deref(), Some("0.3833"));
        assert_eq!(s.value, "0.3333333333333333");
    }

    #[test]
    fn each_kind_of_control_gives_only_what_the_setting_takes() {
        let s = setting("off", "choice off on");
        assert_eq!(control(&s), Control::Switch);
        assert_eq!(wanted(&s, Act::XicChoose(0, 0)).as_deref(), Some("on"));
        let s = setting("snap", "choice snap center");
        assert_eq!(wanted(&s, Act::XicChoose(0, 1)).as_deref(), Some("center"));
        assert_eq!(wanted(&s, Act::XicChoose(0, 2)), None);
        let s = setting("#d8647e", "colour");
        assert_eq!(wanted(&s, Act::XicColour(0, 0)).as_deref(), Some("#e5484d"));
        assert_eq!(wanted(&s, Act::XicColour(0, 10)), None);
        for shape in ["text", "number 1", "number 1 0 1", "number 1 1 1", "something new"] {
            let s = setting("1", shape);
            assert_eq!(control(&s), Control::Shown, "{shape}");
            assert_eq!(wanted(&s, Act::XicStep(0, 1)), None);
        }
    }

    #[test]
    fn a_slider_stops_at_steps_and_at_both_ends() {
        assert_eq!(slid(0.1, 1.0, 0.05, 0.0), "0.1");
        assert_eq!(slid(0.1, 1.0, 0.05, 0.5), "0.55");
        assert_eq!(slid(0.1, 1.0, 0.05, 1.0), "1");
        assert_eq!(slid(-16.0, 32.0, 1.0, 0.01), "-16");
        assert_eq!(slid(1.0, 3.0, 0.75, 1.0), "3", "a step past the most is the most");
    }

    #[test]
    fn widths_are_added_in_their_order_and_the_last_stays() {
        let third = "0.3333333333333333";
        assert_eq!(with_width(&format!("{third},1"), 2).as_deref(), Some("0.3333333333333333,0.5,1"));
        assert_eq!(with_width(&format!("{third},1"), 1).as_deref(), Some("1"), "33% is that third");
        assert_eq!(with_width("1", 5), None);
        assert_eq!(with_width("1", 6), None);
    }

    #[test]
    fn a_value_is_said_as_a_person_says_it() {
        assert_eq!(said("0.45", Unit::Share), "45%");
        assert_eq!(said("8", Unit::Of("px")), "8 px");
        assert_eq!(said("135", Unit::Of("\u{b0}")), "135\u{b0}");
        assert_eq!(said("odd", Unit::Share), "odd");
    }
}
