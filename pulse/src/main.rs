use pulse::accent;
use pulse::read::Reader;
use pulse::record::{self, Recorder};
use pulse::tell::Teller;

const HELP: &str = "\
Shows what the machine does, as a heartbeat.

usage: pulse [--accent COLOUR]
       pulse --record

  --accent COLOUR   mark things in this colour, as #rrggbb. Without it pulse
                    takes the accent xic and xiq have on the monitor it is on,
                    and changes with it; where there is none, its theme's own
  --record          show nothing and write down what the machine does, for
                    pulse to look back at: every five seconds, for a day.
                    What is wrong is told in a notification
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
            println!("pulse {}", env!("SOURCE_VERSION"));
            return Ok(());
        }
        ["--record"] => return record(),
        ["--accent", color] => match accent::parse(color) {
            Some(color) => Some(color),
            None => fail(&format!("{color} is no colour: it is written as #rrggbb")),
        },
        _ => fail(&format!("that is not known: {}\n\n{HELP}", words.join(" "))),
    };
    pulse::app::run(accent)
}

fn record() -> std::io::Result<()> {
    let Some(folder) = record::folder(|name| std::env::var(name).ok()) else {
        fail("there is no home folder to keep the record in")
    };
    // a pulse that is open may be writing it: this one goes on once that is closed
    loop {
        if let Some(recorder) = Recorder::open(&folder)? {
            let mut teller = Teller::new(&folder, |name| std::env::var(name).ok());
            return recorder.run(Reader::here(record::EVERY).with_flows(), |frame| {
                teller.hear(frame);
            });
        }
        std::thread::sleep(record::EVERY);
    }
}

fn fail(why: &str) -> ! {
    eprintln!("pulse: {why}");
    std::process::exit(2)
}
