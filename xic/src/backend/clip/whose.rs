//! Which track a program's sound goes to: the game's own first, then one for
//! each program by its name. What is asked of the system is a process's
//! parent, name and Steam game; the choosing is pure.

use std::fs;

use pipewire::graph::Playing;

use crate::backend::control::peer::{number_given, parent};
use crate::config::{CLIP_TRACKS, NAMELESS};

pub const GAME: usize = 0;
pub const MICROPHONE: usize = 1;
/// The last is for all there is no other left for.
const REST: usize = CLIP_TRACKS - 1;
/// Parents looked at: more is a loop.
const DEEPEST: usize = 32;

/// The game as xic knows its window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub app_id: String,
    /// The process its window is of; none for an X11 one, whose is known only
    /// to the X server.
    pub process: Option<u32>,
}

/// A process, as far as it matters here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    /// The file it runs, as it was started.
    pub program: String,
    /// The Steam game it belongs to.
    pub steam: Option<u32>,
}

/// The process and those it was started by, nearest first.
pub fn line(process: u32) -> Vec<Process> {
    let mut line = Vec::new();
    let mut next = Some(process).filter(|&p| p > 1);
    while let Some(id) = next
        && line.len() < DEEPEST
    {
        let read = |what: &str| fs::read(format!("/proc/{id}/{what}")).unwrap_or_default();
        let first = |bytes: Vec<u8>| {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        };
        line.push(Process {
            id,
            program: first(read("cmdline")),
            steam: number_given(id, "SteamAppId").filter(|&app| app != 0),
        });
        next = parent(id);
    }
    line
}

/// The file's name alone, however its path is written.
fn file(program: &str) -> &str {
    program.rsplit(['/', '\\']).next().unwrap_or(program)
}

impl Game {
    /// Whether what `line` begins with plays the game's sound.
    pub fn is(&self, line: &[Process]) -> bool {
        let steam = self.app_id.strip_prefix("steam_app_");
        let steam = steam.and_then(|app| app.parse().ok());
        let named = |p: &Process| {
            // Wine names a window after its program.
            !self.app_id.is_empty() && file(&p.program).eq_ignore_ascii_case(&self.app_id)
        };
        let own = |p: &Process| Some(p.id) == self.process || named(p);
        line.iter().any(own) || steam.is_some() && line.first().is_some_and(|p| p.steam == steam)
    }
}

/// What a program is called to the user.
pub fn name(playing: &Playing) -> String {
    let [application, binary, _] = &playing.names;
    let nameless =
        |name: &str| name.is_empty() || NAMELESS.iter().any(|n| name.to_lowercase().starts_with(n));
    let chosen = match nameless(application) && !binary.is_empty() {
        true => file(binary),
        false => application,
    };
    let chosen = chosen.strip_suffix(".exe").unwrap_or(chosen);
    let plain: String = chosen
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    let mut letters = plain.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Something".to_owned(),
    }
}

/// The tracks and what is on them.
#[derive(Clone, Debug)]
pub struct Tracks {
    /// Empty where it is nobody's yet.
    names: Vec<String>,
    /// The first is the game's.
    game: bool,
}

impl Tracks {
    /// With a track for the `game`, if there is one.
    pub fn new(game: Option<&str>) -> Self {
        Tracks {
            names: vec![game.unwrap_or_default().to_owned(), "Microphone".to_owned()],
            game: game.is_some(),
        }
    }

    /// The track of the program `name`: the one it had before, a new one, one
    /// whose program is gone, which `left` says, or the last with others.
    pub fn of(&mut self, name: &str, left: impl Fn(usize) -> bool) -> usize {
        let fixed = |i| i == MICROPHONE || i == REST || self.game && i == GAME;
        let mut open = (0..self.names.len()).filter(|&i| !fixed(i));
        let called = |what: &str| open.clone().find(|&i| self.names[i] == what);
        let own = called(name).or_else(|| called(""));
        if own.is_none() && self.names.len() < REST {
            self.names.push(name.to_owned());
            return self.names.len() - 1;
        }
        if let Some(index) = own.or_else(|| open.find(|&i| left(i))) {
            name.clone_into(&mut self.names[index]);
            return index;
        }
        if self.names.len() == REST {
            self.names.push("Others".to_owned());
        }
        REST
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: u32, program: &str, steam: Option<u32>) -> Process {
        Process {
            id,
            program: program.to_owned(),
            steam,
        }
    }

    fn game(app_id: &str, process: Option<u32>) -> Game {
        let app_id = app_id.to_owned();
        Game { app_id, process }
    }

    #[test]
    fn accepts_the_window_s_process_and_what_it_started() {
        let line = [process(9, "wine64", None), process(5, "gamescope", None)];
        assert!(game("gamescope", Some(5)).is(&line));
    }

    #[test]
    fn accepts_a_steam_game_and_a_windows_program_by_its_file() {
        let line = [process(9, "C:\\Games\\Overwatch.exe", Some(2357570))];
        assert!(game("steam_app_2357570", None).is(&line));
        assert!(game("overwatch.exe", None).is(&line));
    }

    #[test]
    fn rejects_other_programs_and_other_games() {
        let discord = [process(9, "/opt/discord/Discord", None)];
        for of in ["steam_app_2357570", "overwatch.exe", ""] {
            assert!(!game(of, Some(5)).is(&discord), "{of}");
        }
        let other = [process(9, "x.exe", Some(77))];
        assert!(!game("steam_app_2357570", None).is(&other));
        assert!(!game("", None).is(&[process(9, "", None)]));
    }

    #[test]
    fn a_program_that_only_steam_started_with_the_game_open_is_not_it() {
        // Its own is what counts, not that of one that started it.
        let line = [process(9, "firefox", None), process(5, "x", Some(7))];
        assert!(!game("steam_app_7", None).is(&line));
    }

    fn named(application: &str, binary: &str) -> String {
        name(&Playing {
            node: 1,
            process: None,
            names: [application, binary, ""].map(str::to_owned),
        })
    }

    #[test]
    fn programs_have_the_names_the_user_knows() {
        assert_eq!(named("spotify", "spotify"), "Spotify");
        assert_eq!(named("WEBRTC VoiceEngine", "Discord"), "Discord");
        assert_eq!(named("ALSA plug-in [java]", "/usr/bin/java"), "Java");
        assert_eq!(named("", "Battle.net.exe"), "Battle.net");
        assert_eq!(named("", ""), "Something");
        assert_eq!(named("a\nb", ""), "Ab");
    }

    #[test]
    fn a_program_keeps_its_track_and_those_too_many_share_the_last() {
        let mut tracks = Tracks::new(Some("A game"));
        let mut of = |name: &str| tracks.of(name, |_| false);
        assert_eq!((of("Discord"), of("Spotify")), (2, 3));
        assert_eq!(of("Discord"), 2);
        // Also one called as the game is.
        assert_eq!(of("A game"), 4);
        let more: Vec<_> = (0..6).map(|n| of(&n.to_string())).collect();
        assert_eq!(more, [5, 6, 7, 7, 7, 7]);
        assert_eq!(tracks.names().len(), CLIP_TRACKS);
        assert_eq!(tracks.names()[REST], "Others");
    }

    #[test]
    fn without_a_game_its_track_is_a_program_s_too() {
        let mut tracks = Tracks::new(None);
        let mut of = |name: &str| tracks.of(name, |_| false);
        assert_eq!((of("Discord"), of("Spotify"), of("Discord")), (0, 2, 0));
        assert_eq!(tracks.names(), ["Discord", "Microphone", "Spotify"]);
    }

    #[test]
    fn a_program_that_is_gone_leaves_its_track_to_the_next_once_all_are_given() {
        let mut tracks = Tracks::new(None);
        // While there are others, none is taken from anyone.
        let given = (0..7).map(|n| tracks.of(&n.to_string(), |i| i == 3 && n > 5));
        assert_eq!(given.collect::<Vec<_>>(), [0, 2, 3, 4, 5, 6, 3]);
        assert_eq!(tracks.of("2", |_| false), REST, "its own is another's");
        assert_eq!(tracks.of("6", |_| true), 3);
        assert_eq!(tracks.names()[3], "6");
        // Not the microphone's, nor that of the others.
        assert_eq!(tracks.of("8", |i| i == MICROPHONE || i == REST), REST);
    }

    #[test]
    fn a_process_s_line_is_read_from_the_system() {
        let own = line(std::process::id());
        assert_eq!(own[0].id, std::process::id());
        assert!(own.len() > 1 && !own[0].program.is_empty());
    }
}
