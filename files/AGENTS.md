# files: rules for working here

A file manager that replaces any other. Rust, on the Rust QxTui. It does at least all that the C#
QxFiles (`~/source/projects/QxFiles`, read only) and Dolphin and Nautilus do, and much better:
QxFiles says what it must be able to do, not how.

## The bar
- Looks: a calm, finished window: sidebar, tabs, a path of clickable parts, real columns, a grid with
  thumbnails, QxTui's icons, animations that say where something went. Good in a plain terminal too.
- Instant: 100,000 files open, sort and filter without a wait; a copy never holds the window up.
- Nothing is lost: every action can be undone; a cut-off copy can be taken up again; a conflict shows
  both files.
- Easy and quick: everything by mouse, by keys and from one searchable list of commands.
- Each hand-in says in one line what is better than in QxFiles, Dolphin and Nautilus, with a number
  where it is speed.

## Safety: a file manager can destroy the user's files
- Tests and tries work ONLY in folders you made under your scratch. Never in the home folder, never on
  the real trash, mounts, bookmarks, recent list or mimeapps: every module takes its folders (data,
  config, runtime) as arguments, and tests hand it their own.
- No test gives a job that changes things a path outside its own folder, not even to see it refused:
  `/` or the home folder behind a guard that failed is gone. Check a guard as a pure function.
- Nothing is overwritten without a question. A move over file systems copies, checks, then deletes. A
  copy cut off leaves no half file under the final name. Links are never followed when deleting.
  Names are bytes (`OsStr`): never lossy when acting on them. Programs get paths as arguments, no shell.
- The desktop's settings (default program, D-Bus service, portal) are changed by nobody: `files` can
  offer it (`files --make-default`), and the user is asked first.

## As the program for pictures, videos and PDFs
- `files FILE` looks at the file: the viewer has the whole window, the file's like lie beside it once
  the folder is read, and the window goes with the viewer. L leads to the folder instead. Several files
  are gone through as they were given, and what the viewer can't show is picked in its folder.
  `--select` only ever picks, as "show in folder" does.
- It is the default for nothing by itself: the entry has no `MimeType`, and xiq's settings offer it for
  what `X-Xic-Opens` names there. What the viewer learns to show is named there too.
- A `.shots` file, a picture with its layers, has what it looks like in front of them (`preview::front`),
  and that is what is shown, small and large. Opening one is for shots, which goes on with it; where
  there is none, the viewer has it.
- It never starts itself for a file it could not show, in no window: two that hand on to each other
  would do so for ever (`open::is_us`).
- `xdg-open` starts it without a terminal. It then opens a window with itself in it.

## Parts
A module each, in `src/<name>/`: `ops`, `app`, `desktop`, `preview`, `read`. Only `app` and `preview`
draw. The others know nothing of `Ui`: plain functions and jobs that take a `Send` callback for
progress and a cancel flag; `app` runs them with `Ui::spawn`. Public types first.

## Colours
- The accent is the desktop's, of the monitor the window is on, and changes at any time (`../desk`,
  shared with pulse): every colour is taken from the theme as it is painted and none is kept. Without
  xic it is the theme's own.
- The accent is what is chosen, and folders. How much there is of something (a full disk, how far a
  song is, a volume) is `shade::level`, what was found `shade::mark`; where the user has one accent in
  use all three are the same.
- With more in use, kinds of things are told apart by them (`Kind::colour`): folders and archives have
  the first, pictures, music and videos the second, what one reads and writes the third. A folder that
  the user keeps one of these in has its colour (`folder_art::holds`). With one accent in use the
  kinds have the theme's own colours, as they always had.
- A picture that has an accent in it is painted again only every few steps of a change
  (`folder_accents`), and the one before stays until it is there.

## Rust
- Edition 2024, no warnings, `make check` green (under a minute). rustfmt decides the layout.
- Dependencies: std, `desk`, `rustix`, `libc`. Any other needs the overseer's yes. Installed programs
  (ffmpeg, pdftoppm, bsdtar, 7z, udisksctl, gio) are fine as helpers; say plainly when one is missing.
- No work on the main thread that can wait on a disk. First screen under 30 ms.
- Works in any terminal.
- Something QxTui lacks is built general in QxTui, not here: tell the overseer.
- Comments say why, never what.
- Hand in early: the smallest whole piece first.
