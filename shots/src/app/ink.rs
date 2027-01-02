//! The colour one draws with: chosen, mixed, typed or taken from the picture, and those that were had
//! that way last.

use qxtui::core::Ui;
use qxtui::widgets::{Prompt, PromptEvent};

use super::dial::Dial;
use super::{COLORS, Msg, OWN, Shots};
use crate::history::Doc;
use crate::layers::{Fill, Kind};
use crate::pixels::Rgb;

/// How many of those one has had are offered again.
pub const USED: usize = 5;

/// Hue, fullness and lightness: turns of 360 and parts of 100.
pub fn told([r, g, b]: Rgb) -> [i16; 3] {
    let of = [r, g, b].map(|part| f32::from(part) / 255.0);
    let (most, least) = (of[0].max(of[1]).max(of[2]), of[0].min(of[1]).min(of[2]));
    let (light, apart) = ((most + least) / 2.0, most - least);
    if apart < 0.001 {
        return [0, 0, (light * 100.0).round() as i16];
    }
    let full = apart / (1.0 - (2.0 * light - 1.0).abs());
    let turn = match () {
        () if most == of[0] => ((of[1] - of[2]) / apart).rem_euclid(6.0),
        () if most == of[1] => (of[2] - of[0]) / apart + 2.0,
        () => (of[0] - of[1]) / apart + 4.0,
    };
    [
        (turn * 60.0).round() as i16 % 360,
        (full * 100.0).round() as i16,
        (light * 100.0).round() as i16,
    ]
}

pub fn mixed([turn, full, light]: [i16; 3]) -> Rgb {
    let (full, light) = (f32::from(full) / 100.0, f32::from(light) / 100.0);
    let reach = full * light.min(1.0 - light);
    [0.0, 8.0, 4.0].map(|by| {
        let at = (by + f32::from(turn) / 30.0) % 12.0;
        let part = light - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0);
        (part * 255.0 + 0.5) as u8
    })
}

/// As one writes it.
pub fn code([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// What is written so, with or without the sign; three figures stand for six.
fn read(text: &str) -> Option<Rgb> {
    let figures = text.trim().trim_start_matches('#');
    let twice = |figure: char| [figure, figure];
    let figures: String = match figures.chars().count() {
        3 => figures.chars().flat_map(twice).collect(),
        _ => figures.into(),
    };
    let is_one = figures.len() == 6 && figures.bytes().all(|figure| figure.is_ascii_hexdigit());
    let [_, rgb @ ..] = u32::from_str_radix(&figures, 16).ok().filter(|_| is_one)?.to_be_bytes();
    Some(rgb)
}

impl Shots {
    /// What the next one is drawn with.
    pub fn ink(&self) -> Rgb {
        COLORS.get(self.color).copied().or(self.own).unwrap_or(COLORS[0])
    }

    /// The colour there is to set: that of the chosen mark, or else of what is drawn next.
    pub fn shade(&self) -> Rgb {
        match (self.mark(), self.fill()) {
            (Some(mark), _) if self.has_mark() => mark.color,
            (_, Some(Fill::Plain(of) | Fill::Fade(_, [of, _], _))) => of,
            _ => self.ink(),
        }
    }

    /// The same by its hue, fullness and lightness. What has none of one of them keeps the one it had:
    /// grey would else have no hue to go back to.
    pub fn mixes(&self) -> [i16; 3] {
        let shade = self.shade();
        if mixed(self.tells) == shade { self.tells } else { told(shade) }
    }

    pub fn mix(&mut self, of: [i16; 3]) {
        let color = mixed(of);
        (self.tells, self.own, self.color) = (of, Some(color), OWN);
        self.recolor(color, true);
    }

    /// One of those that are always there, or the one of one's own.
    pub fn take_color(&mut self, nth: usize) {
        (self.color, self.picks) = (nth.min(OWN), false);
        self.tells = told(self.ink());
        self.recolor(self.ink(), false);
    }

    /// Any other.
    pub fn take_ink(&mut self, color: Rgb) {
        self.keep_ink();
        self.own = Some(color);
        self.take_color(OWN);
    }

    /// What is drawn now has it: one of one's own is offered again from then on. One that was only
    /// passed on the wheel is not.
    pub fn lay_ink(&mut self) -> Rgb {
        if self.color == OWN {
            self.keep_ink();
        }
        self.ink()
    }

    pub fn keep_ink(&mut self) {
        let Some(own) = self.own.filter(|own| !COLORS.contains(own)) else { return };
        if !self.used.contains(&own) {
            self.used.insert(0, own);
            self.used.truncate(USED);
        }
    }

    pub fn ask_ink(&mut self, ui: &mut Ui<Self>) {
        let prompt = Prompt::new("Which colour?", "#rrggbb").text(&code(self.shade()));
        let prompt = ui.open(prompt);
        ui.on(prompt, |said| match said {
            PromptEvent::Submitted(text) => Some(Msg::Ink(text)),
            _ => None,
        });
    }

    pub fn has_ink(&mut self, text: &str) {
        match read(text) {
            Some(color) => {
                self.take_ink(color);
                self.keep_ink();
            }
            None => self.tell("That is no colour: it is written as #rrggbb"),
        }
    }

    /// Has the chosen mark, or the chosen colour that lies over the picture, be of another one.
    pub fn recolor(&mut self, color: Rgb, slides: bool) {
        let Some(nth) = self.chosen else { return };
        let does = |_: &Doc, doc: &mut Doc| match doc.layers.get_mut(nth).map(|of| &mut of.kind) {
            Some(Kind::Mark(mark)) => mark.color = color,
            Some(Kind::Fill(Fill::Plain(of))) => *of = color,
            Some(Kind::Fill(Fill::Fade(_, [of, _], _))) => *of = color,
            _ => {}
        };
        match slides {
            true => self.history.step_on(Dial::Ink(0).kind(), does),
            false => _ = self.history.step(|doc| does(&Doc::default(), doc)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_the_same_by_its_hue() {
        for color in super::super::COLORS {
            let back = mixed(told(color));
            let far = color.iter().zip(back).map(|(a, b)| a.abs_diff(b)).max();
            assert!(far < Some(5), "{color:?} {back:?}");
        }
        assert_eq!((told([255, 0, 0]), mixed([120, 100, 50])), ([0, 100, 50], [0, 255, 0]));
    }

    #[test]
    fn a_colour_is_read_as_it_is_written() {
        for color in [[0, 0, 0], [18, 52, 171], [255, 255, 255]] {
            assert_eq!(read(&code(color)), Some(color));
        }
        assert_eq!(read(" 3D9BFF "), Some([61, 155, 255]));
        assert_eq!(read("#fa0"), Some([255, 170, 0]));
        for no in ["", "#", "red", "#12345", "#1234567", "+12345", "#é12"] {
            assert_eq!(read(no), None, "{no}");
        }
    }
}
