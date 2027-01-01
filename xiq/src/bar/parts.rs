//! What the bar shows, as the user arranged it (Settings → Bar): each part's
//! side or the middle, its place in the order, whether it is shown and
//! whether its text is beside its icon. Kept per monitor.
//!
//! Pure: `bar::status` draws them, `app::scale` keeps them.

use crate::app::{STYLE_NOTCH, STYLE_FULL};
use crate::model::Target;

/// A popup of the bar's, and the icon it hangs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    /// Wi-Fi and VPN.
    Net,
    Bluetooth,
    /// Volume, and what is heard and spoken through.
    Sound,
    /// How it is and how long it lasts, and the power profile.
    Battery,
    /// The machine: its load, updates, night light and the tray. The battery
    /// and the power profile too, where the bar has no icon of the battery's.
    System,
}

impl Popup {
    #[cfg(test)]
    pub const ALL: [Popup; 5] = [Popup::Net, Popup::Bluetooth, Popup::Sound, Popup::Battery, Popup::System];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// xic's mark: a click opens the launcher.
    Launcher,
    Workspaces,
    /// The focused window's title (not on the notch, where the song is).
    Title,
    /// The clock, and the date: hovering one opens the calendar. (Not on the
    /// notch, which has them in its middle.)
    Clock,
    Date,
    Tray,
    /// Whether this workspace's windows are tiled or float; a click changes it.
    NewWindows,
    Sound,
    Volume,
    Brightness,
    Net,
    Bluetooth,
    Battery,
    /// A heart that is warmer the harder the machine works: a click opens pulse.
    Pulse,
    System,
}

impl Part {
    pub const ALL: [Part; 15] = [
        Part::Launcher,
        Part::Workspaces,
        Part::Title,
        Part::Clock,
        Part::Date,
        Part::Tray,
        Part::NewWindows,
        Part::Sound,
        Part::Volume,
        Part::Brightness,
        Part::Net,
        Part::Bluetooth,
        Part::Battery,
        Part::Pulse,
        Part::System,
    ];

    /// As it is called in the file.
    pub fn key(self) -> &'static str {
        match self {
            Part::Launcher => "launcher",
            Part::Workspaces => "workspaces",
            Part::NewWindows => "new-windows",
            Part::Title => "title",
            Part::Clock => "clock",
            Part::Date => "date",
            Part::Tray => "tray",
            Part::Sound => "sound",
            Part::Volume => "volume",
            Part::Brightness => "brightness",
            Part::Net => "network",
            Part::Bluetooth => "bluetooth",
            Part::Battery => "battery",
            Part::Pulse => "pulse",
            Part::System => "system",
        }
    }

    /// As it is called on the screen.
    pub fn name(self) -> &'static str {
        match self {
            Part::Launcher => "Launcher",
            Part::Workspaces => "Workspaces",
            Part::NewWindows => "Tiling or floating",
            Part::Title => "Window title",
            Part::Clock => "Clock",
            Part::Date => "Date",
            Part::Tray => "Tray",
            Part::Sound => "Sound",
            Part::Volume => "Volume level",
            Part::Brightness => "Brightness level",
            Part::Net => "Network",
            Part::Bluetooth => "Bluetooth",
            Part::Battery => "Battery",
            Part::Pulse => "Pulse",
            Part::System => "System",
        }
    }

    /// Whether it can have a text beside its icon.
    pub fn has_text(self) -> bool {
        matches!(self, Part::NewWindows | Part::Sound | Part::Net | Part::Bluetooth | Part::Battery)
    }

    /// The popup it opens.
    pub fn popup(self) -> Option<Popup> {
        match self {
            Part::Net => Some(Popup::Net),
            Part::Bluetooth => Some(Popup::Bluetooth),
            Part::Sound => Some(Popup::Sound),
            Part::Battery => Some(Popup::Battery),
            Part::System => Some(Popup::System),
            Part::Launcher | Part::Workspaces | Part::NewWindows | Part::Title | Part::Clock | Part::Date | Part::Tray | Part::Volume | Part::Brightness | Part::Pulse => None,
        }
    }

    /// What its icon is to the pointer, where something opens from it.
    pub fn opens(self) -> Option<Target> {
        match self {
            Part::Launcher => Some(Target::Launcher),
            Part::Pulse => Some(Target::Pulse),
            _ => self.popup().map(|_| Target::Open(self)),
        }
    }

    /// Whether a bar of that style can show it.
    pub fn fits(self, style: u8) -> bool {
        style != STYLE_NOTCH || !matches!(self, Part::Title | Part::Clock | Part::Date)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Left, Side::Middle, Side::Right];

    /// Where a bar of that style has parts: the notch has its own middle.
    pub fn of(style: u8) -> &'static [Side] {
        if style == STYLE_NOTCH { &[Side::Left, Side::Right] } else { &Side::ALL }
    }

    fn key(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Middle => "middle",
            Side::Right => "right",
        }
    }
}

/// One part, as it is arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub part: Part,
    pub side: Side,
    pub shown: bool,
    pub text: bool,
}

/// Every part from left to right: the left side's, the middle's, the right's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts([Slot; Part::ALL.len()]);

impl Parts {
    /// How a bar of that style is before the user arranges it.
    pub fn usual(style: u8) -> Self {
        Self(Part::ALL.map(|part| Slot {
            part,
            side: match part {
                Part::Launcher | Part::Workspaces | Part::Title => Side::Left,
                Part::Clock | Part::Date => Side::Middle,
                _ => Side::Right,
            },
            // (On the notch the tray is in the system popup.)
            shown: part != Part::Tray || style >= STYLE_FULL,
            text: part == Part::Battery,
        }))
    }

    /// A side's parts, those that are not shown too.
    pub fn on(&self, side: Side) -> impl Iterator<Item = Slot> + '_ {
        self.0.iter().copied().filter(move |s| s.side == side)
    }

    /// What a bar of that style can show there, those that are not shown too.
    /// The notch has what is in the middle of the others at its right.
    pub fn seen(&self, side: Side, style: u8) -> impl Iterator<Item = Slot> + '_ {
        let there = move |s: &Slot| match side {
            _ if !s.part.fits(style) => false,
            Side::Right if style == STYLE_NOTCH => s.side != Side::Left,
            _ => s.side == side,
        };
        self.0.iter().copied().filter(there)
    }

    pub fn of(&self, part: Part) -> Slot {
        self.0.into_iter().find(|s| s.part == part).expect("every part is among them")
    }

    pub fn shows(&self, part: Part) -> bool {
        self.of(part).shown
    }

    /// Changes one part's slot, where it is.
    pub fn change(&mut self, part: Part, how: impl FnOnce(&mut Slot)) {
        if let Some(slot) = self.0.iter_mut().find(|s| s.part == part) {
            how(slot);
            slot.part = part;
        }
    }

    /// Puts `part` on that side before another one there, or at its end.
    pub fn put(&mut self, part: Part, side: Side, before: Option<Part>) {
        if before == Some(part) {
            return;
        }
        let slot = Slot { side, ..self.of(part) };
        let mut rest: Vec<Slot> = self.0.into_iter().filter(|s| s.part != part).collect();
        let at = rest.iter().position(|s| Some(s.part) == before && s.side == side);
        rest.insert(at.unwrap_or(rest.len()), slot);
        rest.sort_by_key(|s| s.side as u8);
        self.0.copy_from_slice(&rest);
    }

    /// One kept while the icon of tiling or floating was right of the
    /// workspaces has it where it is now, beside the sound, if it is still
    /// there: nobody had put it there then.
    pub fn moved_on(mut self) -> Self {
        let left: Vec<Part> = self.on(Side::Left).map(|s| s.part).collect();
        if left.windows(2).any(|w| w == [Part::Workspaces, Part::NewWindows]) {
            self.put(Part::NewWindows, Side::Right, Some(Part::Sound));
        }
        self
    }

    pub fn to_json(self) -> serde_json::Value {
        let slot = |s: &Slot| serde_json::json!({"part": s.part.key(), "side": s.side.key(), "shown": s.shown, "text": s.text});
        self.0.iter().map(slot).collect()
    }

    /// What the file says; a part it does not know of yet is after the one it
    /// usually follows, else at its side's end, the one that is first of all
    /// at the start, and what it says twice or of no part of ours counts for nothing.
    pub fn from_json(kept: &serde_json::Value, style: u8) -> Option<Self> {
        let usual = Self::usual(style);
        let mut slots: Vec<Slot> = Vec::new();
        for s in kept.as_array()? {
            let Some(part) = Part::ALL.into_iter().find(|p| Some(p.key()) == s["part"].as_str()) else { continue };
            if slots.iter().any(|had| had.part == part) {
                continue;
            }
            let of = usual.of(part);
            slots.push(Slot {
                part,
                side: Side::ALL.into_iter().find(|x| Some(x.key()) == s["side"].as_str()).unwrap_or(of.side),
                shown: s["shown"].as_bool().unwrap_or(of.shown),
                text: s["text"].as_bool().unwrap_or(of.text),
            });
        }
        for (i, new) in usual.0.into_iter().enumerate() {
            if slots.iter().any(|s| s.part == new.part) {
                continue;
            }
            let Some(before) = i.checked_sub(1) else {
                slots.insert(0, new);
                continue;
            };
            let at = slots.iter().position(|s| s.part == usual.0[before].part && s.side == new.side);
            slots.insert(at.map_or(slots.len(), |at| at + 1), new);
        }
        slots.sort_by_key(|s| s.side as u8);
        Some(Self(slots.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(parts: &Parts, side: Side) -> Vec<Part> {
        parts.on(side).map(|s| s.part).collect()
    }

    #[test]
    fn a_part_is_put_before_another_or_at_a_sides_end() {
        let mut p = Parts::usual(STYLE_NOTCH);
        assert_eq!(on(&p, Side::Left), [Part::Launcher, Part::Workspaces, Part::Title]);
        p.put(Part::Battery, Side::Left, Some(Part::Workspaces));
        p.put(Part::Net, Side::Left, None);
        assert_eq!(on(&p, Side::Left), [Part::Launcher, Part::Battery, Part::Workspaces, Part::Title, Part::Net]);
        p.put(Part::System, Side::Right, Some(Part::Sound));
        assert_eq!(on(&p, Side::Right), [Part::Tray, Part::NewWindows, Part::System, Part::Sound, Part::Volume, Part::Brightness, Part::Bluetooth, Part::Pulse]);
        let before = p;
        p.put(Part::System, Side::Right, Some(Part::System));
        assert_eq!(p, before, "before itself is where it is");
        // Before one that is on the other side: at the end.
        p.put(Part::System, Side::Right, Some(Part::Net));
        assert_eq!(on(&p, Side::Right).last(), Some(&Part::System));
    }

    #[test]
    fn an_arrangement_is_read_back_as_it_was_kept() {
        let mut p = Parts::usual(STYLE_FULL);
        p.put(Part::Bluetooth, Side::Left, Some(Part::Title));
        p.change(Part::Bluetooth, |s| s.text = true);
        p.change(Part::Volume, |s| s.shown = false);
        assert_eq!(Parts::from_json(&p.to_json(), STYLE_FULL), Some(p));
        assert!(!p.shows(Part::Volume) && p.of(Part::Bluetooth).text);
    }

    #[test]
    fn rejects_what_a_file_says_twice_or_of_no_part_and_adds_what_it_misses() {
        let kept = serde_json::json!([
            {"part": "battery", "side": "left", "shown": false},
            {"part": "teapot", "side": "left"},
            {"part": "battery", "side": "right", "shown": true},
            {"part": "title", "side": "above"},
            7,
        ]);
        let p = Parts::from_json(&kept, STYLE_NOTCH).unwrap();
        assert_eq!(on(&p, Side::Left), [Part::Launcher, Part::Workspaces, Part::Battery, Part::Title]);
        assert!(!p.shows(Part::Battery) && p.of(Part::Battery).text);
        assert_eq!(on(&p, Side::Right).len(), 9);
        assert_eq!(Parts::from_json(&serde_json::json!(null), STYLE_NOTCH), None, "never arranged");
        assert_eq!(Parts::from_json(&serde_json::json!([]), STYLE_NOTCH), Some(Parts::usual(STYLE_NOTCH)));
    }

    #[test]
    fn a_part_the_file_does_not_know_yet_comes_after_the_one_it_follows() {
        let mut kept = Parts::usual(STYLE_FULL);
        kept.put(Part::Tray, Side::Right, Some(Part::Net));
        let read = |kept: Parts| {
            let mut json = kept.to_json();
            json.as_array_mut().unwrap().retain(|s| s["part"] != "new-windows");
            on(&Parts::from_json(&json, STYLE_FULL).unwrap(), Side::Right)
        };
        assert_eq!(read(kept)[..5], [Part::Sound, Part::Volume, Part::Brightness, Part::Tray, Part::NewWindows]);
        // The one it follows is on the other side: at its own side's end.
        kept.put(Part::Tray, Side::Left, None);
        assert_eq!(read(kept).last(), Some(&Part::NewWindows));
    }

    #[test]
    fn the_heart_comes_after_the_battery_in_an_arrangement_from_before_it() {
        for style in [STYLE_NOTCH, STYLE_FULL] {
            let mut kept = Parts::usual(style);
            kept.put(Part::Battery, Side::Right, Some(Part::Sound));
            let mut json = kept.to_json();
            json.as_array_mut().unwrap().retain(|s| s["part"] != "pulse");
            let read = Parts::from_json(&json, style).unwrap();
            let right = on(&read, Side::Right);
            let battery = right.iter().position(|p| *p == Part::Battery).unwrap();
            assert!(right[battery + 1] == Part::Pulse && read.shows(Part::Pulse), "{right:?}");
        }
    }

    #[test]
    fn the_icon_of_tiling_moves_beside_the_sound_unless_it_was_put_elsewhere() {
        let old = |change: fn(&mut Parts)| {
            let mut p = Parts::usual(STYLE_FULL);
            p.put(Part::NewWindows, Side::Left, Some(Part::Title));
            change(&mut p);
            p
        };
        assert_eq!(old(|_| ()).moved_on(), Parts::usual(STYLE_FULL));
        // With the user's own order otherwise, and hidden if it was.
        let own = old(|p| {
            p.put(Part::Sound, Side::Right, None);
            p.change(Part::NewWindows, |s| s.shown = false);
        });
        let moved = own.moved_on();
        assert_eq!(on(&moved, Side::Right)[6..], [Part::Pulse, Part::System, Part::NewWindows, Part::Sound]);
        assert!(!moved.shows(Part::NewWindows));
        // No longer where it was: the user's choice.
        for own in [old(|p| p.put(Part::NewWindows, Side::Left, None)), old(|p| p.put(Part::NewWindows, Side::Right, None))] {
            assert_eq!(own.moved_on(), own);
        }
        // The sound is on the other side: at the end of its own.
        assert_eq!(on(&old(|p| p.put(Part::Sound, Side::Left, None)).moved_on(), Side::Right).last(), Some(&Part::NewWindows));
    }

    /// Also with an arrangement that was made before there was one.
    #[test]
    fn the_launcher_is_furthest_to_the_left_until_it_is_put_elsewhere() {
        for style in [STYLE_NOTCH, STYLE_FULL] {
            let mut kept = Parts::usual(style);
            assert!(kept.shows(Part::Launcher) && on(&kept, Side::Left)[0] == Part::Launcher);
            kept.put(Part::Net, Side::Left, Some(Part::Workspaces));
            let mut json = kept.to_json();
            json.as_array_mut().unwrap().retain(|s| s["part"] != "launcher");
            assert_eq!(Parts::from_json(&json, style), Some(kept));
            kept.change(Part::Launcher, |s| s.shown = false);
            assert_eq!(Parts::from_json(&kept.to_json(), style), Some(kept), "nor does it come back");
        }
    }

    #[test]
    fn the_clock_and_the_date_are_in_the_middle_until_they_are_put_elsewhere() {
        let mut p = Parts::usual(STYLE_FULL);
        assert_eq!(on(&p, Side::Middle), [Part::Clock, Part::Date]);
        p.put(Part::Clock, Side::Right, None);
        p.put(Part::Net, Side::Middle, Some(Part::Date));
        let read = Parts::from_json(&p.to_json(), STYLE_FULL).unwrap();
        assert_eq!((read, on(&read, Side::Middle)), (p, vec![Part::Net, Part::Date]));
        assert_eq!(on(&read, Side::Right).last(), Some(&Part::Clock));
        // Put back, it is as it was before.
        p.put(Part::Net, Side::Right, Some(Part::Bluetooth));
        p.put(Part::Clock, Side::Middle, Some(Part::Date));
        assert_eq!(p, Parts::usual(STYLE_FULL));
        // One kept before there was a middle has them there.
        let mut json = p.to_json();
        json.as_array_mut().unwrap().retain(|s| s["side"] != "middle");
        json[0]["side"] = "right".into();
        let read = Parts::from_json(&json, STYLE_FULL).unwrap();
        assert_eq!(on(&read, Side::Middle), [Part::Clock, Part::Date]);
    }

    #[test]
    fn the_notch_has_what_is_in_the_middle_of_the_others_at_its_right() {
        let mut p = Parts::usual(STYLE_FULL);
        p.put(Part::Net, Side::Middle, None);
        let seen = |side, style| p.seen(side, style).map(|s| s.part).collect::<Vec<_>>();
        assert_eq!(seen(Side::Middle, STYLE_FULL), [Part::Clock, Part::Date, Part::Net]);
        assert_eq!(seen(Side::Right, STYLE_NOTCH)[..2], [Part::Net, Part::Tray]);
        assert_eq!(seen(Side::Left, STYLE_NOTCH), [Part::Launcher, Part::Workspaces]);
        assert!(!Side::of(STYLE_NOTCH).contains(&Side::Middle) && Side::of(STYLE_FULL).contains(&Side::Middle));
    }

    #[test]
    fn the_tray_is_on_a_classic_bar_and_in_the_notchs_popup() {
        assert!(!Parts::usual(STYLE_NOTCH).shows(Part::Tray) && Parts::usual(STYLE_FULL).shows(Part::Tray));
        assert!(!Part::Title.fits(STYLE_NOTCH) && Part::Title.fits(STYLE_FULL) && Part::Net.fits(STYLE_NOTCH));
    }
}
