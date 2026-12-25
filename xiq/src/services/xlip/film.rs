//! Small pictures of a clip for its timeline: at even places in it, a few at
//! a time, each handed on as it is there.

use super::*;

/// How large each is.
pub const SMALL: (u32, u32) = (192, 108);
/// This far apart, the pictures that need no other will do.
const KEYS_DO: f64 = 0.7;

/// What is asked for: of the clip at `path`, the pictures `first` and on of
/// those that are `apart` seconds from each other.
pub struct Stills {
    pub path: PathBuf,
    pub apart: f64,
    pub first: u32,
    pub count: u32,
}

impl Stills {
    /// With `keys` only the pictures that need no other are read, so that it
    /// takes no longer for a longer clip's others.
    fn command(&self, keys: bool) -> Command {
        let (w, h) = SMALL;
        let length = self.apart * self.count as f64;
        let mut ask = command("ffmpeg");
        ask.args(["-nostdin", "-loglevel", "error"]);
        if keys {
            ask.args(["-skip_frame", "nokey"]);
        }
        ask.args(["-ss", &format!("{:.3}", self.apart * self.first as f64), "-t", &format!("{length:.3}"), "-i"]).arg(&self.path);
        // The last one stands in for those a clip of few key pictures lacks.
        let how = format!("tpad=stop_mode=clone:stop_duration={length:.3},fps={:.8}:round=up,scale={w}:{h}:force_original_aspect_ratio=increase:flags=area,crop={w}:{h}", 1.0 / self.apart);
        ask.args(["-vf", &how, "-frames:v", &self.count.to_string(), "-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"]);
        ask.stdout(Stdio::piped());
        ask
    }
}

/// Reads what is asked for, for as long as that is the last thing asked for.
pub(super) fn perform(stage: &Arc<Stage<Stills>>, turn: u64, wanted: &Stills, tell: &Tell) {
    let mut bytes = vec![0u8; (SMALL.0 * SMALL.1 * 4) as usize];
    // A clip of few that need no other may have none there: then all are read.
    for keys in [true, false] {
        if keys && wanted.apart < KEYS_DO {
            continue;
        }
        let Some(mut from) = stage.start(turn, wanted.command(keys)) else { break };
        let Some(mut out) = from.stdout.take() else { break };
        let mut any = false;
        for n in wanted.first..wanted.first + wanted.count {
            if out.read_exact(&mut bytes).is_err() || !tell.say(Done::Still { turn, n, px: Arc::new(pixels(&bytes)) }) {
                break;
            }
            any = true;
        }
        if any {
            break;
        }
    }
    if stage.wants(turn) {
        tell.say(Done::Stills { turn });
    }
}
