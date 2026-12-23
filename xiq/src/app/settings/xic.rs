//! The xic page: the settings xic tells its shell of, each stepped as its
//! shape says. xic owns the list: nothing here names a setting. xic keeps
//! nothing, so what is changed here xiq saves (`services::compositor::xic::
//! saved`); such a row says so and can be put back.

use super::*;
use crate::services::compositor::Setting;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

/// A choice's width, and the reset button's.
const CELL: u32 = 64;
const RESET: u32 = 28;

/// What a setting's control offers.
#[derive(Debug, PartialEq)]
enum Control<'a> {
    Number { least: f64, most: f64, step: f64 },
    Choice(Vec<&'a str>),
    /// Shown, to be changed with `xic set`.
    Shown,
}

fn control(shape: &str) -> Control<'_> {
    let mut words = shape.split(' ');
    match words.next() {
        Some("number") => {
            let mut number = || words.next()?.parse::<f64>().ok();
            match (number(), number(), number()) {
                (Some(least), Some(most), Some(step)) if step > 0.0 && least <= most => Control::Number { least, most, step },
                _ => Control::Shown,
            }
        }
        Some("choice") => Control::Choice(words.collect()),
        _ => Control::Shown,
    }
}

/// `value` one step up or down, kept in range.
fn stepped(value: &str, least: f64, most: f64, step: f64, up: bool) -> Option<String> {
    let now: f64 = value.parse().ok()?;
    let next = (now + if up { step } else { -step }).clamp(least, most);
    // As many decimals as are meant: 0.55, not 0.5500000000000001.
    Some(((next * 10_000.0).round() / 10_000.0).to_string())
}

/// The value setting `s` is to get from control `act`.
fn wanted(s: &Setting, act: Act) -> Option<String> {
    match (control(&s.shape), act) {
        (Control::Number { least, most, step }, Act::XicStep(_, up)) => stepped(&s.value, least, most, step, up != 0),
        (Control::Choice(choices), Act::XicChoose(_, k)) => choices.get(k as usize).map(|c| c.to_string()),
        _ => None,
    }
}

fn measure(v: &View, _m: &Mon) -> u32 {
    v.xic.as_ref().map_or(0, |s| s.len() as u32) * ROW_H
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    for (i, s) in v.xic.iter().flatten().enumerate().take(256) {
        let (y, row) = (c.y, i as u8);
        match (s.kept, &s.default) {
            (true, Some(d)) => c.label(y, &s.name, &format!("changed, default {d} \u{b7} {}", s.takes)),
            (true, None) => c.label(y, &s.name, &format!("changed \u{b7} {}", s.takes)),
            (false, _) => c.label(y, &s.name, &s.takes),
        }
        let control = control(&s.shape);
        if s.kept && s.default.is_some() {
            // Just before the control.
            let width = match &control {
                Control::Number { .. } => 150,
                Control::Choice(choices) => CELL * choices.len() as u32,
                Control::Shown => 200,
            };
            c.button(c.x1.saturating_sub(width + 8 + RESET), c.mid(y), RESET, SEG_H, "\u{21ba}", Act::XicReset(row));
        }
        match control {
            Control::Number { .. } => {
                c.button(c.x1 - 150, c.mid(y), 32, SEG_H, "\u{2212}", Act::XicStep(row, 0));
                if let Some(r) = c.vr(c.x1 - 116, c.mid(y), 80, SEG_H) {
                    c.text(r, &s.value, N::fg(), 13.0, 0.0, HAlign::Center);
                }
                c.button(c.x1 - 32, c.mid(y), 32, SEG_H, "+", Act::XicStep(row, 1));
            }
            Control::Choice(choices) => {
                let labels: Vec<String> = choices.iter().map(|c| c.to_string()).collect();
                let on = choices.iter().position(|c| *c == s.value);
                c.seg(c.x1 - CELL * labels.len() as u32, c.mid(y), CELL, &labels, on, &|k| Act::XicChoose(row, k as u8));
            }
            Control::Shown => {
                if let Some(r) = c.vr(c.x1 - 200, c.mid(y), 200, SEG_H) {
                    c.text(r, &s.value, N::dim(), 12.0, 0.0, HAlign::Right);
                }
            }
        }
        c.y += ROW_I;
    }
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let row = match act {
        Act::XicStep(row, _) | Act::XicChoose(row, _) | Act::XicReset(row) => row as usize,
        _ => return false,
    };
    let Some(backend) = app.backend.as_mut() else { return false };
    let Some(s) = backend.settings().get(row).cloned() else { return false };
    match act {
        Act::XicReset(_) => backend.forget_setting(&s.name),
        _ => {
            if let Some(value) = wanted(&s, act) {
                backend.keep_setting(&s.name, &value);
            }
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
    fn a_choice_is_taken_by_name_and_the_rest_is_only_shown() {
        let s = setting("off", "choice off on");
        assert_eq!(wanted(&s, Act::XicChoose(0, 1)).as_deref(), Some("on"));
        assert_eq!(wanted(&s, Act::XicChoose(0, 2)), None);
        for shape in ["colour", "text", "number 1", "number 1 0 1", "something new"] {
            assert_eq!(control(shape), Control::Shown, "{shape}");
            assert_eq!(wanted(&setting("1", shape), Act::XicStep(0, 1)), None);
        }
    }
}
