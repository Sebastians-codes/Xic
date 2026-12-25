//! What sound alone is written down as: an MP4 whose first track is all that
//! was heard together, as every player plays only the first; each program's own
//! come after it, for xlip to take in its place. While one program is heard
//! alone the two are the same bytes (`clip::mp4::long`).

use std::io;
use std::time::Duration;

use clip::mp4::long::{Fragment, Long, Named};
use clip::sound::{Frame, mix, silent};

use crate::config::CLIP_TRACKS;

/// The first track's name; xlip knows it too.
const ALL: &str = "All sound";
/// Samples a second of every file, whatever the sound server's.
pub const RATE: u32 = 48_000;
/// What its name ends with.
pub const KIND: &str = "m4a";

/// Begins a file: what is added, and its first bytes.
pub fn begin() -> (Long, Vec<u8>) {
    // Whose each is, is known at the end.
    let own = (1..=CLIP_TRACKS).map(|n| format!("Sound {n}"));
    let names: Vec<_> = [ALL.to_owned()].into_iter().chain(own).collect();
    let sounds = names.iter().enumerate();
    let sounds = sounds.map(|(track, name)| named(track, name));
    Long::begin(None, &sounds.collect::<Vec<_>>(), RATE)
}

fn named(track: usize, name: &str) -> Named<'_> {
    Named {
        track,
        name,
        on: track == 0,
    }
}

/// Adds what was heard on each of the `tracks`, a second at most: the bytes
/// that follow in the file.
pub fn add(long: &mut Long, tracks: Vec<Vec<Frame>>) -> Vec<u8> {
    let heard: Vec<_> = tracks.iter().filter(|t| !silent(t)).collect();
    let all = match heard[..] {
        // The very same, so that it is written once.
        [one] => one.clone(),
        [] => vec![[0; 2]; tracks.first().map_or(0, Vec::len)],
        _ => mix(&tracks),
    };
    let sounds: Vec<_> = [all].into_iter().chain(tracks).collect();
    long.add(&Fragment {
        pictures: &[],
        bytes: &[],
        until: Duration::ZERO,
        sounds: &sounds,
    })
}

/// The end of the file, `names` being whose each track is. One program needs
/// no track beside that of all.
pub fn end(long: &Long, names: &[String]) -> io::Result<Vec<u8>> {
    let own = names
        .iter()
        .zip(1..)
        .filter(|&(_, track)| long.heard(track));
    let own: Vec<_> = own.collect();
    let sounds = match own[..] {
        [] => return Err(io::Error::other("Nothing was to be heard")),
        [(name, _)] => vec![named(0, name)],
        _ => {
            let own = own.iter().map(|&(name, track)| named(track, name));
            [named(0, ALL)].into_iter().chain(own).collect()
        }
    };
    long.end(None, &sounds).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(levels: [i16; 2]) -> Vec<Vec<Frame>> {
        levels.map(|level| vec![[level; 2]; 100]).into()
    }

    fn ended(seconds: &[[i16; 2]]) -> (usize, io::Result<String>) {
        let (mut long, _) = begin();
        let bytes = seconds.iter().map(|&s| add(&mut long, heard(s)).len());
        let bytes = bytes.sum();
        let names = ["Spotify", "Discord", "Never heard"].map(str::to_owned);
        let end = end(&long, &names);
        let text = end.map(|b| String::from_utf8_lossy(&b).into_owned());
        (bytes, text)
    }

    fn says(end: &str) -> Vec<&str> {
        let names = [ALL, "Spotify", "Discord", "Never heard", "Sound 1"];
        names.into_iter().filter(|n| end.contains(n)).collect()
    }

    #[test]
    fn programs_have_tracks_of_their_own_after_that_of_all() {
        let (_, end) = ended(&[[500, 0], [0, 300], [0, 0]]);
        let end = end.unwrap();
        assert_eq!(says(&end), [ALL, "Spotify", "Discord"]);
        assert!(end.find(ALL) < end.find("Spotify"));
        assert_eq!(end.matches("trak").count(), 3);
    }

    #[test]
    fn one_program_is_the_only_track_under_its_name() {
        let (_, end) = ended(&[[0, 300], [0, 0]]);
        let end = end.unwrap();
        assert_eq!(
            (says(&end), end.matches("trak").count()),
            (vec!["Discord"], 1)
        );
    }

    #[test]
    fn only_where_two_are_heard_at_once_is_there_more_to_write() {
        // (The first has the silence of the whole file.)
        let one = ended(&[[500, 0], [500, 0]]).0;
        let two = ended(&[[500, 0], [500, 300]]).0;
        // What is of one is there once, else both and what they are together.
        assert!((400..1200).contains(&(two - one)), "{one} {two}");
    }

    #[test]
    fn rejects_what_was_silent_all_along() {
        let (_, end) = ended(&[[0, 1], [2, 0]]);
        assert!(end.unwrap_err().to_string().contains("Nothing"));
        assert!(ended(&[]).1.is_err());
    }
}
