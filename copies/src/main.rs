use std::os::unix::process::CommandExt;
use std::process::Command;

use desk::accent;

const HELP: &str = "\
Shows what you copied, to copy it again.

usage: copies [--accent COLOUR]

  --accent COLOUR   mark things in this colour, as #rrggbb. Without it copies
                    takes the accent xic and xiq have on the monitor it is on,
                    and changes with it; where there is none, its theme's own
  --version         say which version it is

Type to find one, Tab shows one kind alone, Enter copies it again and closes;
Ctrl+E opens a picture in shots. xic keeps the copies, in memory and until you
log out. What a password manager copies it leaves out.";

fn main() -> std::io::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().flat_map(|word| word.splitn(2, '=')).collect();
    let accent = match words[..] {
        [] => None,
        ["--help" | "-h"] => {
            println!("{HELP}");
            return Ok(());
        }
        ["--version" | "-V"] => {
            println!("copies {}", env!("SOURCE_VERSION"));
            return Ok(());
        }
        ["--accent", color] => match accent::parse(color) {
            Some(color) => Some(color),
            None => fail(&format!("{color} is no colour: it is written as #rrggbb")),
        },
        _ => fail(&format!("that is not known: {}\n\n{HELP}", words.join(" "))),
    };
    let Some((shots, id)) = copies::app::run(accent)? else { return Ok(()) };
    let mut shots = Command::new(shots);
    shots.args(["--copy", &id.to_string()]);
    if let Some(accent) = accent.map(|accent| accent.to_rgb()) {
        let [r, g, b] = [accent.r(), accent.g(), accent.b()];
        shots.args(["--accent", &format!("#{r:02x}{g:02x}{b:02x}")]);
    }
    // it has the window from here on
    Err(shots.exec())
}

fn fail(why: &str) -> ! {
    eprintln!("copies: {why}");
    std::process::exit(2)
}
