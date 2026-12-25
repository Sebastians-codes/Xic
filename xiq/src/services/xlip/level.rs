//! How loud a file is, and what makes those that are joined equally loud: one
//! was recorded with the game turned down, the next in the middle of a fight.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use super::command;
use super::edit::{Edit, Source};
use super::shots::Shot;
use super::sound::MOST;

/// How loud each of a file's tracks is, in LUFS: as long as it is, as the ear
/// has it, and without what is quiet in between.
pub type Loud = Arc<[f32]>;

/// What each file is brought to, about as loud as what is on the web.
const LEVEL: f64 = -16.0;
/// No more is made of one that is quiet. (Nothing hums in it: it never went
/// through the air. Many play with the game turned far down.)
const UP: f64 = 24.0;
/// There is nothing to be heard in what is quieter than this.
const SILENT: f64 = -60.0;
/// What ffmpeg says of silence.
const NOTHING: f32 = -70.0;

/// What ffmpeg's `ebur128` says at its end.
pub fn told(said: &str) -> f32 {
    let mut all = said.lines().filter_map(|l| l.trim().strip_prefix("I:")?.trim().strip_suffix("LUFS")?.trim().parse::<f32>().ok());
    all.next_back().filter(|l| l.is_finite()).unwrap_or(NOTHING).max(NOTHING)
}

/// Listens to all of the file at `path`: a minute of a track takes a tenth of
/// a second.
pub fn measure(path: &Path, of: &Source) -> Loud {
    let track = |k: usize| {
        let mut ask = command("ffmpeg");
        ask.args(["-nostdin", "-hide_banner", "-nostats", "-i"]).arg(path);
        ask.args(["-map", &format!("0:a:{}", of.stream(k)), "-af", "ebur128=framelog=quiet", "-f", "null", "-"]).stderr(Stdio::piped());
        ask.output().map_or(NOTHING, |done| told(&String::from_utf8_lossy(&done.stderr)))
    };
    (0..of.tracks.len().min(MOST)).map(track).collect()
}

impl Edit {
    /// How much louder what is of `shot` is made: all that is heard of its file
    /// is then as loud as that of the others. That follows which tracks are on,
    /// not how loud they are set, or that would do nothing.
    pub fn evened(&self, shot: &Shot) -> f64 {
        let Some(loud) = shot.loud.as_ref().filter(|_| self.even) else { return 1.0 };
        let on = shot.lanes.iter().zip(loud.iter()).filter(|(lane, _)| self.voices.get(**lane).is_some_and(|v| v.on));
        let is = 10.0 * on.map(|(_, l)| 10f64.powf(*l as f64 / 10.0)).sum::<f64>().log10();
        if is < SILENT {
            return 1.0;
        }
        10f64.powf((LEVEL - is).min(UP) / 20.0)
    }

    /// Takes note of how loud its files are, as `loud` says, of those it was
    /// not known of. True if there were any.
    pub fn learn(&mut self, loud: impl Fn(&Shot) -> Option<Loud>) -> bool {
        let mut new = false;
        for shot in self.shots.iter_mut().filter(|s| s.loud.is_none()) {
            shot.loud = loud(shot).filter(|l| l.len() == shot.of.tracks.len().min(MOST));
            new |= shot.loud.is_some();
        }
        new
    }

    /// The same by listening to them, each once.
    pub fn listen(&mut self) {
        while let Some(shot) = self.shots.iter().find(|s| self.even && s.loud.is_none()) {
            let (path, of) = (shot.path.clone(), shot.of.clone());
            let loud = measure(&path, &of);
            for shot in self.shots.iter_mut().filter(|s| s.path == path) {
                shot.loud = Some(loud.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two files, of which the second has a track of its own.
    fn joined(loud: [Option<&[f32]>; 2]) -> Edit {
        let of = |tracks: &[&str]| Source { length: 10.0, tracks: tracks.iter().map(|t| t.to_string()).collect(), ..Default::default() };
        let own = of(&["Overwatch"]);
        let mut edit = Edit::none(&own);
        assert!(edit.append((Path::new("/a.mp4"), &own), Path::new("/b.mp4"), &of(&["Portal", "Discord"])));
        for (shot, loud) in edit.shots.iter_mut().zip(loud) {
            shot.loud = loud.map(Loud::from);
        }
        edit
    }

    fn evened(edit: &Edit) -> Vec<f64> {
        edit.shots.iter().map(|s| (20.0 * edit.evened(s).log10() * 10.0).round() / 10.0).collect()
    }

    #[test]
    fn a_loud_one_is_made_quieter_and_a_quiet_one_louder() {
        let mut edit = joined([Some(&[-9.0]), Some(&[-24.0, -30.0])]);
        assert_eq!(evened(&edit), [-7.0, 8.0]);
        // As loud as what is heard of it is together.
        edit.voices[1].on = true;
        assert_eq!(evened(&edit), [-7.0, 7.0]);
        // Turned down by the user it stays so.
        edit.voices[0].volume = 50;
        assert_eq!(evened(&edit), [-7.0, 7.0]);
        edit.even = false;
        assert_eq!(evened(&edit), [0.0, 0.0]);
    }

    #[test]
    fn what_is_silent_or_not_known_stays_as_it_is_and_little_is_not_made_much() {
        assert_eq!(evened(&joined([None, Some(&[-65.0, -10.0])])), [0.0, 0.0]);
        assert_eq!(evened(&joined([Some(&[-45.0]), Some(&[-16.0, -70.0])])), [24.0, 0.0]);
    }

    #[test]
    fn each_file_is_learned_once() {
        let mut edit = joined([None, Some(&[-20.0, -20.0])]);
        // (One that says too little is not of this file.)
        assert!(!edit.learn(|_| Some(Loud::from([-9.0, -9.0]))));
        assert!(edit.learn(|_| Some(Loud::from([-9.0]))) && !edit.learn(|_| Some(Loud::from([-1.0]))));
        assert_eq!(evened(&edit), [-7.0, 4.0]);
    }

    #[test]
    fn reads_what_ffmpeg_says_and_takes_the_rest_for_silence() {
        let said = "[Parsed_ebur128_0 @ 0x7f] Summary:\n\n  Integrated loudness:\n    I:         -27.1 LUFS\n    Threshold: -37.1 LUFS\n";
        assert_eq!(told(said), -27.1);
        for nothing in ["", "    I:   nan LUFS", "    I:  -inf LUFS", "    I: LUFS"] {
            assert_eq!(told(nothing), NOTHING, "{nothing}");
        }
    }
}
