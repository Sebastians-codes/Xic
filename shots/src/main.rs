use std::path::PathBuf;

use desk::accent;
use shots::app::Source;
use shots::work::Work;
use shots::{deliver, open, save};

const HELP: &str = "\
Edits a picture, in layers with masks and filters: cuts, turns, straightens and
lights it, heals and paints on it, points at things in it, and hides what is
nobody's business.

usage: shots [--accent COLOUR] [FILE | --copy ID]

  FILE              the picture; without one the newest screenshot. PNGs are
                    read by shots itself, photos and all others by ffmpeg;
                    a .shots file has the picture with all of its layers
  --copy ID         one of the copies xic keeps, as `copies` calls it
  --accent COLOUR   mark things in this colour, as #rrggbb. Without it shots
                    takes the accent xic and xiq have on the monitor it is on,
                    and changes with it; where there is none, its theme's own
  --version         say which version it is

Enter copies what came of it and closes, Ctrl+S saves it beside the picture,
which itself stays as it is. That is one flat picture. Ctrl+Shift+S asks in
which format, how large and what is told of the photo, or keeps the layers as a
.shots file to go on with another day: Ctrl+S saves that one from then on. What
is hidden is still there in such a file, so give away the picture and not that.

All there is stands in the menus and below a right click, with its key. The
wheel looks closer, its button moves the picture. The corners of a layer size
it, and with Ctrl each is pulled by itself, as to lay a picture on a wall.

The wand shows what a click would take before it is made. One more click in the
same place takes the whole thing that belongs to, and painting over a thing
takes it at once. With Shift that is added, with Ctrl it is taken away.

  V move   Q select   W wand    H brush   E eraser   J clone   D gradient
  A arrow  L line     B box     O oval    P pen      M marker  T text
  N number U hide     S spot    Z lens    C crop     G light   K looks
  X filters           R frame   and with Shift: J heal, H lighten, G curves

  1 to 7, + and -   another colour, another width; I takes a colour from the
                    picture, # writes one, F draws in the tool's other way
  arrows            move what is chosen, or go to a slider and slide it; with
                    Shift ten times as far
  Ctrl+A, Ctrl+I    choose all of the picture, or the other way round; with
                    Shift+A nothing. Del takes out what is chosen
  Ctrl+J            a copy of the layer, or of what is chosen of it; with
                    Shift that is cut out and moved to a layer of its own
  Ctrl+V            lay the picture on the clipboard over this one
  Ctrl+E            merge a layer with the one below, or a group into one; with
                    Shift all of them
  Ctrl+G            group the layers that are marked, by Ctrl or Shift and a
                    click in the list; with Shift take a group apart
  [ and ], F2       lay a layer lower or higher, name it
  Y, 0, Tab         the picture as it was, all of it, without the panel
  Ctrl+Z, Ctrl+Y    undo and redo";

fn main() -> std::io::Result<()> {
    let mut words = std::env::args_os().skip(1);
    let (mut accent, mut source) = (None, None);
    while let Some(word) = words.next() {
        let text = word.to_string_lossy().into_owned();
        let (option, mut value) = match text.split_once('=') {
            Some((option, value)) if option.starts_with("--") => (option, Some(value.to_owned())),
            _ => (&*text, None),
        };
        let mut of = || value.take().or_else(|| Some(words.next()?.to_string_lossy().into_owned()));
        match option {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--version" | "-V" => {
                println!("shots {}", env!("SOURCE_VERSION"));
                return Ok(());
            }
            "--accent" => {
                let color = of().unwrap_or_default();
                accent = Some(accent::parse(&color).unwrap_or_else(|| {
                    fail(&format!("{color} is no colour: it is written as #rrggbb"))
                }));
            }
            "--copy" => match of().and_then(|id| id.parse().ok()) {
                Some(id) => source = Some(Source::Copy(id)),
                None => fail("--copy is followed by the number of a copy"),
            },
            _ if option.starts_with('-') => fail(&format!("that is not known: {text}\n\n{HELP}")),
            _ => source = Some(Source::File(PathBuf::from(word))),
        }
    }
    let source = source.or_else(|| {
        let folder = save::folder(|name| std::env::var(name).ok())?;
        save::newest(&folder).map(Source::File)
    });
    let (source, work) = match source {
        Some(source) => {
            let work = open(&source);
            (source, work)
        }
        None => (Source::Copy(0), Err("There is no screenshot yet: Print takes one".to_owned())),
    };
    shots::app::run((source, work), accent)
}

/// The picture, or why there is none, which is said in the window: whoever opened that by a key
/// sees nothing else.
fn open(source: &Source) -> Result<Work, String> {
    match source {
        Source::File(path) => open::work(path),
        Source::Copy(id) => Ok(open::of_bytes(deliver::copied(*id)?)?.into()),
    }
}

fn fail(why: &str) -> ! {
    eprintln!("shots: {why}");
    std::process::exit(2)
}
