# xic: rules for working in this repo

xic is a Wayland compositor written from scratch in Rust: scrolling tiling,
xiq as its shell, built light and with as little foreign code as possible.
The plan, structure and milestones are in `PLAN.md`. Read it before starting work.
These rules are not suggestions. Changing one is a decision: record it (xidian,
project `fedup`) and update this file in the same change.

## Dependencies

- **Allowed crates: `libc`, `ash`, and crates we write ourselves** (workspace
  members or path crates inside this repo). Nothing else, including
  dev-dependencies. Adding a crate needs a recorded decision first.
- **No copied code.** xic is private and unlicensed. Read niri, wlroots, sway
  etc. to learn *behaviour*; write our own code. Never paste from them.
- No `-sys` crates, no C build steps, no `pkg-config`, nothing linked at build time.
  The GPU driver is loaded at runtime: we `dlopen` `libvulkan.so.1` ourselves
  (via `libc`) and hand it to `ash` with `default-features = false`, so ash
  brings no dependencies of its own (`cargo tree` must show only ash + libc
  + our crates).
- **One other library is loaded at runtime: `libgbm.so.1`**, `dlopen`ed the
  same way, and only to allocate buffers: those a display scans out
  (`GBM_BO_USE_SCANOUT | GBM_BO_USE_RENDERING`), imported into Vulkan with an
  explicit modifier: the TTY backend's scanout images and nested xic's
  buffers a host may scan out. On NVIDIA, images Vulkan makes and exports
  flicker as garbage when scanned out, and only the driver's allocator can
  make them right (xidian: "xic loads libgbm at runtime, only to allocate
  buffers the display scans out"). The screen-share portal, a process that
  draws nothing, also allocates with it the pictures it hands to viewers,
  rather than load the Vulkan driver for that. Nothing else goes through it.
- Write it ourselves: XML parsing, the wire protocol, D-Bus, PipeWire's
  protocol (`pipewire/`, never `libpipewire`), udev (netlink),
  evdev, touchpad handling, keymaps, logging. If std has it, use std.
- The protocol XML in `protocols/` is the spec we implement, not a dependency.
  It's vendored as-is with its license headers intact. Add a protocol by copying
  its XML from `/usr/share/wayland-protocols` and noting it in `protocols/README.md`.

## Size and shape

- **No `.rs` file over 500 lines**, tests included. When a file nears the limit,
  split it by responsibility, not alphabetically. Tests that push a file over the
  limit move to a sibling `tests.rs` (`#[cfg(test)] mod tests;`). Generated code
  lives in `OUT_DIR` and doesn't count.
- No function over ~60 lines. A long `match` that only routes to handlers is the
  one exception.
- One responsibility per file; the folder name says what it is. Every `mod.rs`
  starts with a `//!` doc comment saying what the module owns and what it doesn't.
- **Pure core, thin edge.** Layout, surface state, focus, keybinding resolution,
  touchpad gestures, keymap parsing and animation are pure: state in, state out,
  no syscalls, no clock (time is passed in). Syscalls, sockets, ioctls, mmap and
  Vulkan live only in `wire/conn`, `backend/`, `render/vulkan/` and `input/evdev`.

## Adding features

Features plug into the fixed extension points in PLAN.md → Extensibility
(globals table, surface roles, `Action`, internal events, scene elements,
pipeline passes). A new protocol touches its XML, one `handlers/` file, one
globals-table line, and its integration test, and nothing in the core. If a
feature seems to need a core change, that's a design question: raise it
before writing code. Static dispatch only: no trait objects, no runtime
plugins, no scripting. Features are switched by `const` bools in
`config.rs`; no cargo features.

## Testing

- **Tests share nothing across runs:** temporary files go in a
  `scratch::Scratch` directory (`src/scratch.rs`), which no other test or run
  is given and which goes with the test.
  Nor do tests of one process: a descriptor left open to `exec`, as `dup2`
  leaves one, reaches the programs other tests start (`dup3` with
  `O_CLOEXEC`). Such a program holds a copy of every descriptor until its
  `exec`, so a test of a hang-up shuts the socket down rather than drop it.
  A process-wide switch a test turns on is each thread's own in test builds
  (`latency.rs`).
- **Everything is tested.** Every module with logic has unit tests. Every
  protocol handler has an integration test that drives it with the test client
  (`tests/`, headless backend, real sockets, no GPU, no screen).
- **A bug fix starts with a failing test** that reproduces it, then the fix.
  If it's hard to reproduce, capture it with `XIC_RECORD` and turn the
  replay into the test.
- Core logic returns effects as data instead of performing I/O; test
  behaviour as input → effects. Use the scenario DSL, snapshots
  (`XIC_BLESS=1` to approve) and the invariant checker. Don't hand-roll
  setup. The six patterns in PLAN.md → Development patterns are locked:
  don't introduce other patterns or reintroduce the rejected ones without a
  superseding decision.
- **A new feature lands with its tests in the same change.** No "tests later".
- Each admission check or guard gets two named tests written before the code:
  one input it must accept and one it must reject.
- **Fast and bounded:** the whole default suite runs in under ~5 s. No `sleep`
  in tests: time is a parameter (fake clock). Every blocking wait in a test has
  a hard limit of ≤2 s, and when it hits that limit the test fails instead of
  hanging. When something gets slow, measure it and isolate it; never raise a timeout.
- Hardware-only tests (DRM, Vulkan, real input devices) sit behind the `hw`
  feature (`cargo test --features hw`), never `#[ignore]`, so they stay
  runnable by name. Each hardware path keeps a fake used by the default suite.
- Malformed client input is tested: random and truncated bytes into the codec
  must produce a protocol error, never a panic.

## Safety and errors

- `#![deny(unsafe_code)]` at the crate root. Only the edge modules listed above
  `#[allow(unsafe_code)]`, and every `unsafe` block has a `// SAFETY:` comment.
- **A client can never crash xic.** Bad client input means a protocol error to
  that client and a disconnect. No `unwrap`/`expect`/indexing panics on
  anything a client controls. `unwrap` is fine in tests and at startup only.
- Nor may one client use up what all share: whatever it can make xic hold is
  capped per client (shm pools, dmabuf planes, imports made ahead, timelines, unsent bytes and
  descriptors, and its share of the renderer's textures: `Limits` in
  `render/vulkan/cache.rs`; X11 programs are all one client,
  `xwayland-satellite`, known by its process, which gets a larger share:
  `Server::proxy`), pastes are not asked of a source that is behind, and xic
  raises its own descriptor limit (`backend/limits.rs`; programs it starts get
  the old one before they run anything: a detached one from its shell, which
  costs no fork, one xic watches between fork and exec). A new thing a client can pile up gets its cap and a test in
  `tests/greed.rs`. `tests/fuzz.rs` sends seeded nonsense on every run;
  `XIC_FUZZ_SESSIONS=3000` for a long one, `XIC_FUZZ_SEED` to repeat one.
- No `println!`. Log through `log.rs` (level from `XIC_LOG`). While xic runs,
  lines go into a 1 MiB queue its log thread writes out, never from the
  loop: a full queue drops lines and the thread says how many. `main` stops
  the thread last, and a panic writes what is queued first; nothing that
  runs between fork and exec may log.
- Every program is started through `backend/child.rs` (`Child::spawn`), which
  lets nothing of ours but standard input, output and error reach it, whatever
  a driver left open. A descriptor a program is meant to get is let through in
  its own `pre_exec`.

## Performance

- **Priorities, in order; when they trade, the earlier wins:**
  1. *Frame accuracy:* every app frame shown on time, at the rate it was made
     for, with no drops, duplicates or uneven gaps, and apps told the truth
     about the refresh rate and when their frames were shown. Pacing is
     measured and guarded by tests.
  2. *Speed:* CPU and GPU cost per frame, and latency.
  3. *Memory:* xic's own only (keeping a buffer rather than allocating on the
     hot path, for one).
- **Idle means idle:** no timers, no polling, no redraws when nothing changes.
  Headless tests check it by counting loop wakeups.
- **No allocation on the hot path:** decoding/sending messages, input events
  and building a frame reuse buffers allocated up front. Tests enforce it with
  a counting `#[global_allocator]` (ours, in `tests/`): steady-state message
  dispatch and frame building must allocate zero times.
- **A dmabuf is imported when its buffer is made, not when it is drawn**, and
  the import belongs to the buffer. A commit attaching one not yet imported is
  held like one whose fence is unsignalled (`wl_surface/synced.rs`), so the
  picture before stays. NVIDIA's driver serves one call of a process at a
  time, so a submit waits for an import or a free under way: a turn's orders,
  frees of textures included, go to the thread after its last monitor's
  picture (`Importer::send`), never before. A new call that makes or frees GPU
  memory while clients run goes there too. A dmabuf's descriptor counts
  against its client until it is closed (`surface/dmabuf.rs`'s `Descriptor`),
  by whichever thread.
- **No copies we don't need:** dmabufs are imported, never copied; shm
  contents go straight to the GPU texture with no CPU-side copy kept around.
- **Redraw only damage**, and skip compositing entirely when one fullscreen
  client can be scanned out directly.
  Composing shades no more than it must: with Vulkan each damaged area starts
  at the topmost element that hides it (`render/vulkan/instances.rs`), so a
  composed fullscreen game is one pass over the screen, not three.
- **Measure our own memory, not RSS.** What counts is xic's own: its code and
  heap (private memory with the CPU renderer) plus the GPU memory it
  allocates (host-visible memory and buffers). The GPU driver's heap,
  anonymous and device mappings and libraries are measured and reported, but
  not budgeted. Targets: **< 20 MiB of our own plus buffers** with a few
  windows open, 0% CPU idle, **≤ 0.5 ms CPU per composed frame**. Report
  measured numbers, never estimates.
- Single-threaded, with four exceptions: on NVIDIA one waiter thread blocks on
  the in-flight frame's fence and wakes the loop through an `eventfd`; one
  thread of the renderer imports clients' dmabufs and frees textures
  (`render/vulkan/ahead.rs`), since NVIDIA's driver keeps whoever asks for
  either waiting, up to 32 ms while another program starts on the GPU;
  one thread writes the log (`backend/log_writer.rs`), since a write to the
  session's log file can block for hundreds of milliseconds on a busy ext4
  journal; and one, alive for a single read or write, takes the note of the
  open windows
  from the disk (and the desktop entries with it) or puts it there
  (`backend/state_file.rs`), whose sync took up to 1.3 s there. Any other
  thread needs a recorded decision and a measurement showing why.
- The loop runs at nice -11 once started (`backend/priority.rs`, the waiter
  thread too), with reset-on-fork so that programs and the driver's threads
  stay at 0. **Never realtime:** with `SCHED_RR` xic hung at exit inside
  NVIDIA's driver on crowded CPUs (xidian). Without the right to
  (`CAP_SYS_NICE` or `RLIMIT_NICE`) it logs so and runs as before;
  `XIC_PRIORITY=off` keeps one run at its own. ananicy needs no rule: it
  changes nothing of a program it has none for.
- **A mouse report is the hottest path** (a thousand a second and more): after
  one, or time passing, `arrange` leaves out windows, surfaces and an unmoved
  pointer that are where they were (`event_loop/arrange.rs`, `Rest`). What
  changes them another way than through an input calls `arrange`, not
  `arrange_again`, and a source that does says `inputs_only: false`. It goes
  round at most 100 times, and leaves the rest to the next turn, which is due
  at once. The layout
  changes only through `Desktop::apply`, which counts. Nor does a client's
  commit move a window: where the windows are is looked up again only after an
  action or news, and otherwise only the surfaces of clients that sent
  requests are told their monitor (`Resources::asked`). Debug builds check
  each time that nothing had moved. Only devices the poll names are read.
  What the loop waits for stays with the kernel between waits
  (`backend/poll/kept.rs`, `epoll`): fences (`watch_fleeting`) are asked about
  each time, the rest once a second and after a source that says `closes: true`
  had its turn or a client left. What closes a waited-for descriptor in any
  other place calls `rest.closed()`, or the loop may miss the next file of that
  number. Debug builds check that too. That wait ends on the nanosecond
  (`epoll_pwait2`), not `poll()`'s next whole millisecond: a FIFO game's every
  frame can be a commit held for a time, and one let go late delays the next.
  `sudo scripts/profile-game.sh` profiles the running xic during a game.
- **Never go over a client's object ids.** `resources.after` and `iter` give
  only the objects that stand for something. A native game under Wine on NVIDIA
  makes some 300 `wl_registry` a second while it is not in front and destroys
  none, so registries do not count towards `MAX_OBJECTS`, which would end it
  within minutes, and of very many only the first and last hear of a monitor.
- Effects (opacity, blur, animation) must cost nothing when off, and nothing
  on frames where they don't change anything.

## Checks before every commit

`scripts/check.sh` must pass: `cargo fmt --check`, `cargo clippy -- -D warnings`,
the 500-line limit, the dependency allowlist, and `cargo test`. Quote its
output when reporting work. Don't summarize it from memory.

A task that touches `backend/nested`, `render` or `input` also runs
`scripts/e2e.sh` before hand-off and quotes its output. It runs xic nested in
a headless KWin with real terminals and is not part of `check.sh`.

## Commits

One per finished step, with a message saying what it does, and
`scripts/check.sh` passing first. Nothing commits by itself: what is not
committed is on this machine only, and `fedup sync` builds it all the same. On
the author's laptop a sync also pushes `main`, so unfinished work goes on a
branch. Commits up to 2026-12-26 are from when xic and xiq were part of the
fedup repo; "fedup sync" ones were its backups. Build output, recordings
(`*.xicrec`) and profiling files are git-ignored; a recording that becomes a
regression test is copied into `tests/` on purpose (`git add -f`).

## Monitors

Where a backend puts a monitor is its place at the scale it gives it. A chosen
scale changes logical sizes, so the monitors right of and below one follow its
edge (`desktop/monitors/spread.rs`): a gap there would be one the pointer
cannot cross. A monitor's scale is its own if one was chosen (`xic set scale
<connector> N`, or `wlr-output-management` asking for another than it has),
else the one `xic set scale N` chose, else `config::SCALES`'. Both go by the
monitor's identity, so they follow it to another port; a connector only tells
alike monitors apart. Choices are remembered while xic runs; what is to last goes into
`config.rs`.

A monitor the config does not know (a stranger) stands in for a missing one of
the config's and has its workspaces (`Layout::stand_in`); only
with none does the primary take them in. It goes by which are missing, not by
who has the workspaces now, so moving one by hand sends no other away.

With `free-workspaces` a workspace that is not open has the focused monitor for
its home after every action (`layout::free`), so nothing else in the layout knows
of the setting. The desktop's own rules of who has which workspace
(`follow_screens`) rest meanwhile, and the shell is told no output for a free one:
bars show what is on theirs. The setting comes from the shell after the session
began, so `Action::StartFree` has the monitors begin with the first workspaces
only while nothing was opened and nothing is coming back.

The setting `modes` gives a display a size and rate. The desktop only holds the
wishes and what each display offers (`desktop/monitors/modes.rs`, told by
`Input::Modes` before the plug, so that a recording has it); each turn the tty
asks for them (`EventLoop::follow_modes`) and the DRM side plans anew
(`drm/output/plugged.rs`). A display in another mode stays plugged, under its
number and with its windows, and the kernel is asked whether it would take the
mode before anything is let go. One it refuses is remembered
(`Wanted::refused`) and the display goes back to its usual mode by itself
(`drm/hopeless.rs`). A place is meant for a size (`Monitor::meant`): the
monitors beside one follow its edge from there. `modes` is one of three settings
the shell may change while the session is locked: xiq only tries a mode and puts
the one before back unless it is confirmed, which has to work behind the lock
too, and saved ones hold before the unlock. The others are `keyboard-layouts`
and `caps-lock`: the password is typed on that keyboard.

A monitor is shown again with nothing new only while a surface its own refresh
would answer waits for it (`EventLoop::wants_frames`), and what a fullscreen
window hides waits for nothing: the top layer at once, the background and
bottom layers once the window rests over the whole monitor
(`render::scene::cover`). Each such picture takes a refresh the window's next
frame then misses.
A window only the pinned preview or a share of it shows is on no monitor's
beat: a timer tells it to draw and has what it drew shown or captured
(`server/pinned.rs`), armed only while it waits to or has.

A tty monitor takes one picture a refresh, so one made before every client the
refresh told to draw has committed leaves the late ones at half the rate. The
picture waits for them (`event_loop/told.rs`), at most until what is kept to
make it in is left, counted from the flip's own time (`Event::Flipped`) however
late it is heard of; never under a fullscreen window, nor while a screenshot is
picked, and nested not at all. Kept (`told/drawing.rs`) is 2 ms to flip in and
what the pictures before took on the CPU and the GPU, at most a third of the
refresh or 4 ms, which it is until enough were drawn; more only once pictures
made in time are shown late. `tests/flip_pacing.rs` plays such a display.
Clients are told at the refresh, not later: that would show newer input at
60 Hz, but cost a frame each time one takes longer than it did before (xidian).

A game scanned out that draws faster than the display has its picture made
late instead (`event_loop/told/newest.rs`), of its newest frame: 2 ms before the
refresh, more once refreshes are missed, and not at all past half of one.
Only for one with a fifth more frames than refreshes: a slower game's go out
as ever, and one hardly faster has none to spare, so that with its newest
shown a refresh would now and then find no new one (13 of 3000 at 170 frames a
second on 165 Hz, none now). Never for one that tears. What it draws in is
followed, not its window: Wine's games draw in a subsurface.
`tests/newest_frame.rs` plays it.

## Commits that wait

A commit waits for its buffers, its `fifo-v1` barrier or its time, and only
what comes after it on the same surface waits with it (`server/queue.rs`); the
client is read on. It is set aside whole, with what the synchronized
subsurfaces below it had committed by then (`surface/aside.rs`), and what its
window had asked for and acknowledged; it takes effect by changing places with
what was asked since, through the steps any commit takes. So a handler sees the
state before the commits that wait. Where that would give another answer (a
role that needs an empty surface, `set_desync`, a layer surface's state) it
asks `cx.settled`, `tree_settled` or `tree_drawn` first, before it does
anything, and the client is not read until that is so: a new request that
reads or changes what a commit does has to ask too. What a surface was used as
takes its waiting commits along when it goes (`forget_commits`).
`tests/waiting_order.rs` plays random requests with commits that wait and
without, and both have to end the same: add new per-commit state to it. 16 of
one surface wait or 256 of a client, then it is read no further.

## Displays coming and going

nvidia-drm only marks a connector as changed, and since Linux 6.12 nothing but
the master's probe looks at it again, so a read without one is stale. A probe
takes a tenth of a second and more, so the loop never makes one: a thread that
lives for one round of them does (`drm/probe.rs`), and what it found is read
when it says it is done. One is made after a device message, as xic starts and
when the display is ours again (`drm/looks.rs` says when).

A monitor with no input may drop its connection for a moment every few seconds
and show nothing until its mode is set anew. So a probe follows the first
message at once and another the last: one that sees the gap lets the display
go, and the next finds it and sets it anew. Each such mode set may black the
other screens out, so after `SETS` of one display since its messages began its
screen is held, and probes are made `APART`, until they have been `QUIET`.
Only a display a probe saw gone or new is ever set anew. A probe asks one
connector after another, and only a detect begun in the gap sees it, so each
burst of messages begins with the next shown one. A display we have dark keeps
its screen whatever is found, and is probed a moment after it is lit.

A display given up is let back if the kernel takes its mode set in a test, at a
message, and a few times after it or after the giving up, at most `AGAIN`
times until a flip of it is done or it is seen unplugged. A look that says
something new is a line at info, every probe one with how long it took. A monitor that sends no hotplug
interrupt as it is switched on sends no message, and nothing is looked at.

A monitor's `wl_output` is the one global that goes away, and a client may bind
it before it hears of that: a name ever given (`Outputs::announced`) binds to
an object that says nothing, and what is asked of it finds no monitor.

## Displays switched off

The shell switches displays off with nobody there (`zwlr_output_power_v1`,
`server/power.rs`), and xic lights them all at whatever the user does: never
leave that to the shell, which may be gone. A dark display is given no picture;
the tty lets its whole way go once nothing is under way (`drm/output/power.rs`)
and the next picture sets the mode. It counts as covered for a lock, but only
once it is off (`Event::Dark`): one the kernel keeps lit has to show the cover.

## X11

xic holds the X display itself (`backend/x_display.rs`): the lock file and both
listening sockets, handed to `xwayland-satellite` with `-listenfd`. Don't give
that back to the satellite: its Xwayland runs with `-displayfd`, which makes no
lock file, so another server could take the number before or between starts.
Holding them keeps `DISPLAY` the same across restarts and starts that fail
(tried again with the same growing waits, and the display let go only when xic
gives up, at once for a satellite that is not installed), and a client that connects meanwhile waits for the next Xwayland. A satellite handed sockets logs
to the system log (`journalctl`, as `xwayland-satell`), not to standard error,
and ends whenever Xwayland does: with status 0, or by a panic (101) where it
notices first that a connection broke.

## Input from devices

What a device says carries the device's own time: `Event::At` comes before
what it dates (a `Motion` has its own), and `Shared::stamp` gives clients that
time, never ahead of now nor before one told already. A touchpad's scroll is
the fingers' (`axis_source`) and ends with `Event::AxisStop` as they lift, told
for both axes in one frame: Chromium starts its fling at the first stop and
ends it at a second. A device whose queue ran over (`SYN_DROPPED`) is asked
what it holds down (`Evdev::held`), and only the difference is played
(`Inputs::recover`): a key let go meanwhile would stay down for good.

## Keymaps

xic has no xkb compiler. The usual layouts' keymap is embedded
(`keymaps/us-se.xkb`); what else is chosen (`input/layouts.rs`) the system's
`xkbcli` compiles, as a child writing into a memfd that cannot grow
(`backend/xkbcli.rs`), and only `event_loop/keymap.rs` starts it, on hardware.
Of any keymap xic reads the modifier keys (`input/keymap/read.rs`): which symbol
a key has on each level in each layout, and from that what it does, by a fixed
table that is xkeyboard-config's `complete` compatibility map. Not the
`modifier_map` lines: with `caps:super` the left Super key is in none. Held
against libxkbcommon 1.13.3 in every layout and variant there is (600), alone
and in random runs, it said the same but for two kinds of key that are left:
one the map lists that has a letter on the level in use, which libxkbcommon has
set the modifier too (Latvian's `"`), and a level that Caps Lock changes (one
key of `fr(dvorak)`). A keymap without Shift, Control and Super in each layout
is refused, since nobody could undo it. What a held key set is undone as it was
set, whatever the keymap is by then. The desktop is not told of keymaps, which
no recording holds: it goes by the setting for Caps Lock and by
`keyboard::is_modifier` for the rest.

## Input latency

`scripts/measure-game.sh NAME` measures the live session during a game: its
frames' pacing, then the mouse's way through xic. A trace never says which
key was pressed: the log must not hold what the user types.

`XIC_DEBUG=latency` (`latency.rs`) traces each stage an input passes, on
`CLOCK_MONOTONIC`: the device read (`evdev`, with the kernel's times) or the
host's event (`host`, with its own stamp), the input, the write to clients
(`sent`), a client's commit, the picture composed, the GPU done (`gpu`) and
shown; `wake` lines say how long the loop slept and its longest turn since,
with that turn's time on a CPU and waiting for one, and `slow` names any
section of a turn of 2 ms or more. Lines gather for a turn and go out in one
write before the loop sleeps. Off, it costs a relaxed load per stage.
`xic-bench --latency` is a window answering each motion with a picture
(`backend/nested/responder.rs`); `scripts/latency.sh` runs it nested in a
headless KWin with faked motion (sparse and an 8 kHz flood; idle, SCHED_IDLE
load, and contended at xic's own nice), `scripts/latency-tty.sh` on the
machine with the user flicking the mouse, and `scripts/latency_report.py`
joins the three logs per stage, with each phase's turns of 20 ms or more
and what they were doing. The scripts keep their notes in
`$XDG_RUNTIME_DIR` (the window's and the sender's are written from their
own loops); `XIC_LATENCY_DISK=DIR` puts xic's log on a disk instead, beside
writers that keep its journal committing, which is how the log thread is
proven: before it, a write there held the loop for most of a second. ananicy renices shells and their children by name, so the scripts
note each process's nice and class rather than trust `nice`.

## X11 windows

A new toplevel of `xwayland-satellite`'s (`shared.proxy`, which a recording
keeps) is taken into the layout only after `config::X11_SETTLE`
(`desktop/settling.rs`): one gone by then, as Steam's startup windows are,
never moved the others. So every X11 window, games' and dialogs' too, opens
that much later: a window has a buffer from the moment it maps, and what is
drawn in it is not read, so only time tells a passing one. Native windows are
taken in at once. The keyboard does not wait (`settling.keyboard`): the
satellite needs a menu's window to have been focused to make the menu its popup.

## Fullscreen before the first picture

A toplevel not yet mapped that asks for fullscreen is told so, with the
monitor's size, in its configure (`expect_shape`), asked before or after the
first commit. For X11, `xwayland-satellite` 0.8.3 asks only for a window
exactly an output's size as it creates it, or on a `_NET_WM_STATE` client
message; the property a program sets before mapping it never reads.

## Window rules

`config/rules.rs`, matched in `rules.rs` as a window maps and once more for an
app id or title it lacked then; never per frame. The server keeps what
matched on the toplevel: opacity and hiding from shares are read there as a
picture is composed, the rest goes to the layout with the wish to be taken in
(`desktop/ruled.rs`). A capture composes with `compose(.., capture: true)`,
which puts black for hidden windows: a new path that shows a window to a
capture has to do the same. The screenshot picker's frozen pictures are
taken so too, so the user sees there what is saved, and a share meanwhile
nothing more. A closed window that fades out has no toplevel:
what it was to be shown as is kept with it (`server/remains.rs`). The library
starts with no rules, so tests say their own (`EventLoop::use_rules`);
`start_look` takes the config's by an input, which recordings hold.
Whether a window is a game is asked of `Server::is_game` (`server/game.rs`),
and nowhere worked out a second time.

Game mode is derived, never stored: `event_loop/game.rs` asks after every turn
for the fullscreen game with the focus, `game.rs` holds it over `GRACE`, and
the night light, the shell (`quiet`, from version 9) and the builds read that.
A display that shows a game is told so (`Tint::rides`): a commit of colours
alone there would be a flip of the old picture in the next one's way.
Builds are told by a lock on `$XDG_RUNTIME_DIR/xic-game`, which only the tty
backend takes (`hold_games_at`) and which goes with the process;
the cargo wrapper in the fedup repo reads it (`dotfiles/cargo/cargo`, with its
test in fedup's `tests/`): change neither the name nor the lock alone.

## Clips

xic's helpers (`config::HELPERS`: the portal, screenshots, clips, recordings)
are this same binary started through `/proc/self/exe`, so that an update under a
running session changes nothing for them. The kernel would list each as `exe`:
`backend/helper.rs` names them (`xic-grec` is the clips', `xic-rec` a
recording's), and whatever starts one goes through its `command`.

`xic clip` (`backend/clip/`) is a process of its own, started by
`event_loop/game/clip.rs` when a fullscreen game first has the focus with
`clips` on, on a `Trust::Portal` connection. It hears single bytes on its input
(`SAVE`, `PAUSE`, `RESUME`) and ends when that closes. One that ended by itself
is not tried again for that game. It asks for one capture at a time and encodes
from that one buffer (`render/vulkan/video/`, on the compute and encode queues,
never the game's), so nothing of it runs in the compositor but the capture. One
after the other these take 5 to 6 ms at 2560x1600, of the 8.3 that a picture of
120 a second has. The
`clip` crate is pure: the ring, the sound beside it, H.264's units and the MP4.
Its sound is heard on a thread of its own (`clip/hear.rs`, xidian), since
encoding holds the other for milliseconds and a turn missed is a gap. It is
one node of eight pairs (`backend/pipewire/ears.rs`), asynchronous and passive,
so that no program that plays waits for it; whose a stream is `clip/whose.rs`
says. What a turn's clock says of itself varies by milliseconds: `clip::sound`
follows it evened out, or samples are lost. A node's later news come without
its properties, which the change mask tells. A bare private `pipewire` gives
streams no ports, so the sound's own test (`--features hw`, `backend::clip::hear`)
plays two quiet tones on the session's server. NVIDIA's encoder
refuses rate control without an H.264 layer info chained, empty as it is.

`xic record` (`backend/clip/record.rs`) is the same program's other mode, for
anything: `desktop/recording.rs` has the user asked what (`desktop/picking/`:
`choice.rs` is the panel's tiles, pure, `choosing.rs` draws it; an area is then
drawn with the screenshot picker; the words are the shell's, from `choice` and
`label` events),
`event_loop/game/record.rs` starts and ends it. What its captures show is
xic's to say (`server/capture/view.rs`): a part of a monitor or a window
alone, whatever it asks for. It ends when its input closes. The file grows in
fragments as `NAME.recording`, locked while its recorder lives, and gets its
index and its `.mp4` name at the end; xlip renames one whose lock is free. A
thread writes it (`record/writer.rs`), as a write can block for most of a
second. A picture that stays is encoded again ten times a second
(`Encoder::again`): what seeks in or cuts the file starts at a picture.

`xic sound` (`backend/clip/alone.rs`) is both without pictures: `keep` runs for
as long as `sound-clips` is on (`event_loop/game/sound.rs`), `record` as `xic
record` does. It hears as clips do, each program on its track. The file
(`backend/clip/apart.rs`) has one more before those, of all together: other
players, and xlip where it wants all, take a file's first. The two are the same
bytes for as long as one program is heard (`clip::mp4::long`). The keeper
listens for days, so a program's memory is there only while something of it is
kept (`clip::sound`), and then its track may go to another (`Which::anew`). A
growing file lists silence too: a track without it would end early in what
plays a recording that was cut short. Its connection has no rights and says
nothing: that it closes is how xic knows it ended. The keeper finds the sound
server again by itself (`Hearing::over`), so xic starts it anew only when it is
asked for sound and does not answer.

## Opening windows again

The setting `reopen` is off as xic starts, and what the user chose comes with the
shell, too late to begin by. A note is only written while it is on, so one that is
there turns it on (`is_asked_for`), by an input, before anything is opened. A note
of another version is none: raise `text::FIRST`'s number if what a note means
changes.

`reopen/` is pure: the note's text, which programs start (`plan.rs`), when
(`starts.rs`) and whose place a window takes (`returning.rs`). The beginning
is one input holding the note (`Input::Reopen`), and who came for which start
another (`Input::Started`), so a recording replays without files or programs.
A started program is known by `XIC_REOPENED` in its environment, read from
`/proc` only while windows return and taken from all else xic starts. The note
holds no titles and no arguments: keep it so. The old one is not written over
until all are back. While they come, and for `reopen::TRIAL` at least, it is
named `reopen.trying`: a start that finds that name follows one that failed,
opens nothing and names it `reopen.kept`, for `xic reopen`. Nothing starts
before it has that name (`Phase::Marking`). An empty `XIC_REOPEN_FILE` is no
note at all: `leave_live_session` sets that, as a script's xic on a terminal
would open the user's own apps. Once the user has pressed something, a window
that may be their own takes no kept place (`Returning::meant`). What touches these
files goes through `on_the_disk`, one after the other, never on the loop but
at the very end.

## Drags

The grab (`desktop/grab/`, pure) asks the layout for one change per picture,
and while it drags a configure waits for the one before (`shared.paced`,
`Serials::outstanding`); so `follow_size` must not take a size drawn late for
the client resizing itself. A Mod drag's press and release never reach the
server; one an app starts (`xdg_toplevel.move`/`resize`) must let the release
through, or the server holds the button as down (the app, its pointer gone,
does not hear it). A lifted tile is a float the layout
marks `carried` (`layout/src/actions/carry.rs`), which also gives the drop hint.

## Screen capture

A capture is composed and drawn on its own (`event_loop/capture.rs`), never
read from what a monitor shows: shared memory gets damage only, a dmabuf the
whole picture, both before `ready`. One that is a client's buffer just as it is
(`scene::sole`, a fullscreen game's) into a dmabuf is not drawn but copied, on
the GPU's copy engine where it has one (`renderer/moved.rs`): drawing held up
each frame of the game it fell into for some 0.25 ms, though it takes 0.07 ms,
and recording made 15 of 2044 frames late that way, none of 2060 this way
(a stand-in for a game, xidian). The first of a session is made at once, a
later one when the monitor was shown a picture since and it differs from the
last, so never more of them than refreshes however fast they are asked for (an
animation composes differently at every moment); a pointer that moved with no
picture shown is captured once a refresh. The loop never waits for the
GPU for one: it is started only when the GPU is idle and nobody waits to hear
of it (drawing would take the waiter's wakeup, and a held nested commit would
never go out), ahead of the next frame, and told of on the turn its fence
signals. One is in flight at a time, in the renderer's one slot: a frame to be
composed meanwhile is made after it, a client's buffer is still scanned out.
`xic-bench --capture` against a nested xic's portal socket beside `--pace` measures
what capturing costs others' pacing. Started before `--pace`, its widest gap is
about 530 ms: `--pace` draws nothing for its last half second.
Screenshots (Print, Shift+Print) are xic's own. `desktop/picker.rs` is the pure
state machine, `desktop/picking.rs` what it means for the desktop, and
`event_loop/shot.rs` takes the pictures through the same one slot, ahead of what
programs ask for: at the press, since a menu may close once its client loses
the pointer. With Vulkan they stay images of the renderer's
(`renderer/kept.rs`, two reserved places in the shader's array: a monitor's
and the marked window's own), so showing one
uploads nothing, and only the part picked is read back
(`event_loop/shot/save.rs`); the CPU renderer keeps them in memory. All go when
the picker closes. A picture not wholly covered, as a window alone, is drawn on
an image cleared to nothing instead of on black. Encoding is never the loop's:
`xic shot` (`backend/shot/`, `png/`) gets the pixels as its input and a trusted
connection, saves the PNG and offers it over `ext-data-control-v1`
(`server/selection/control.rs`) until something else is copied. Never offer that
protocol on the public socket: whoever has it reads all that is copied.
What to share the user is asked by xic, not by the portal, which is told of no
windows, only of what was picked (`xic_picker_v1`, `server/capture/picked.rs`):
the recorder's panel, opened for another purpose (`desktop/picking/purpose.rs`,
`desktop/sharing.rs`) and with nothing marked, so that a stray Enter shares
nothing. What a client is given then is a source of its own (`Captured`): a
window's pictures are composed alone, in its own size, which is told anew only
once nothing drags it (`event_loop/capture/share.rs`). Hidden behind the lock
nothing of it is captured. Every way the panel can close has to answer whoever
asked (`Desktop::close_picker`), or that program waits for good.
Our portal's streams have three buffers: with two, a viewer that keeps pictures for 20 to 45 ms got 44 to 20 of 60 a second, and a
fourth added nothing.
The portals get `Trust::Portal` clients through a socket made for them
(`backend/portal.rs`): ours for screen sharing and apps' screenshots, those with
slurp and grim (`config::SCREENCAST`, `xic portal`, `backend/screencast/`), and
`xdg-desktop-portal-wlr` (`config::PORTAL`), the way back that
`xic-portals.conf` asks for nothing. Ours draws into any buffer no viewer holds, whatever order
they come back in: the packaged one tries only the next in line, which halved
Discord's frame rate, and crashes when stopped with none free. A nested xic
starts ours with `XIC_PORTAL=own`. That socket takes only the programs xic
started for it and what those start (`event_loop/portal.rs`, by the process
the kernel names); nested, anyone, as `scripts/e2e.py` reads the clipboard
there. And ours answers only whoever has the desktop portal's name on the bus,
which asks the user first (`screencast/desk.rs`): any program can call it
there. Neither stops one that poses as that portal, only one that goes
around it. PipeWire's records are shared memory whose
layout belongs to its version: one of another version ends the share. A second frame made
while one waits takes its place with nothing said of the first, against the
protocol: the packaged portal does it, and either an error or `failed` ends its share.
A `gst-launch` consumer that shows one frame and stops is not xic's: the packaged portal
queued its paused stream's first buffer with timestamp 0, which `pipewiresrc`
takes as the stream's start.

## Copies

`xic copies` (`backend/copies/`) is a helper the session starts
(`config::COPIES`), on a connection of its own that is offered
`ext-data-control-v1`. Never offer that on the public socket: whoever has it
reads all that is copied. `backend/board.rs` is what it shares with the
screenshots' offer. What it keeps (`copies/store.rs`, pure) is asked for over
`xic-<display>-copies.sock`, in the words of `copies/asker.rs`; `desk::copies`
is the other end of them, so change both at once. Whoever asks is known by the
file it runs, as the kernel says: `copies` or `shots` in xic's own folder, or one
that `XIC_COPIES` names (paths with colons between), to try a build before it is
installed.

What is kept follows the user's settings (`copying.rs`, pure). The keeper hears
them over `xic-copies-v1`, and also of a clipboard that is empty because its
program is gone: that alone it fills again. What is copied in a program of
`copies-except` is offered to the tools with `SECRET_KIND` beside it
(`server/selection/control.rs`), so the keeper leaves it out as it does a
password, and the apps that paste see nothing of it.

Mod+C is not a mere program: `Desktop::toggle_copies` finds its window by the
app id (`config::COPIES_APP`), which `xiq terminal --app-id` has the terminal
give it.

## What the shell is told

`xic_shell_v1` sends what changed since it last did (`server/ipc.rs`). A
floating window's place (from version 8) is where it rests on its output in
logical pixels, sent alone while it is dragged, so at most once a picture as
the grab moves it. xiq redraws for none of those: its dock and bar look at the
place as they step, and a window whose place it was never told counts as
covering them.

## What a key does

`Desktop::bind` (`desktop/binds.rs`) is the one place that says it, in this
order: the ways out (`bindings::fixed`), the user's changes (`input/binds.rs`),
the keys with a setting of their own, and `bindings::press`, which is xic as it
comes. Never ask `press` alone what a key does: only tests may. A new command a
key can have gets a name in `bindings/named.rs`, which a test asks for; a name
is saved by the user, so it is never changed or given to something else. Whether
a setting can have a key is asked as it is set (`Desktop::in_use`), of the binds
as they are then: xiq sends its saved settings by name, `binds` before the
others, and that has to stay so.

A command says for itself whether it takes the pointer from a game
(`frees_pointer`), whatever key it is on.

## Control socket

`xic dump`, `xic windows`, `xic frames`, `xic set` and `xic reopen` talk to
`$XDG_RUNTIME_DIR/xic-<wayland name>.sock` (owner only; `XIC_SOCKET` names it
for what xic starts). It offers the dump, the windows' names and matched rules
with the monitor and process of each, by which the terminal programs find the accent of
the monitor they are on (`desk/src/home.rs`; `ring-colours` has one for each, and
`accents` two more that go with it, which xic only hands on), the number the
shell calls each by (pulse hands it to xiq, which may go there: this socket may not), when the
frames of games were shown (`game/pace.rs`, which pulse asks for too),
live settings, `xic trace SECONDS frames|latency`, which has the running
xic write that trace to its log and ends by itself (`event_loop/traced.rs`;
60 s at most), and `xic reopen [skip]`, which starts only what xic itself
noted and is refused while locked. It must never offer more: privileged things stay behind
the trust of the sockets xic makes for its own children.

While the session is locked, nothing asked of xic ends it but the emergency
exit (Ctrl+Alt+Backspace): the shell's quit request is refused. What else
still ends a locked xic: the host closing the nested window or going away,
and `SIGTERM`, `SIGINT` or `SIGHUP` (as `SIGKILL` would anyway). Those three
signals end xic in order, through the loop, so that its sockets and lock
files go with it; the same one sent again kills at once, for a loop that is
stuck. One of the three that xic was started ignoring, as under `nohup`,
stays ignored.

## Build and dev loop

Each copy of the workspace (the main checkout, every git worktree) builds
apart, through `.cargo/config.toml`: finished programs in its own `xic/target/`
(git-ignored),
everything else under `~/.cache/xic/build/<hash of the workspace path>`. Don't
point two copies at one `CARGO_TARGET_DIR`: one would run the other's binary.
xiq builds the same way, under `~/.cache/xiq/build`, swept with xic's.
Each of those grows to tens of GB, so `check.sh` first runs
`scripts/sweep-builds.sh` (`--dry-run` lists): it deletes the directory of a
checkout that is gone (a git worktree, or the path a checkout's own run wrote
into it) and of nobody known once idle a day or when all take over 60 GB, never
another live checkout's. Of this checkout's own it trims what is past 10 GB
(incremental caches, then the dev build), and with under 30 GB free on the disk
the incremental caches whatever their size.
A copy that is no worktree is unknown until its first sweep, and over the cap
loses what it built if no cargo is building in it: the cost is a rebuild.

A script that starts an xic of its own calls `leave_live_session`
(`scripts/lib.sh`) first: a terminal of the live session has `XIC_SOCKET` set,
and `xic set`, `dump` or `trace` under it would reach the live xic
(`tests/session_vars_sh.rs`). xic itself hands its programs nothing of its own
login but to the ready script (`config::SESSION_VARIABLES`).

Keep the loop fast (details in PLAN.md → Development loop):
- Put code in the smallest crate it belongs to (`wire`, `layout`, `xic`) so a
  change recompiles one crate. Pure layout work runs `cargo test -p layout`.
- Try layout and animation changes with `xic --demo N` nested, not real apps.
- Debug a misbehaving app with `XIC_DEBUG=protocol` before guessing.
  It says that a key was pressed, never which (`wire/src/trace.rs`): the lock
  screen's password goes through it too. A recording (`XIC_RECORD`) does hold
  the keys, or it could not be replayed; only its owner can read it.
- Measure a game's frame pacing with `scripts/frames.sh` (nested) or
  `scripts/frames-tty.sh` (on a terminal): `XIC_DEBUG=frames` traces every
  commit, picture and refresh (`server/frame_trace.rs`) and
  `scripts/frames_report.py` reads that.
- A dev build gets the high priority Vulkan queue only after `scripts/prio.sh`
  (sudo; CAP_SYS_NICE on the release binary), again after every rebuild.
  Debugging or profiling it needs it off again: `sudo setcap -r <binary>`.
- Never test unfinished hardware code in your only session: hardware runs go
  through `scripts/tty-run.sh`, which always restores the TTY.
- If a build or test loop gets slower, measure where the time goes and fix it.
  Don't accept slowness.

## Booting and updating

xic and xiq are a repo of their own, with pulse, files, copies and shots, which are
installed with them; what makes them the author's desktop is in
another, fedup (`~/.config/fedup`): the login files named below, which hook
installs when, and the links to `session/`. A change to `scripts/`, `session/`
or `pam/` that moves or renames a file has to be made there too, after this one
is pushed; `tests/` in fedup says which paths it goes by.

The laptop boots into xic: tty1 logs in by itself, `~/.zprofile` runs
`scripts/xic-session.sh` (in the repo root) unless the boot lock picked niri
or Hyprland, and that starts the installed xic covered, with `xiq lock --boot`
as its locker (`XIC_LOCK_AT_START`). The cover is the login: never let that
session show anything before it is unlocked, nor tty1 end at a prompt: there
the getty's login program (fedup's `dotfiles/systemd/tty1-login.sh`, root's) takes the
keys that interrupt from the terminal before there is a shell, `~/.zshenv`
does again, and `~/.zprofile`
waits until a session may start rather than leave a shell. A Ctrl+C in the
moment before zsh opens the first of its files makes it skip them all, which
is why the shell's own files are not enough. niri starts instead if xic or
xiq is missing, whenever xic ends with an error or is killed, and after any end
within 10 s (a switch picked on the boot lock excepted); only a clean quit after
that ends the login. Logs are in `~/.local/state/xic/`.

Everybody else has a login screen: `install.sh` writes `session/xic.desktop`,
with the repo's path in it, to `/usr/share/wayland-sessions`, and that runs
`scripts/xic-session.sh --unlocked`: no cover, no lock, and no niri after a
failure. Without `--unlocked` the script stays the laptop's, locked: a login
that asks for no password must never get the other by leaving something out.
SDDM takes an entry's `Exec` apart at every space, whatever the quotes, and
hides one whose `TryExec` its own user cannot see, as in a home. cosmic-greeter
puts `DesktopNames` unquoted into a shell's command, where a `;` ends it before
anything starts: the entry has the one name, and the script says `xic:GNOME`.

`fedup sync` first brings this repo up to date (fast-forward only; what is here
and not pushed stays), then builds and installs all four into `~/.local/bin`
when the installed `--version` differs from `scripts/source-version.sh`, and gives xic
`CAP_SYS_NICE`. That script lists what each is built from, and `build.rs`
watches the same: a new input to the build goes into its list. Never try these
scripts or the session on the real home or login; `tests/session_sh.rs` and
`tests/going_back_sh.rs` run them with stand-ins.

`install.sh` in the repo root does all of an install at once, for whoever has
no fedup: the packages that are missing (Arch and what is made from it only),
all four programs, the links to `session/`, the login screen's entry and the PAM
file. A file added there for
fedup to put in place goes into it too (`tests/install_sh.rs`), and so does the
package of a program or library that xic or xiq newly uses, with a word on what
it is for in `README.md`.

The install first keeps the pair the running session runs, as `xic.before` and
`xiq.before`, both or neither; one never tried does not replace it. The bar is
asked through `/proc/PID/exe`, not looked up in the session's log, where xic's
and xiq's lines can mix; xic's binary has a capability and is not readable
there, so for it the log is used (its version is written before any program
that shares the log is started).
The terminal programs have no part in it: nobody is locked out by a bad one.
`scripts/xic-back.sh` puts them back, and syncs then leave both until the
sources of either change. xic and xiq are swapped one after the other under a
running session, so each must work with the other's last version.
`scripts/rehearse.sh` goes through all of it nested, with copies of the user's
settings: run it before a version that changes `xic_shell_v1`, the settings
files or these scripts is given to the user.

On the tty, a commit the kernel refuses is logged whole (display, flags,
request), and tried again as a mode set after darkening whatever is not
already set by us, 100 ms later and then 1 s later (`drm/flips.rs`); a display
refusing three in a row is left alone while another shows. A mode set darkens
every display not yet set by this run, ours included: what the console left may
clash with the way we give. What cannot be gone on from ends xic with a failure
status (`EventLoop::fail`).

VRR (`config::VRR`, on demand) is the CRTC's `VRR_ENABLED`, on while the
scene says a client's fullscreen window covers the monitor (`drm/vrr.rs`).
A flip that changes it may set the mode; a display whose driver refuses it
twice keeps its fixed rate until the terminal is back. The startup test of the
mode sets also tests them with it on and logs the answer. Presentation
feedback then names the fastest rate from `wp_presentation` 2, none before.

Tearing (`config::TEARING`, `drm/tearing.rs`): a fullscreen client scanned out
whose surface asks async has the flip to another of its buffers made with
`PAGE_FLIP_ASYNC`, only where nothing but the framebuffer changes; refused, it
waits for the refresh, and three refusals in a row end the asking. Such a
picture is told without `vsync`, at the time we hear of it, and gives commit
timing no refresh to aim at. A frame that also moves xic's own pointer on
its plane is vsynced, and a cursor-only commit under way holds the next flip to
a refresh: tearing really applies with the pointer hidden or locked, as games
have it.

## Notes

Decisions, findings and issues go in xidian (project `fedup`, about `[[xic]]`).
Facts about this code also go in this file or `PLAN.md`.
