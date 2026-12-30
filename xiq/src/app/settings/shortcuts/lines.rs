//! What the page shows: a line for each row of xic's list, with the keys as
//! they are now, and those that the user added. A row for two or ten keys is
//! one line for as long as they are pressed alike. Pure.

use super::keys::{Keys, Who};
use super::list::{caps, digits, list, parted, said, with, Of, Row};
use crate::services::compositor::Setting;

/// The headings of what is the user's own.
pub const YOURS: &str = "Yours";
pub const SOUNDS: &str = "Soundboard";
/// So many digits are said to be missing, and no more.
const MISSING: usize = 3;

/// Which line it is, whatever else changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Id {
    /// The group and the row in it, and the key of that row where each has a
    /// line for itself.
    Row(usize, usize, Option<usize>),
    /// A key of the user's that does something of xic's.
    Added(String),
    Has(Who),
}

/// One thing with its key.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub who: Who,
    pub says: String,
    /// The key it comes with.
    pub home: Option<String>,
    pub key: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cap {
    Key(String),
    /// What is only between two of them.
    Between(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: Id,
    pub does: String,
    /// None: no key does it.
    pub caps: Vec<Cap>,
    /// What can be changed; nothing where the keys stay as they are.
    pub slots: Vec<Slot>,
}

impl Line {
    /// Not as xic comes.
    pub fn changed(&self) -> bool {
        self.slots.iter().any(|s| s.home.is_some() && s.key != s.home)
    }

    /// The keys change together, all the digits with the same held.
    pub fn is_ten(&self) -> bool {
        self.slots.len() == 10
    }

    /// The keys in words, for the search.
    pub fn words(&self) -> String {
        let caps: Vec<&str> = self.caps.iter().map(|c| if let Cap::Key(key) = c { key } else { "" }).collect();
        caps.join(" ")
    }

    fn one(id: Id, slot: Slot) -> Self {
        let caps = slot.key.iter().flat_map(|key| caps(key)).map(Cap::Key).collect();
        Self { id, does: slot.says.clone(), caps, slots: vec![slot] }
    }
}

/// Keys that stay as they are, as the list says them.
fn stays(text: &str) -> Vec<Cap> {
    let mut caps = Vec::new();
    for part in text.split('+') {
        for of in part.split('/') {
            match of.split_once('\u{2013}') {
                Some((from, to)) => caps.extend([Cap::Key(from.into()), Cap::Between("\u{2013}"), Cap::Key(to.into())]),
                None => caps.push(Cap::Key(of.into())),
            }
        }
    }
    caps
}

fn held(with: &str) -> impl Iterator<Item = Cap> + '_ {
    let caps = if with.is_empty() { Vec::new() } else { caps(with) };
    caps.into_iter().map(Cap::Key)
}

/// Several keys as one, where the same is held with each.
fn together(slots: &[Slot]) -> Option<Vec<Cap>> {
    let keys: Vec<(&str, &str)> = slots.iter().map(|s| s.key.as_deref().map(parted)).collect::<Option<_>>()?;
    let with = keys.first()?.0;
    let alike = keys.iter().all(|(held, _)| *held == with);
    alike.then(|| held(with).chain(keys.iter().map(|(_, key)| Cap::Key(said(key)))).collect())
}

/// The ten digits' line, and one for each that is on another key.
fn ten(id: Id, row: &Row, slots: Vec<Slot>) -> Vec<Line> {
    let digits: Vec<String> = digits().collect();
    let own = |(k, slot): (usize, &Slot)| slot.key.as_deref().map(parted).filter(|(_, key)| *key == digits[k]).map(|(held, _)| held.to_string());
    let each: Vec<Option<String>> = slots.iter().enumerate().map(own).collect();
    let count = |held: &String| each.iter().flatten().filter(|h| *h == held).count();
    let Some(most) = each.iter().flatten().max_by_key(|h| count(h)) else {
        return vec![Line { id, does: row.does.clone(), caps: Vec::new(), slots }];
    };
    let missing: Vec<usize> = (0..slots.len()).filter(|&k| each[k].as_ref() != Some(most)).collect();
    let not: Vec<&str> = missing.iter().map(|&k| digits[k].as_str()).collect();
    let does = match missing.len() {
        0 => row.does.clone(),
        1..=MISSING => format!("{} (not {})", row.does, not.join(", ")),
        _ => format!("{} (not all)", row.does),
    };
    let caps = held(most).chain([Cap::Key("1".into()), Cap::Between("\u{2013}"), Cap::Key("0".into())]).collect();
    let Id::Row(group, at, _) = id else { return Vec::new() };
    let others = missing.iter().filter(|&&k| slots[k].key.is_some()).map(|&k| Line::one(Id::Row(group, at, Some(k)), slots[k].clone()));
    let others: Vec<Line> = others.collect();
    std::iter::once(Line { id, does, caps, slots }).chain(others).collect()
}

/// A row as it is now; `open`: its keys are being changed, one by one.
fn of_row(at: (usize, usize), row: &Row, slots: Vec<Slot>, open: bool) -> Vec<Line> {
    let id = |k| Id::Row(at.0, at.1, k);
    match slots.len() {
        1 => slots.into_iter().map(|slot| Line::one(id(None), slot)).collect(),
        10 => ten(id(None), row, slots),
        _ => match together(&slots) {
            Some(caps) => vec![Line { id: id(None), does: row.does.clone(), caps, slots }],
            None if open => vec![Line { id: id(None), does: row.does.clone(), caps: Vec::new(), slots }],
            None => slots.into_iter().enumerate().map(|(k, slot)| Line::one(id(Some(k)), slot)).collect(),
        },
    }
}

/// All of them under their headings, with xic's settings as `told`, while the
/// line `open` is being changed.
pub fn lines(keys: &Keys, told: &[Setting], open: Option<&Id>) -> Vec<(String, Vec<Line>)> {
    let value = |name: &str| told.iter().find(|s| s.name == name).map(|s| s.value.as_str());
    let has = |who: fn(&Who) -> bool| keys.holders.iter().filter(move |h| who(&h.who));
    let slot = |h: &super::keys::Holder| Slot { who: h.who.clone(), says: h.name.clone(), home: h.usual.clone(), key: h.key.clone() };
    let own = has(|who| matches!(who, Who::Own(_))).map(|h| Line::one(Id::Has(h.who.clone()), slot(h)));
    let added = keys.added().into_iter().map(|(key, does)| {
        let slot = Slot { says: list().words(&does).into(), who: Who::Does(does), home: None, key: Some(key.clone()) };
        Line::one(Id::Added(key), slot)
    });
    let mut all: Vec<(String, Vec<Line>)> = vec![(YOURS.into(), own.chain(added).collect())];

    let mut places = keys.places().into_iter();
    for (g, group) in list().groups.iter().enumerate().filter(|(_, g)| g.shown) {
        let mut lines = Vec::new();
        for (r, row) in group.rows.iter().enumerate() {
            let shown: Vec<Line> = match &row.of {
                Of::Stays(text) => vec![Line { id: Id::Row(g, r, None), does: row.does.clone(), caps: stays(text), slots: Vec::new() }],
                Of::Set(name) => has(|who| matches!(who, Who::Set(_))).filter(|h| h.who == Who::Set(name.clone())).map(|h| Line::one(Id::Row(g, r, None), slot(h))).collect(),
                Of::Does(homes) => {
                    let one = homes.len() == 1;
                    let slot = |(home, key): (&super::list::Home, Option<String>)| Slot {
                        who: Who::Does(home.does.clone()),
                        says: if one { row.does.clone() } else { list().words(&home.does).into() },
                        home: Some(home.key.clone()),
                        key,
                    };
                    let slots = places.by_ref().take(homes.len()).map(slot).collect();
                    of_row((g, r), row, slots, open == Some(&Id::Row(g, r, None)))
                }
            };
            // (With what it is for switched off, a key does nothing.)
            if !row.with.as_ref().is_some_and(|with| value(with) == Some("off")) {
                lines.extend(shown);
            }
        }
        all.push((group.name.clone(), lines));
    }
    let sounds = has(|who| matches!(who, Who::Sound(_))).map(|h| Line::one(Id::Has(h.who.clone()), slot(h)));
    all.push((SOUNDS.into(), sounds.collect()));
    all.retain(|(_, lines)| !lines.is_empty());
    all
}

/// A key pressed for a line of ten: all of them, with what was held.
pub fn all_ten(key: &str) -> Option<Vec<String>> {
    let (held, digit) = parted(key);
    digits().any(|d| d == digit).then(|| digits().map(|d| with(held, &d)).collect())
}
