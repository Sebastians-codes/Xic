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
    words   how sizes, times and days are said. Pure
    tell    what the recorder says to others: warnings to the desktop, and its beat to xiq's bar.
            `Bell` decides what is worth a warning, and is pure
    ../desk a crate shared with files, copies and shots: one question to xic's control socket (`xic`),
            which window and so which monitor pulse is on (`home`), the desktop's accents, followed
            and glided to (`Wearer`), unless one was given with --accent, and what draws (`Sketch`)
    game    when each frame of each game was shown, as `xic frames` says it, in; how it runs out. Pure
            but for the asking
    about   what there is to know of one program beside its figures: who started it, with what,
            what it holds open
    live    what one program does right now: its threads, files, disk and card. Two looks make it
    links   how much each TCP connection has carried, asked of the kernel (sock_diag)
    flows   what each program has read, written, received and sent so far, looked at with the rest
    away    a day's frames in, what happened in it out. Pure
    day     a day's frames in, one program minute by minute out. Pure
    drain   what the battery went to, shared out. Pure
    session each time a game was played, kept in `games`, which outlives the record
    slow    holding a program back, by a scope of systemd with a limit
    app     the only part that draws or knows QxTui. In it:
            glide   what is seen of each figure on its way to what it is, by the steps of `desk::glide`
            find    the line in the list's head one types into
            errand  the thread for all that takes longer than a frame
            deeds   ending, pausing, holding back, going to a window
            offer   what can be done, what is asked and what came of it: a line that unfolds where
                    one looks
            pages   which page stands in the field's place, and what it was told
            page/   the pages themselves. Each says what is on it (`Sheet`); `mod` lays it out
            vivid   the live figures of the chosen program, and their last minute
            travel  going about in the past by keys; `goto` is the time one types
            strip   the whole day below the graph; `across` is its axis, on which nights are folded
            sight   which piece of time the graph shows
            curve   a value over time as a curve with light under it, for all but the rate

- Memory of a program is its fair share of the RAM (what several share is split between them) and
  what it has in swap. Never the resident size, which counts shared code for each, and never
  without swap: most of an idle program is there.
- No reading on the main thread. It looks twice a second (`LOOK`); what moves on the screen follows
  the even clock of `Pulse::shown`, never the moment a look came.
- A graphics card is never woken, nor kept awake: one that sleeps is not asked, and NVIDIA's tool runs
  only while a screen hangs on its card.
- Tests never read the real /proc and never signal a real process: both are handed in.
- A program is ended by its pidfd, after its start time was compared: a pid may be another's by now.

## Doing something to a program
- Pausing is SIGSTOP, and p again lets it go on. What keeps the screen going is never paused or
  held back (`SCREEN`, and whoever pulse itself was started by): nobody could let it go again.
- Held back means a scope of its own, `pulse-slow-….scope`, with a CPUQuota. What is held back is
  read from there and never remembered: every pulse knows it, also one opened later. Its service goes
  on having the process.
- What can be done stands nowhere until it is wanted: Space or the right button unfolds a line (`offer`)
  right below the program's row, or beside its hill if that was clicked. Only its page always has it,
  below the name. What is asked, and what came of it, stands in the same place: never at the foot of
  the window, and never in a box. Wherever it is, the pointer does the same: a click chooses, a double
  click opens the page, the right button unfolds the line.
- While something is asked all keys are for it, so nothing is done by mistake.
- Going to a window is xiq's doing (`xiq window N`); the number comes from `xic windows`. Without them
  it is said that it can't be done.

## The pages
- The last minute of every program and process is known before its page is opened: what it adds,
  holds, reads, writes, receives and sends. The rest (threads, files, who it talks to) is looked at
  twice a second and only while its page is open.
- The last minute is whole from the start: what was before pulse was opened comes from the record
  (`Body::remember`). Before there were two looks nobody did nothing: it is not known, and no zero.
- A page about a program follows the moment that is shown. Its minute ends there, slides to where one
  goes (`Slide`) as the graph does, and each part keeps its place. What the record does not know is
  said, and what is only known of now (threads, open files) is not shown of then.
- The day on a page is gone along as the strip is, and the page stays (`Visit::Along`). What is
  pointed at in one curve is marked in all that go along the same time.
- A double click opens it, so an arrow or Enter unfolds a program and a click only chooses.
- A curve that is live is drawn one look (`LOOK`) late: how it goes on from there is known then.
- What can't be told is said there too: UDP is not counted by the kernel, NVIDIA does not say what
  each program does, and of others' programs only the system knows the files.
- How long a thread waited for a core is believed only as far as the kernel's pressure allows: now and
  then it books sleep as waiting, half a second at once (`live::told`).
- What the battery went to is a guess and called one. Where the record has no watts, from a recorder
  older than that, they follow from how long it was to last. What the machine takes at its calmest is a part by
  itself; what goes beyond is shared out by the CPU each had then, so it sums up to all of it. Beside
  the guess stands what is measured: what the battery gives right now, and the cards of it.
- `here` in the record's folder says when somebody was last at pulse. Away is ten minutes without a
  key or the pointer; of what happened then only trouble is told unasked.
- A page has one large figure. `?` opens the page of all keys; there is no row of them on the screen,
  but a faint "? keys" at the foot.
- A page uses the room it has (`fit`, `stack`): lists have all their lines before curves get higher
  than good (`GOOD`), and a high window says more: who a program talks to, and its processes, each
  with a page of its own. A list keeps the room it once had, so that nothing below it moves.
- What does nothing is one line ("37 more do nothing"), and a curve of which nothing is known is no
  tile: it is said in the facts.

## Games
- Every game is followed, drawn, recorded and diagnosed by itself, in an order that does not change
  while they run. What there is no room for is left out, those out of sight first.
- A stutter is one frame that took much longer than is usual in that game (`Play::is_stutter`), never a
  low rate. Pictures are counted where they were shown, by xic: nothing is loaded into a game.
- An xic that does not know the question, or none at all, is no game and no error.

## The past
- One pulse at a time writes the record, whichever has the lock; `pulse --record` does nothing else.
  Files are only added to, and what is older than a day goes. What is new comes at the end of a
  frame, where an older pulse leaves it aside and a newer one knows when it is missing. Any other
  change needs another `MAGIC`: files of another one are passed over, never guessed at.
- Going back, the whole screen shows a `Body` made from frames, and the live one goes on behind it.
  A view asks `Pulse::time` for the heart's clock and `Pulse::live` for what is now, whatever is
  shown.
- The beats of the past follow from the rates alone (`Record::beats`): whoever comes back to a moment
  finds the same ones. Nothing may depend on the way one came.
- Where nobody recorded there is nothing: no line, no beats, no mean of both ends. On the day's strip
  half an hour and more of it is folded, and says how long it was off.
- The strip: what the graph shows lies in soft light, trouble underlines the day in its warmth, and a
  game in grey. It has no marks that stand on it but where one is and where one points.
- Each way of going somewhere has the graph follow: `center` for what is far, `reveal` for a step.
  It slides there, and never by more than a bit over its own width.
- The past can't be changed: nothing is ended from there.
- The diagnosis is silent while all is well, and says at most three things, the worst first. Its
  "usual" is the last day, no more. A new rule needs a usual day in the tests on which it is silent.

- A warning is a problem one can do something about: memory nearly full, a hot processor, a program
  whose memory only grows or that is stuck for long. Each is told once, and again only after it was
  well for an hour; never what is merely loud, and nothing of what lies on the record from before.
- Only the recorder warns, so that there is one warning and not one for each open pulse.

## The heart in xiq's bar
- pulse says and xiq draws: an open one tells of each beat as it begins (`xiq heart`), the recorder
  every five seconds how fast it beats. An xiq that is not there, or does not know it, is no error.

## Looks
- Works in any terminal, with the same layout, keys and mouse; hyq only draws it better.
- One scale of colour, how hard something works (`heat`): the accent while calm, then fire. All else
  is the theme's own greys, and the accent for what is chosen. VeryVague is the default.
- Each kind of thing has one colour wherever it is, the same as in xiq's own panel: the processor the
  accent, up to fire; memory the second (`ink::memory`); what goes in and out, of the network and the
  disk, the third and a paler one of it (`ink::flows`). Two games are told apart by the same two
  (`ink::pair`), and one alone is grey.
- The two never mark what is chosen and never say how much. One that could be taken for heat becomes a
  grey, and so does one that is the accent said again, as where the user has fewer in use; both are
  where no desktop tells of them.
- The accent is the desktop's and changes at any time: every colour is taken from the theme as it is
  painted, and a change glides from what is seen, never jumps. A red accent must not look like heat.
- No solid background: the window may be see-through, over any picture. So lines fade by letting
  through, never by getting darker, and what is hidden is left out, not painted over.
- A curve is many strokes, one from where the last ended (`Sketch::stroke`): then hyq draws them as
  one line that goes from colour to colour, without a joint. What lies under a curve is light in
  columns of a pixel (`Sketch::column`). Both are cut by pixels, not by units: text can be any size.
- A height in a graph has one colour, so that nothing changes colour as it moves on.
- What marks something in a graph is a fine line in the graph's own colours: no dots, bars or beads.
- Two rows that change places glide, and the lower one makes way (`clear`): letters never cross. A
  text between two rows is also written in the cells of the nearest one, so no two may be nearest to
  the same.
- Nothing jumps or pops up: figures count to what they are, what is new comes up and what is gone
  goes out (`glide`). All figures go the same part of their way in a frame, so a sum stays one on the
  way. What is under the hand follows much quicker. Dots and cells have no in-between: there it is
  there at once.
- No boxes either: a hover is free `Words`, and the lines make way for them (`Sketch::leave`, `open`).
  What is chosen stands on a fine line with light on it (`Sketch::shelf`), and what is pointed at on
  a fainter one; dots, which have no light, fill the row. Keys are words, without caps.
- That a program has several processes its number says. The hook it opens by is a fine line that turns
  as it does, and is only there while one is at it; a line leads down along what is unfolded.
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
- Dependencies: std, `desk`, `qxtui`, `rustix`. Any other needs the user's yes.
- Comments say why, never what.
