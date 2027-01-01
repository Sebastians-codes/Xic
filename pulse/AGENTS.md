# pulse: rules for working here

A resource manager for xic that shows the machine as a heartbeat. Rust, on the Rust QxTui.

It lives in xic's repository and is installed with it, and its recorder is a service of the session.
The rules here hold for this folder; those of `xic/CLAUDE.md` are for xic. It also runs without xic,
then with no games and the accent of its theme.

## The heart is a reading, not decoration
- **How fast** it beats is how much of the CPU is in use: 50 at rest, 180 with every thread busy, in
  a straight line. So the beats each program adds sum up to the whole, and "what raises it" is a sum
  anyone can check. Nothing else may go into the rate.
- **How tall** a beat is: the busiest single thread. Slow and tall is one thread flat out.
- **How evenly** it beats: the share of time programs waited for CPU, memory or disk.
- What moves on the screen means something, or it is left out.
- The other vital signs (network, disk, cards, heat, battery) stand beside it and never go into it.
- What can't be told is said: time no program accounts for has a row of its own.

## Parts
    read    /proc and /sys in, numbers out. Takes both folders as arguments
    body    numbers in; rate, shares, signs, order and history out. Pure
    heart   the beats in time and their shape. Pure
    record  the last day in files of an hour, a frame every five seconds; `Tape` lays out a piece of
            it, and says what was at any moment between two frames
    diagnosis  frames in, what is not as it should be out. Pure
    clock   the time on the wall, by the system's time zone file
    xic     one question to xic's control socket, and its answer
    accent  the colour given with --accent, else xic's on the monitor pulse is on
    home    which of the windows in `xic windows` pulse is in, and so on which monitor: by the
            processes it was started by, in hyq by that one's name, else by its title. Pure but for
            `Home::of`
    game    when each frame of each game was shown, as `xic frames` says it, in; how it runs out. Pure
            but for the asking
    app     the only part that draws or knows QxTui

- Memory of a program is its fair share of the RAM (what several share is split between them) and
  what it has in swap. Never the resident size, which counts shared code for each, and never
  without swap: most of an idle program is there.
- No reading on the main thread. It looks twice a second (`LOOK`); what moves on the screen follows
  the even clock of `Pulse::shown`, never the moment a look came.
- A graphics card is never woken, nor kept awake: one that sleeps is not asked, and NVIDIA's tool runs
  only while a screen hangs on its card.
- Tests never read the real /proc and never signal a real process: both are handed in.
- A program is ended by its pidfd, after its start time was compared: a pid may be another's by now.

## Games
- Every game is followed, drawn, recorded and diagnosed by itself, in an order that does not change
  while they run. What there is no room for is left out, those out of sight first.
- A stutter is one frame that took much longer than is usual in that game (`Play::is_stutter`), never a
  low rate. Pictures are counted where they were shown, by xic: nothing is loaded into a game.
- An xic that does not know the question, or none at all, is no game and no error.

## The past
- One pulse at a time writes the record, whichever has the lock; `pulse --record` does nothing else.
  Files are only added to, and what is older than a day goes. A new kind of frame needs another
  `MAGIC`: files of another one are passed over, never guessed at.
- Going back, the whole screen shows a `Body` made from frames, and the live one goes on behind it.
  A view asks `Pulse::time` for the heart's clock and `Pulse::live` for what is now, whatever is
  shown.
- The beats of the past follow from the rates alone (`Record::beats`): whoever comes back to a moment
  finds the same ones. Nothing may depend on the way one came.
- Where nobody recorded there is nothing: no line, no beats, no mean of both ends.
- The past can't be changed: nothing is ended from there.
- The diagnosis is silent while all is well, and says at most three things, the worst first. Its
  "usual" is the last day, no more. A new rule needs a usual day in the tests on which it is silent.

## Looks
- Works in any terminal, with the same layout, keys and mouse; hyq only draws it better.
- One scale of colour, how hard something works (`heat`): the accent while calm, then fire. All else
  is the theme's own greys, and the accent for what is chosen. VeryVague is the default.
- The accent is the desktop's and changes at any time: every colour is taken from the theme as it is
  painted, and a change glides from what is seen, never jumps. A red accent must not look like heat.
- No solid background: the window may be see-through, over any picture. So lines fade by letting
  through, never by getting darker, and what is hidden is left out, not painted over.
- A curve is many strokes, one from where the last ended (`Sketch::stroke`): then hyq draws them as
  one line that goes from colour to colour, without a joint. What lies under a curve is light in
  columns of a pixel (`Sketch::column`). Both are cut by pixels, not by units: text can be any size.
- A height in a graph has one colour, so that nothing changes colour as it moves on.
- What marks something in a graph is a fine line in the graph's own colours: no dots, bars or beads.
- Two rows that change places glide, and the lower one makes way (`clear`): letters never cross.
- No boxes either: a hover is free `Words`, and the lines make way for them (`Sketch::leave`, `open`).
  What is chosen lies in a light (`Sketch::beam`); dots, which have none, fill the row.
- The graph's wheel looks closer at what lies under the pointer, which stays there (`Sight`).
- The field is a record: how far back is how long ago, and its ruler says so.
- pulse raises the pulse it shows. Only what moves in each frame is animated; what creeps or stands
  still has a `watch`, and nothing in the field's loop is worked out twice.
- The field is one camera's view of a plane: whatever is on it goes through `Plan`.
- Dots get drawing rules of their own (`Sketch::dots`): fewer lines, whole places, no moving camera.
  A change to the look is seen in hyq and in a plain terminal before it is done.
- Something QxTui lacks is built general in QxTui, not here.

## Rust
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe.
- Dependencies: std, `qxtui`, `rustix`. Any other needs the user's yes.
- Comments say why, never what.
