//! What the desk is asked about still pictures: a screenshot, or the colour
//! of a point on the screen. Pure, as the desk is.

use dbus::{Malformed, Message, Writer};

use super::{Act, Desk, Pending, Response, answer, entry, respond};

pub const SHOT: &str = "org.freedesktop.impl.portal.Screenshot";

/// What can be taken, as the interface counts them.
const SCREEN: u32 = 1;
const AREA: u32 = 4;

/// What the interface says of itself, by name.
pub const FACTS: [(&str, u32); 2] = [("AvailableTargets", SCREEN | AREA), ("version", 3)];

/// The most asked for at once.
const MOST: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Every monitor.
    Screen,
    /// What the user drags a rectangle round.
    Area,
    /// The colour of the point the user clicks.
    Colour,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Taken {
    /// A picture, where its file is.
    Picture(String),
    /// Red, green and blue from 0 to 1.
    Colour([f64; 3]),
}

/// One that is being taken.
#[derive(Debug)]
pub struct Shot {
    pub number: u64,
    pub pending: Pending,
}

/// What a `Screenshot` asks for; none for what cannot be taken.
fn wanted(call: &Message) -> Result<Option<Want>, Malformed> {
    let mut read = call.arguments();
    for _ in 0..3 {
        read.string()?;
    }
    let (mut interactive, mut target) = (false, None);
    let mut all = read.array(b'{')?;
    while !all.is_empty() {
        all.pad(8)?;
        let (key, signature) = (all.string()?, all.variant()?);
        match (key, signature) {
            ("interactive", "b") => interactive = all.boolean()?,
            ("target", "u") => target = Some(all.uint()?),
            _ => all.skip(signature)?,
        }
    }
    Ok(match (target, interactive) {
        (Some(SCREEN), _) | (None, false) => Some(Want::Screen),
        (Some(AREA), _) | (None, true) => Some(Want::Area),
        _ => None,
    })
}

impl Desk {
    /// Answered later, unless it cannot be.
    pub(super) fn take(
        &mut self,
        call: &Message,
        acts: &mut Vec<Act>,
    ) -> Result<Option<Message>, Malformed> {
        let want = match call.member.as_str() {
            "PickColor" => Some(Want::Colour),
            _ => wanted(call)?,
        };
        let request = call.arguments().string()?.to_owned();
        let Some(want) = want.filter(|_| self.shots.len() < MOST) else {
            return Ok(Some(respond(answer(call), Response::Failed, |_| {})));
        };
        self.made += 1;
        self.shots.push(Shot {
            number: self.made,
            pending: Pending::of(call, request),
        });
        acts.push(Act::Take {
            shot: self.made,
            want,
        });
        Ok(None)
    }

    /// What came of shot `number`.
    pub fn took(&mut self, number: u64, got: Result<Taken, Response>, acts: &mut Vec<Act>) {
        let Some(at) = self.shots.iter().position(|s| s.number == number) else {
            return;
        };
        let pending = self.shots.remove(at).pending;
        let response = got.as_ref().err().copied().unwrap_or(Response::Done);
        pending.answer(response, acts, |w| match got {
            Ok(Taken::Picture(uri)) => entry(w, "uri", "s", |w| w.string(&uri)),
            Ok(Taken::Colour(colour)) => entry(w, "color", "(ddd)", |w| rgb(w, colour)),
            Err(_) => {}
        });
    }

    /// Whoever asks this way no longer waits for a shot: whether one was.
    pub(super) fn untake(&mut self, gone: impl Fn(&Pending) -> bool, acts: &mut Vec<Act>) -> bool {
        let numbers = self.shots.iter().filter(|s| gone(&s.pending));
        let numbers: Vec<u64> = numbers.map(|s| s.number).collect();
        for &number in &numbers {
            acts.push(Act::End(number));
            self.took(number, Err(Response::Cancelled), acts);
        }
        !numbers.is_empty()
    }
}

fn rgb(w: &mut Writer, colour: [f64; 3]) {
    w.structure(|w| colour.into_iter().for_each(|part| w.double(part)));
}
