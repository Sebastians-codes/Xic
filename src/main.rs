use pulse::accent;

const HELP: &str = "\
Shows what the machine does, as a heartbeat.

usage: pulse [--accent COLOUR]

  --accent COLOUR   mark things in this colour, as #rrggbb. Without it pulse
                    takes the accent of xic and xiq and changes with it; where
                    there is none, its theme's own
  --version         say which version it is";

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
            println!("pulse {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        ["--accent", color] => match accent::parse(color) {
            Some(color) => Some(color),
            None => fail(&format!("{color} is no colour: it is written as #rrggbb")),
        },
        _ => fail(&format!("that is not known: {}\n\n{HELP}", words.join(" "))),
    };
    pulse::app::run(accent)
}

fn fail(why: &str) -> ! {
    eprintln!("pulse: {why}");
    std::process::exit(2)
}
