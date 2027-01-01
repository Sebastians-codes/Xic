# xic plan

## What xic is

What it *does* for the user (workspaces, strip behaviour, binds, look) is
specified in `SPEC.md`.


A Wayland compositor for daily use and gaming:

- **Scrolling tiling** (niri-style) is the core and the reason xic exists.
  Floating windows lie above the strip.
- **xiq is the shell** (bar, wallpaper, lock, idle, greeter, settings). xic
  only provides the protocols xiq needs, plus its own xic ↔ xiq IPC.
- **Pure Rust, minimal crates** (`libc`, `ash`, plus our own). See `CLAUDE.md`.
- **One GPU, any vendor** (AMD, Intel, NVIDIA). No hybrid/Optimus setups, so
  no cross-GPU buffer copies, ever.
- **Vulkan** for rendering (no EGL, no GBM).
- **Games run nested in gamescope** (`gamescope -f -- %command%`). xic gives
  that client a fast path: direct scanout, explicit sync, pointer lock, tearing, VRR.
- **X11** through `xwayland-satellite` running as an ordinary client. xic
  contains no X11 code.
- **Private, no license.** We read other compositors (niri, wlroots, sway)
  to learn behaviour and never copy their code.

## The machine it's built on (measured 2026-12-01)

- eDP-2: 2560×1600 @ 165 Hz, VRR capable, scale 1. HDMI-A-1: 1920×1080 @ 60 Hz,
  scale 1. Both are on the NVIDIA card (MUX in dGPU mode).
- RTX 4070 Laptop, NVIDIA 620.73 (explicit sync OK), Vulkan 1.4. The AMD 780M
  also shows up in Vulkan: **pick the device that owns the DRM node we drive**
  (`VK_EXT_physical_device_drm`), never "the first one".
- niri names the NVIDIA card's render node (226:129) as its main device over
  `zwp_linux_dmabuf_v1` feedback; the AMD is 226:128. Both drivers offer
  `VK_KHR_global_priority`, and both refuse HIGH to an unprivileged process,
  so the queue runs at default priority until xic has the privilege (M7).
  `cargo run --bin xic-gpu` shows all this.
- Linux 7.3 (atomic async page flips are available).
- Session starts from a TTY (shell profile autostart); no display manager.
- Portals: gtk, gnome, kde, hyprland are installed. Screen sharing and
  apps' screenshots are xic's own (`xic portal`), on top of its screen-capture
  protocol, and the user's own screenshots are picked in xic itself; file
  pickers use the gtk portal. xic ships `xic-portals.conf`.

Layout works in logical coordinates from day one (scale 1 today), so
fractional scaling later is a renderer change, not a layout rewrite.

## Design principles: how xic beats niri / Hyprland / mango

The big costs in a desktop are clients redrawing, the compositor rebuilding
frames on the CPU, and using the 3D engine for what display hardware can do.
xic's answer, ranked by impact:

1. **Per-window frame rates.** Focused window: full refresh (165 Hz).
   Visible, unfocused: capped (config, e.g. 60; lower on battery).
   Off-screen: no frame callbacks + `suspended`. Apps stop over-drawing,
   which saves more than any compositor optimization.
2. **Plane-first compositing** (like Android's HWC): assigning surfaces to
   KMS planes is the main path; Vulkan composite is the fallback. The common
   case (one full-width column + xiq bar + cursor) needs zero 3D work.
3. **The cursor moving never builds a frame.** It's a cursor-plane update only.
4. **A retained scene and reused command buffers.** Scrolling and animation
   only change positions: update a small buffer and resubmit pre-recorded
   commands. Microseconds of CPU per animated frame.
5. **Zero-copy shm.** Import client shm memory directly as GPU-readable
   memory (`VK_EXT_external_memory_host`), with a copy fallback when not
   page-aligned. No texture duplicate for foot, xiq, etc.
6. **Data-oriented internals.** Client ids are dense (reuse rule), so each
   client's objects live in a `Vec` indexed by id, no hash maps; windows in
   contiguous arrays; no trait objects or allocation on the hot path.
7. **Page-flip driven, no timers.** The next frame is scheduled from the flip
   event and measured render time (late composite). No change means no
   commit, so the panel can self-refresh.

**To measure, not assume (M7):** scrolling by hardware panning (render
the strip into one wide framebuffer and move the plane's source rect).
Buffer-width limits and ~16 MB per screen width of memory decide whether it
beats principle 4.

## Frame scheduling (state of the art, researched 2026-12-01)

What KWin and Mutter learned the hard way, adopted from the start:
- **Never block the loop on KMS.** Atomic commits are always
  `NONBLOCK`; completion arrives as a page-flip event on the poll fd. (KWin's
  blocking commits were measured stalling its main thread up to 90 ms.)
- **Composite as late as possible from measured render time:** GPU
  timestamp queries give the real render time; schedule the composite that
  long (+ margin) before vblank, and re-anchor on each flip's actual timestamp.
- **Triple buffering only on demand:** double-buffered normally; switch
  to a third buffer only while frames are predicted to miss the deadline
  (KWin 6.1's approach). Permanent triple buffering costs a frame of latency.
- **Time frame callbacks for latency:** send a window's frame callback
  so its new buffer lands just before our composite (Mutter's frame-callback
  delaying), combined with the per-window rate caps above.
- **Support `fifo-v1` + `commit-timing-v1`** (staging, already in
  /usr/share/wayland-protocols): Vulkan FIFO presentation on Wayland and
  timed presents for games and video. KWin merged commit-timing in 2026; Mesa/SDL use them.

### Games' frame pacing, measured (2026-12-05)

`XIC_DEBUG=frames` makes xic trace each client commit (held, and on what;
taking effect), each picture (made, sent to the display or host, shown) and
what surfaces each picture holds (`server/frame_trace.rs`).
`scripts/frames_report.py` turns a trace into frame times, missed refreshes,
stalls and latency by stage; `scripts/frames.sh` runs vkcube and gamescope
nested (headless KWin at 60 Hz, xic composing 1280x800), each idle and with
every core busy at `chrt --idle` plus nice 19; `scripts/frames-tty.sh` does
the same on a terminal, direct scanout against composed.

All times are `CLOCK_MONOTONIC`, but `held`, `applied`, `composed` and
`frame` carry the loop turn's time (read once as the turn starts) while
`sent` reads the clock: effect to picture is 0 within a turn, and picture to
sent also counts the rest of that turn. A held timed commit's line names the
time asked for and the time planned, and a slow turn's its lateness, run-queue
wait and CPU time. `commit→shown` counts from the commit even behind one that
waits; traces from before 2026-12-24 counted from when xic read it, up to a
refresh later, so theirs read lower for FIFO games though nothing was faster
(vkcube's own side: 66.7 ms from asking to being told, before and since).

The trace costs something when on: 4-6 lines a frame, each a write, and three
reads of the thread's `schedstat` a turn; off, one load of a flag. A write to a
file on a busy disk can block the loop for hundreds of milliseconds, so
measure through a pipe (`XIC_E2E_PIPE=1`).

Nested baseline, quiet machine, 15 s per stretch:
- vkcube (FIFO, with fifo-v1 and commit timing): 60.0 frames a second shown,
  p50 = p99 = 16.67 ms, 0-1 missed refreshes, no stalls; the same with every
  core busy. From commit to shown p50 21-30 ms: the commit waits for its
  time (2-15 ms, by when vkcube sent it), takes effect and is composed in
  the same turn, xic's GPU work takes p50 0.5 ms and p99 2-3 ms, and the
  host shows it a refresh later (14 ms).
- gamescope (no FIFO): 60 fps, 0 missed, no stalls. Its frames wait in xic
  for the host's next refresh, p50 2-10 ms and p99 13-15 ms, before a
  picture takes them: from commit to shown p50 19-35 ms.
- On a busy machine (load average 50-78 from other runs) stalls of 80-430
  ms show up: commits held for their time 190-270 ms past it, once 426 ms
  before a picture went to the host, once 2 s in the host itself; and
  gamescope once stopped committing for 30 s (xidian issue spbrvzcj). Held
  stalls of this size were later traced to the loop blocked writing the trace
  itself to disk; at nice 0 against builds at -4 xic also waits tens of
  milliseconds for a processor.

## GPU strategy

The best compositor barely touches the 3D engine, leaving it for games. Use
the display engine (KMS planes) first, and shaders only when needed:

1. **Nothing changed → nothing drawn.**
2. **Fullscreen client → direct scanout** on the primary plane: no composite.
3. **Cursor → hardware cursor plane**, always (moves even if a frame is late).
4. **A single window that fits an overlay plane** (video, a game in a window)
   → overlay plane, when the hardware's constraints allow. Test with an
   atomic TEST_ONLY commit, and fall back to compositing when it's refused.
5. **Everything else → Vulkan composite of only the damaged regions.**

xic's Vulkan queue runs at high priority (`VK_EXT_global_priority`) so the
desktop stays smooth while a game saturates the GPU; the CPU does not wait on
the GPU (explicit sync fences, passed along), except for its own frame on
NVIDIA, whose driver stalls submissions that export one.

## CPU strategy

- Single-threaded: one loop, no locks, waiting with `epoll` (`backend/poll/kept.rs`). The exceptions are
  threads for what would block the loop, asleep otherwise: one waits for xic's
  frame on NVIDIA, one imports clients' dmabufs and frees textures (the
  driver), one writes the log (the disk).
- Wake only for work: a client message, an input event, a page flip, or an
  animation that is still moving. Never a timer that ticks "just in case".
- Per input event: decode, hit-test, forward. Microseconds, zero allocations.
- Per frame: rebuild only what changed, compute damage, record the draws.
  Budget **≤ 0.5 ms CPU per composed frame** (at 165 Hz an animation then
  costs ≤ 8% of one core, and only while it runs).
- **Off-screen windows are throttled.** Columns scrolled out of view get no
  frame callbacks and the xdg-shell `suspended` state, so the *apps* stop
  drawing too. This saves CPU and GPU system-wide; it's part of frame
  scheduling from M1, not an add-on.

## Effects (later, but designed in now)

Opacity, blur, rounded corners and animations are not needed early, but the
scene is built for them from M3 so adding them later isn't a rewrite:

- Every scene element carries position, scale, opacity, clip, corner radius
  and a blur flag. With effects off they're neutral values and cost nothing.
- Animations are springs on the passed-in clock. Frames are drawn only while
  something moves; settled means the loop sleeps again.
- Opacity is a shader multiply. Opaque regions from clients let us skip what's
  hidden behind them.
- Blur is reduced-resolution dual-Kawase, cached and only recomputed when what's
  behind the window changes; only for windows that ask (`ext-background-effect`)
  or are configured.
- Any effect on a window takes it off direct scanout and overlay planes, so
  fullscreen games never carry effect cost.

## Robustness and security

- **Privileged protocols are gated at bind time.** Screen capture,
  layer-shell, session-lock, data-control and the xic IPC are only offered to
  trusted clients: only the programs xic starts itself (`config.rs`), each on a
  socket made for it and named by `WAYLAND_SOCKET`. The public socket is never
  trusted, and trust is fixed when a client connects. Such a program also gets
  `WAYLAND_DISPLAY` naming the public socket, for what it launches. It must
  connect before it forks: libwayland closes and forgets its socket only then.
  The one exception is the portals, which start the programs that take
  screenshots: they get as `WAYLAND_DISPLAY` a
  listening socket of its own in an owner-only folder
  (`xic-<wayland name>-portal/`), whose clients see screen capture, the
  picker, the layer shell and data-control, no other privileged global. Only the portals
  and what they start are let in, told by the process that connects; in a
  nested xic, whoever of the same user finds the path. The registry filters globals per client from
  M1 on.
- **Layer surfaces** are drawn background, bottom, windows, top, overlay, with
  popups over all of them and a lock screen over everything. A fullscreen
  window lies over the top layer (as in niri), which then takes no input and
  gets no frames; the overlay stays above. The keyboard goes to the topmost
  top or overlay surface that keeps it to itself; others that take keys get it
  by a click, until a click elsewhere. Zones shrink the area windows tile in.
- **Lock screen fails closed.** If the locker dies, the screen stays locked
  and blank until a new locker takes over (session-lock spec). Tested.
  A locker still running after its connection is gone counts as dead.
  xic starts a new one itself, less and less often while it keeps dying, and
  `Mod+Ctrl+L` stays bound while locked to ask for one by hand; neither ever
  starts a second beside a locker that holds the lock. The
  locker is told `locked` only once a picture of the covered screen has been
  shown. Nested, only xic's own window is covered, not the host. A locked
  session is not ended on request (the shell's quit); the emergency exit, the
  nested window's host and `SIGTERM`, `SIGINT` or `SIGHUP` still end it.
- **Slow clients can't grow our memory.** Each client's outgoing buffer is
  capped; a client that hits the cap is disconnected.
- **Crashes on real hardware recover the TTY.** A panic hook and
  `scripts/tty-run.sh` restore the VT (text mode, keyboard) and drop DRM
  master; Ctrl+Alt+Backspace is a hard-coded emergency exit. niri stays
  installed as the fallback session.

## Configuration

All settings are Rust in `config.rs`: type-safe, no parser, change =
recompile (like xiq). Because restarting xic on hardware closes every app,
values are also adjustable live (`xic set <key> <value>`, not persisted) for
trying things out; the result is then written into `config.rs`. `xic set`
alone lists the settings, their values and what each takes
(`desktop/settings.rs`: the layout's sizes, view mode and spring, background
and focus ring, the debug overlay).

`xic dump` and `xic set` reach a running xic over its **control socket**,
`$XDG_RUNTIME_DIR/xic-<its wayland name>.sock`: mode 0600, only its own user
(`SO_PEERCRED`), one request per connection, and nothing but the dump, the
list of windows (`xic windows`), the frames of games (`xic frames`) and the settings: no privileged global, no other action. xic puts its path in
`XIC_SOCKET` for everything it starts; without it the tools take the socket of
the `WAYLAND_DISPLAY` they are on, else the only xic running.
Per-machine settings (monitors, workspace pins) are per-host sections in
`config.rs`, chosen by hostname at startup, so one binary serves every
machine. xiq's settings panel changes xic's live settings over `xic_shell_v1`
and keeps what was changed there (`$XDG_STATE_HOME/xiq/xic.json`), sending it
again each time it connects; xic itself reads no file.

## Development loop

**xic is developed nested, as a window inside niri.** niri stays the daily
session until the switching criteria under Milestones hold. Everything except
the hardware-only parts (KMS, planes, direct scanout, VRR, evdev, touchpad,
VT) is built and tested nested, and those come last (M7). Even after the
switch, nested stays the default development mode.

Fast iteration is a requirement, not a nicety:

- **Fast builds.** A workspace of small crates so most changes recompile one
  crate: `wire` (codegen + codec + connection; generated code recompiles only
  when a spec changes), `layout` (pure), and `xic` (the binary). Linked with
  `lld`; our code at opt-level 1, dependencies at 3 (as in xiq).
- **`xic --demo N`** fills the strip with N built-in coloured windows: no
  client apps needed to work on the layout, scrolling and animations. Inside
  niri, most Super binds never reach a window, so run
  `XIC_NESTED_MOD=alt cargo run -- --demo 5`: Alt is then Mod as well, and
  Ctrl stands in for the Alt of `Mod+Alt` binds. Ctrl+Alt+Backspace quits.
- **`scripts/dev.sh`** watches the source (inotify, through our `xic-watch`
  tool: no polling), rebuilds, restarts nested xic inside niri, and opens the
  standard set of test clients.
- **Debug overlay:** `Mod+Shift+O`, or `XIC_OVERLAY=1`: outlines around what
  a frame redrew and the last frame's CPU time in µs.
- **Frame cost:** `cargo run --release --bin xic-bench [W H]` composes and
  draws the demo scene and reports CPU time per frame against the budget.
- **The fast suite on every save** (< 5 s; `layout` alone in well under 1 s).
- **Record & replay:** `XIC_RECORD=a.xicrec cargo run -- --demo 5`, then
  `cargo run -- replay a.xicrec --dump [--until N]`. A recording kept as a
  regression test lives in `tests/recordings/` (git-ignored by name: add it
  with `git add -f`); `XIC_BLESS=1` approves a changed dump. A new `Input`
  variant needs its record in `src/record/format.rs`.
- **Protocol tracing:** `XIC_DEBUG=protocol` prints every message in and out
  (like `WAYLAND_DEBUG`), from M0. It's the main tool for "why does this app
  misbehave".
- **State dump:** `xic dump` prints the layout tree, focus and surfaces of a
  running xic as text.
- **Real-client smoke list** per milestone (foot, alacritty, Firefox, a GTK
  app, a Qt app, Discord, Steam, gamescope): `scripts/smoke.sh` launches
  them nested and reports which ones mapped.
- **Real-session check:** `scripts/e2e.sh` runs xic nested in a headless
  KWin, with each renderer: real input opens ghostty and foot through the
  binds, types, moves focus, closes one, and KWin's screenshots are checked.
  Not part of `check.sh`.
- **Gaming check:** `scripts/gamescope.sh` runs gamescope with an X11
  vkcube in xic, nested the same way: fullscreen, its picture, the pointer
  lock, every relative motion, a Mod bind freeing the pointer and closing it.
  gamescope (3.17) binds `wl_seat` only from version 8 and scrolls by
  `axis_value120` alone; its host side asks for no explicit sync and no
  shortcut inhibitor. Steam itself needs the user's account: not scripted.
- **Hardware runs** through `scripts/tty-run.sh`: switches to a free VT,
  runs xic with a log file, and always gives the VT back.

## Structure

```
xic/                     cargo workspace
  CLAUDE.md              rules (read first)
  PLAN.md                this file
  Cargo.toml             workspace + the xic binary crate
  protocols/             vendored spec XML + README.md
  scripts/               check.sh dev.sh smoke.sh e2e.sh rehearse.sh mem.sh
                         tty-run.sh
  pipewire/              crate: PipeWire's native protocol for a program with
                         one video stream, or one listening (pure), and for
                         setting what an output does to its sound
                         (outputs.rs, xiq's): pod/ (values), message.rs
                         (framing), event.rs, request.rs, parameter.rs
                         (formats and buffers), registry.rs and graph.rs
                         (who plays and what is linked), capture.rs, turn.rs
  clip/                  crate: clips and recordings (pure): ring.rs (the last
                         while, in memory), sound.rs, h264.rs, mp4.rs, mp4/long.rs
                         (a file that can be played while it grows)
  dbus/                  crate: D-Bus messages and login (pure): auth.rs,
                         message.rs, write.rs, read.rs, signature.rs
  wire/                  crate: the protocol on a socket (shareable with xiq)
    build.rs               runs build/: protocol XML -> Rust
    build/xml.rs           our minimal XML parser
    build/model.rs         the checked protocol model
    build/codegen.rs       interfaces -> Rust (both directions); emit.rs, idents.rs
    src/codec.rs           Args (read) / Out (write), the message format
    src/conn/              socket I/O, fd passing (SCM_RIGHTS), capped buffers
    src/desc.rs            type of the generated message signature tables
    src/ids.rs             id allocation and reuse
    src/trace.rs           XIC_DEBUG=protocol line format
  layout/                crate: THE CORE, scrolling tiling (pure, std only)
    src/lib.rs             what the crate exports
    src/model.rs           the Layout state and the questions the shell asks it
    src/config.rs          declared workspaces, sizes, view mode, spring
    src/monitor.rs         identity, hosting by derivation, plug and unplug
    src/workspace.rs       one declared workspace: its columns and focus
    src/column.rs          windows stacked in a column, width and pin
    src/strip.rs           column widths and positions on the strip
    src/view.rs            where each view rests and how it gets there
    src/anim.rs            critically damped spring on the passed-in clock
    src/actions/           the Action enum; focus, movement, sizing, windows,
                           workspaces
    src/arrange.rs         window rectangles in global coordinates
    src/effects.rs         what the shell must do, reported as changes
    src/invariants.rs      what holds after every action
    src/dump.rs            the `xic dump` text
    src/geom.rs  handle.rs  rng.rs   logical coordinates, generational
                           handles, a tiny PRNG
    src/tests/             LAYOUT-TESTS.md, snapshots, the randomized run
  src/                   the xic binary
    main.rs              args, backend, listening socket, run (thin)
    lib.rs               the modules, so integration tests can drive them
    log.rs  config.rs  wakeups.rs  args.rs
    event_loop/          the poll loop and its inputs; arrange.rs (server and
                         desktop), seat.rs (pointer, spawning), recording.rs
    handles.rs           generational handles
    server/              client.rs (dispatch), objects.rs, resources.rs (what
                         objects stand for), context.rs and configure.rs (what
                         handlers may do), windows.rs and wishes.rs (orders in,
                         wishes out), screens.rs and outputs.rs (wl_output,
                         keymap), places.rs (each surface's monitor),
                         input.rs (keys, pointer), paint.rs (clients'
                         surfaces and pixels), selection.rs, registry.rs
                         (globals, gating), error.rs, invariants.rs
    handlers/            one file per protocol interface: what each request does
    surface/             (pure) state.rs and commit.rs (pending/cached/current),
                         aside.rs (commits that wait), tree.rs (subsurfaces),
                         region.rs, shm.rs (pools, buffers)
    shell/               (pure) xdg surfaces: roles, configure/ack, positioner
    desktop/             (pure) the layout driven by backend events and clients'
                         windows (clients.rs), keys.rs (binds or clients),
                         Alt+Tab (switcher.rs: the order of use and the
                         choice; switching.rs: its keys, and the keyboard
                         held back from every client while it chooses;
                         switcher/cards.rs: where its cards are;
                         switching/shown.rs: when they show, and their
                         pictures, drawn small from the windows' own
                         buffers; hidden windows on them are `peeked` at:
                         frame callbacks, no configure; the shell is
                         told where the titles go and draws them, the
                         scene's `Plane::Titles`; switching/previews.rs: the
                         same pictures on a surface of the shell's own, where
                         it asked for them);
                         builds each monitor's scene; monitors.rs their
                         pixels, places, scales and logical sizes, settings.rs
                         the table behind `xic set` and the shell's settings.
                         The server, the pointer and where windows are said to
                         be use the coordinates of all monitors; only a scene
                         is in its monitor's own
    record/              XIC_RECORD writer, the file format, replay. Besides
                         the inputs it keeps the dmabuf offer and what the
                         system answered (server/answers.rs: descriptor
                         lengths, whether a buffer was ready), which a replay
                         gives back in place of its stand-ins' own
    input/               bindings.rs (evdev codes + xkb modifier bits), binds.rs (the user's),
                         layouts.rs (the layouts and Caps Lock chosen),
                         keymap.rs (the embedded keymap, and a compiled one's
                         modifier keys read), keyboard.rs, pointer.rs,
                         touchpad.rs evdev.rs
    night/               (pure) the night light: its hours, colours, settings
    session/             (pure) logind's calls and signals, and which of the
                         devices taken may be used (held.rs) and which calls
                         wait for a reply (asked.rs)
    devices/             (pure) graphics cards, connectors and input devices
                         from their sysfs attributes; udev's messages
    render/              scene.rs (pure), scale.rs, cpu.rs, overlay.rs,
                         vulkan/ (loader, select, instances: pure; the rest is the unsafe edge)
    backend/             headless.rs nested/ listener.rs (the socket) spawn.rs mapping/
                         (client memory, SIGBUS guard) shm.rs poll.rs peer.rs
                         clock.rs drm/ dbus/ (our bus connection, descriptors)
                         session/ (logind) udev/ (sysfs, udevd's socket)
                         tty/ (the backend on a virtual terminal)
    server/ipc.rs        what xic tells its shell (`xic_shell_v1`), and its dumps;
                         management.rs is `wlr-output-management`
    control.rs           (pure) what `xic dump` and `xic set` say and hear;
                         backend/control.rs is the socket and their side of
                         it, event_loop/control.rs its source
  tests/
    client/              a scripted test client on the generated code
    *.rs                 one integration file per protocol / feature
```

Dependencies only point downward: `handlers` uses `surface`, `layout`, `wire`.
`layout` and `surface` use nothing but std. Backends feed events in and
display frames, and they know nothing about protocols.

## Extensibility: features are compile-time modules

No runtime plugins (unstable ABI, unsafe, can crash or slow the compositor)
and no scripting (a runtime, allocation, against the dependency rules). A
feature is a module that plugs into a small set of **fixed extension
points**. All dispatch is static (enums and `match`, no trait objects on hot
paths), so a feature that isn't active costs nothing.

**Features are switched in `config.rs`, like every other setting** (e.g.
`pub const SCREEN_CAPTURE: bool = true;`), not with cargo features. One
mechanism: recompile. Registration checks the const, and a `false` feature is
removed from the release binary by the optimizer. Disabled features still
compile and are type-checked, and tests run with everything on, so no
untested "feature off" combinations rot.

The extension points, fixed from M1 on:

1. **Globals table** (`server/registry.rs`): one entry per protocol:
   interface, version, trust gate, bind fn. The generated `Iface` enum's
   `match` routes requests to `handlers/<protocol>.rs`.
2. **Surface roles** (`surface/`): one `Role` enum (toplevel, popup,
   subsurface, layer, lock, cursor, …). Each role module implements the
   commit/map/unmap hooks.
3. **Actions** (`actions.rs`): one `Action` enum for every user command.
   Keybinds, IPC, `xic set` and xiq all go through it, so a new command
   is a new variant, available everywhere at once.
4. **Internal events** (`events.rs`): a fixed, typed list (window
   opened/closed, focus changed, output changed, workspace changed, …)
   delivered by direct calls to the modules that care (IPC, idle, …).
5. **Scene elements** (`render/scene.rs`): one element enum with effect
   parameters, so the renderer and plane assignment handle new kinds generically.
6. **Output pipeline stages:** plane assignment → composite passes (effects
   are passes) → present. A new effect is a pass, not a renderer change.
7. **Workspace contents:** a workspace holds the tiled strip *and* a
   floating set, its topmost last, so floating never restructured workspaces.
8. **Event sources** (`event_loop/sources.rs`): one fixed table of what the
   loop waits for (the GPU's frame, the nested host, the clients, what their
   held commits wait for, timers armed only while needed, the programs xic
   runs and the children it still has to collect, the control socket, the
   listening socket).
   An entry says which sockets to watch, when
   it is due and what its turn does; a new source is a new entry, never an
   edit to `turn`. What it finds goes in through `EventLoop::input`, where
   recording and replay hook in.

Adding a protocol therefore touches exactly: its XML in `protocols/`, one
`handlers/` file, one globals-table line, and its integration test.

## Development patterns (locked)

Six patterns, decided 2026-12-01. **These and only these.** Changing the
list is a superseding decision, not a drive-by.

Architecture (must exist from M1; retrofitting means a rewrite):
1. **Pure core returns effects** (sans-IO): `(state, input) → (state,
   effects)`. Effects (send configure, focus, schedule frame…) are data the
   shell executes. Every behaviour is testable and loggable.
2. **Record & replay:** all inputs (client bytes, input events, clock, page
   flips) enter through one loop. `XIC_RECORD=file` writes them;
   `xic replay file` reruns the session deterministically headless. A bug's
   recording becomes its regression test.
3. **Typed handles and coordinates:** generational handles (a stale
   reference to a closed window is caught, never aliased to a new one);
   separate `Logical`/`Physical` coordinate types.
4. **Invariant checker** after every event in tests and debug builds (focus
   points at a live window, no empty columns, surface tree acyclic…).

Test toolkit (the one way tests are written):
5. **Scenario DSL** for integration tests:
   `Scenario::new().client("a").map(800, 600).key(ALT, L).expect_focus("a")`.
6. **Text snapshots + randomized actions:** `xic dump` text compared to
   approved files (`XIC_BLESS=1` updates them); our own tiny PRNG drives
   random action sequences with invariants checked each step, and a failure
   prints its seed and a snapshot.

Deliberately **not** used: macro-generated "single source" declarations
(hide code; a plain enum + name table instead), scaffold scripts (a
template in the docs instead), rendered-frame image snapshots (brittle;
scene text snapshots instead). The debug overlay (frame CPU, planes,
damage) is a feature on the M3 list, not a pattern.

## How a request flows

`event_loop` wakes → `wire` reads bytes and fds → `server/client` finds the
object and parses it with the generated code → `handlers/*` update
`surface`/`layout` state → `render/scene` is rebuilt from that state only when
something changed → the backend shows the frame → frame callbacks and
presentation feedback go back out through `wire`.

## Milestones

Every milestone has a **Done when** that a test or a real run proves. Mark a
milestone done in this file only when that proof exists, and quote the proof.

### M0: Foundations
Workspace, `wire` crate (XML parser, codegen for every vendored protocol in
both directions, codec, socket + fd passing, capped buffers, client id reuse,
protocol tracing), logger, `scripts/check.sh`, and the measuring tools every
later milestone is judged by: a counting allocator for tests, a loop-wakeup
counter, `scripts/mem.sh` (private memory from smaps_rollup).
**Done when:** codegen builds for all of `protocols/`; codec round-trip and
fuzz tests pass; decoding and encoding a message allocates zero times; ids
are reused in libwayland's order; a no-op incremental rebuild of `xic` is
measured and noted here; check.sh is green.

**Done (2026-12-04).** Proof, on the 16-thread laptop, Rust 1.99.1:

```
scripts/check.sh
== format
== clippy
== no .rs file over 500 lines
== dependencies: libc, ash and our own crates only
libc v0.2.191
wire v0.1.0
xic v0.1.0
== tests            72 passed, 0 failed
== all checks passed
```

- Codegen builds for all of `protocols/`:
  `every_interface_in_protocols_is_generated`.
- Codec round-trip and fuzz: `wire/tests/roundtrip.rs`, `wire/tests/fuzz.rs`.
- Zero allocations: `encoding_and_decoding_messages_allocates_nothing`
  (1000 rounds of send, flush, receive and decode, with a descriptor).
- Ids in libwayland's order:
  `reuses_the_last_freed_id_first_before_taking_a_new_one`.
- No-op `cargo build`: 13 ms. After touching `src/main.rs`: 52 ms.
  `cargo test --workspace` when built: 0.28 s. `check.sh` when built: 0.46 s.

Protocol tracing formats messages and has its `XIC_DEBUG` switch; the calls
come with message dispatch in M1.

### M1: Headless server core
display/registry/callback, compositor/surface/region, shm, subsurface,
xdg_shell (toplevel; popups minimal), xdg-decoration (server side), seat and
output skeleton, per-client global gating, headless backend, test client.
**Done when:** integration tests show a client binding globals, mapping a
toplevel after configure/ack, buffers released, frame callbacks firing only
for visible surfaces, destroyed objects producing `delete_id`, an untrusted
client not seeing a privileged global, a client that stops reading getting
disconnected at the cap, and bad requests causing a protocol error and
disconnect without disturbing other clients.

**Done (2026-12-04).** Proof: `scripts/check.sh` green with 444 tests, among
them:

- binding globals and `delete_id`:
  `destroyed_objects_get_delete_id_and_their_ids_are_reused`;
- a toplevel maps only after configure/ack:
  `a_toplevel_maps_only_after_configure_and_ack`;
- buffers released: `a_replaced_buffer_is_released`;
- frame callbacks only for visible surfaces:
  `frame_callbacks_fire_only_for_visible_surfaces`;
- privileged globals hidden: `an_untrusted_client_does_not_see_a_privileged_global`
  and `an_untrusted_client_cannot_bind_it_by_guessing_the_name`;
- a client that stops reading: `a_client_that_stops_reading_is_disconnected_at_the_cap`;
- bad requests end only their sender: `xic/tests/errors.rs`, and the
  accept/reject pairs in `surfaces.rs`, `shm.rs` and `shell.rs`.

### M2: Scrolling layout (the core)
Test list written up front: `LAYOUT-TESTS.md` (from `SPEC.md`).
Pure layout model: monitors → vertical workspaces → horizontal strip of
columns → windows stacked in a column. Column width presets (⅓, ½, ⅔, full)
plus manual resizing; focus and move left/right/up/down; consume/expel a
window into/out of a column; move between workspaces; the view keeps the
focused column visible (modes: snap to edge, center); spring animation of the
view offset on a passed-in clock; off-screen columns marked for throttling.
Windows opening and closing keep focus stable. `xic dump`.
**Done when:** the layout tests cover every action, including empty strips,
one column, closing the focused window, and workspaces emptying out, and the
layout is driven by real toplevels in headless integration tests.

**Done (2026-12-04).** Proof: the `layout` tests (every name in
`LAYOUT-TESTS.md`, and `random_actions_keep_invariants`), and real toplevels
driving it in `xic/tests/windows.rs`:
`a_second_toplevel_shrinks_the_first_in_one_configure`,
`an_off_screen_toplevel_is_suspended_and_gets_no_frames`,
`keyboard_focus_follows_the_layout`,
`windows_leave_the_layout_when_unmapped_destroyed_or_orphaned`.

### M3: Nested backend + CPU renderer
xic runs as a window inside niri; foot runs inside xic; keyboard (host
keymap forwarded), pointer, keybindings; effect-ready scene + CPU renderer;
`xic --demo N`; `scripts/dev.sh` and `scripts/smoke.sh`; debug overlay
(per-frame CPU, damage; planes from M7).
**Done when:** you can use xic nested for a work session: open terminals,
scroll the strip, move columns, close windows; off-screen foot windows
measurably stop drawing.

**Done (2026-12-04),** short of the user's own work session. Proof:

- xic nested in a headless KWin (`kwin_wayland --virtual`), foot printing
  every 10 ms: 180 commits in 3 s on screen, **0 in 3 s** once two more
  windows had scrolled it off (its configure then says suspended). xic held
  about 1 MB private memory.
- xic nested in a scripted host, real programs: `Mod+Return` opened ghostty
  (software OpenGL over shm), typing into it ran the command through the
  forwarded keymap, `Mod+Q` closed it.
- Scrolling, moving and closing real toplevels: `xic/tests/windows.rs`,
  `input.rs`, `draw.rs`; a client's frame is shown without allocating
  (`showing_a_clients_frame_allocates_nothing`).

Buffer transforms came later: a surface is its buffer with the transform
undone, and crop, scale and sampling work on that picture
(`surface/transform.rs`); the CPU renderer and the shader both mirror and
swap that picture's pixel coordinates, in no extra pass.

Not yet: dmabuf (M4).

### M4: Vulkan renderer
`ash`, device chosen by DRM node, high-priority queue, shm textures, then
linux-dmabuf v4 with format/modifier feedback, explicit sync
(linux-drm-syncobj), damage tracking.

Part 3a exists: clients share dmabufs over `zwp_linux_dmabuf_v1` 4 (only
while Vulkan draws), with default feedback naming the renderer's render node
and the 8888 formats and modifiers it samples; params are checked by pure
rules, and buffers are imported and sampled where they are. The import is
begun with the buffer, on a thread, and a commit waits for it (T39). alacritty and
ghostty use it nested on NVIDIA. The nested window's frames are not waited
for: their fence goes with the shared image's dmabuf (implicit fencing, for
the host) and with the client dmabufs they sample, and a frame wanted while
the last is still drawn waits on that fence in the event loop. A commit
attaching a dmabuf still being written takes effect when its writers are
done; until then that surface's later commits wait too, and nothing else of
the client (`server/queue.rs`). Where the GPU has timelines,
clients get `wp_linux_drm_syncobj_v1`: their acquire points are waited for
the same way, and a release point signals once the fences of its buffer
have. alacritty and ghostty use it nested on NVIDIA. Presentation feedback
and `wl_output` carry the host's presentation times and refresh rate on
`CLOCK_MONOTONIC`; `tests/pacing.rs` guards that clients at video rates are
shown at the next refresh, evenly, and `xic-bench --pace FPS` measures it
against any compositor. A picture the GPU still draws is committed to the
host only once its fence has signalled (watched, not waited for): niri shows
a still-fenced commit a refresh later. On NVIDIA no fence is exported:
its driver now and then keeps such a submission 10 to 120 ms, so xic waits
for its own frame there (0.34 ms on average). Clients get `fifo-v1`: a commit
waiting for a barrier takes effect after the next refresh of a picture
holding the one before (NVIDIA's Vulkan uses it for FIFO swapchains). With
`commit-timing-v1` a commit takes effect just after the refresh before the
first one at or after its time (a refresh earlier where the host shows
xic's pictures that much later, as niri does; xic measures it); `tearing-control-v1` hints are kept for M7
and nested pictures never tear. A client with nothing in sight keeps its
queued and timed commits until seen; what else it asks (destroying a window
nobody sees, say) is done meanwhile. On NVIDIA a
second thread waits for each nested frame and tells the loop through an
`eventfd`; clients get no buffer back meanwhile. Not yet: explicit sync
toward the host (it gets implicit fences); a recording does not hold the dmabuf offer, so
replays of such sessions diverge.

Memory: room for a frame's rectangles grows as needed, and the driver's
compiled pipeline is kept in `~/.cache/xic` (one checksummed file per GPU and
driver version), so a start that misses the driver's own shader cache does not
load its compiler: on NVIDIA, nested and idle with three terminals, 45 MiB
private instead of 77 with the driver's cache off.

Part 3b exists: clients' shm in sealed pools is copied by the GPU where it is
(`VK_EXT_external_memory_host`), and their buffers given back once that copy
is done; only pools of at most 64 MiB with no holes, as importing pins every
page (foot's 512 MiB pools are copied through the CPU, as is anything
unsealed). Staging memory beyond 1 MiB is given back after 120 frames did
without it.

Done-when, measured on the RTX 4070: alacritty and Brave (brave-origin,
Firefox not being installed) draw into dmabufs with explicit sync. In a
headless KWin, idle with both open xic woke 0 times in 8 s, and with alacritty
scrolling it used 0.21-0.23 ms of CPU per frame (budget 0.5). In niri, the
tester's words: "Brave GPU niri on c7c6f8b: PASS (dmabuf+syncobj, 59.8 vs
direct 59.6, 30/30)", and with the waiter thread "niri under GPU load,
before→after: loop ping p99 13→0.07ms (max 14→2), vkcube 72/s→92-107 ...
Idle: 0 wakeups."

Part 2 exists: the nested window is drawn by Vulkan by default, into two
dmabuf images shared with the host (a third only while it holds both), only
where something changed. Those images, like the TTY backend's, are allocated
by `libgbm.so.1`, loaded at run time, and imported into Vulkan in its modifier
and pitch (`render/vulkan/gbm`): a display may scan them out, and on NVIDIA
images Vulkan makes itself flicker there. Clients' shm buffers are textures that their damage
alone is copied into, straight from their memory. Where Vulkan or the host's
dmabuf feedback is missing, or with `XIC_RENDERER=cpu`, the CPU renderer
draws into shared memory.

Part 1 (offscreen) exists: loader, device choice, timestamps, and the demo
scene drawn from one pre-recorded command buffer, the same pixels as the CPU
renderer's (`cargo test --features hw`). At 2560x1600 with five demo windows
(release, `xic-bench --vulkan`) a frame costs 3-5 µs CPU and about 90 µs GPU
on the RTX 4070, 14-26 µs and about 220 µs on the 780M. Shaders are compiled
ahead with `scripts/shaders.sh` (glslc) and the SPIR-V committed, so the
build needs no shader compiler. Not yet: presenting, damage, textures.
**Done when:** Firefox and alacritty run GPU-accelerated in nested xic;
no wakeups at idle; per-frame CPU measured within budget.

### M5: xiq on xic (nested)
layer-shell, session-lock (fails closed), ext-idle-notify, idle-inhibit,
output management, the xic ↔ xiq IPC (workspaces, windows, focus, live
settings), and the xiq backend for xic.
**Done when:** the full xiq desktop runs on nested xic: bar, wallpaper,
lock, idle, settings; killing the locker leaves the screen locked.

Output management is `wlr-output-management`, for the programs xic starts
only (so not `wlr-randr` typed in a terminal): a head for each monitor, and
only its scale, 1 to 3, can be set; anything else asked to be otherwise, or
while locked, answers `failed`. A monitor's own scale, from
`xic set scale <connector> N` or such a tool, stands over `xic set scale N`,
which scales the others, and that over `config::SCALES`. A scaled monitor is laid out in
logical pixels and the finished scene scaled to the window's, sampling the
nearest pixel, so at a fractional scale a client's picture can be a pixel
off. The shell is told every setting of `xic set`, from the same table, and
xiq's settings panel offers them on a page of its own.

**Proof (2026-12-05),** release builds of xic and xiq nested in a headless
KWin with a home of their own: the bar and wallpaper show; workspaces and
windows follow xic, and a click switches workspace; Lock in the power menu
covers the screen with xiq's locker; left alone with "lock after 1 min" it
locked by itself; the locker killed as often as it came back (4 times in 4 s)
left the window one colour, black, and the next one then covered it again;
on xiq's xic page two clicks took the gaps from 4 to 8 and one the scale from
1 to 1.25 (a 1280x800 window laid out as 1024x640). Over 30 s of an idle
desktop xic used 0.01 s of CPU and woke 135 times, xiq 0.01 s and 87; that
run had no sound server, so xiq polled the volume.
**Not on xic yet:** urgent windows, a second monitor, turning
screens off when idle (so xiq's settings don't offer it there), the bar following xic's gaps and rounding, and ending
the session from the lock screen (refused while locked).

### M6: Apps and gaming protocols (nested)
X11 programs run through `xwayland-satellite`, started beside xic on a free
display xic holds itself (its lock and listening sockets, handed over with
`-listenfd`), and again on the same display when it ends or cannot be run
(waits double from 1 s to 30 s; given up after 8 quick ones, or at once if it
is not installed, and the display let go); it needs no
protocol of xic's beyond what other clients use.
Programs xic starts get its `DISPLAY`. Nested in a headless KWin, glxgears ran
at 59 FPS through xic against 60 straight on KWin.

Part 1 exists: client cursors (shapes and surfaces, passed to the host),
clipboard and primary selection shared with the host by passing descriptors,
drag and drop between xic's clients, xdg-activation, viewporter,
fractional-scale (always 1), presentation-time and popup constraints. A
drag's icon is drawn at the pointer over everything while the drag lasts.

Nested, drags cross the window's edge both ways (`server/drag/host.rs`,
`backend/nested/drag.rs`). The host's drag over the window is a drag of xic's
that the host drives: each client under it gets an offer, its accepts and
actions go to the host's offer, the action the host settles comes back, and
`receive` hands the client's descriptor to the host. Only the latest host
drag's offers can be read. A client's drag whose pointer leaves the window
(the host's grab keeps reporting it there) is started anew on the host with
the button press's serial and a source that speaks for the client's; if the
host doesn't take it, the button's release still reaches xic, which cancels
the drag. Its icon goes along as a picture of the icon surface's own shared
memory pixels, taken then: one drawn as a dmabuf, subsurfaces and later
changes are not passed on.

Part 2a exists: pointer lock and confinement, relative pointer motion and
shortcut inhibiting for clients; constraints and relative motion are asked of
the host too when nested. No client keeps a Mod bind from xic, and one frees
a held pointer, which nothing of that client takes back until the user clicks
on it or moves the pointer away from it; nothing the client does to its own
surfaces counts as that.

Clipboard + primary selection, xdg-activation, fractional-scale,
viewporter, cursor-shape, presentation-time, pointer-constraints,
relative-pointer, keyboard-shortcuts-inhibit, tearing-control, fifo-v1,
commit-timing-v1, xwayland-satellite, screen capture via
`ext-image-copy-capture-v1` (the standard successor to wlr-screencopy) +
`xdg-desktop-portal-wlr`.
**Done when:** in nested xic, gamescope runs a Steam game with pointer lock
and explicit sync; Discord screen sharing works; Steam's own window works
through satellite; the smoke list is all green.

### X11: the satellite stays (measured 2026-12-23)
Asked: should xic manage X11 itself, so that Xwayland talks to xic directly,
rather than through `xwayland-satellite`? **No.** It would not make games
faster: the plan's rule is that they run in gamescope (under What it is), a
native Wayland client of xic, and then the satellite is not on their path at
all; a game started without it does pass through. And for an X11 program it
costs little.

Nested in a headless KWin on the laptop (NVIDIA, release build, niced, other
builds running at times), one fullscreen X11 window that answers each motion
with a GL picture, through the satellite and on `Xwayland -fullscreen` run as an
ordinary client of xic (Xwayland's cost without a satellite); a native window
(`xic-bench --latency`, shared memory) for scale. Medians of 300 to 600 single
motions, in ms; three runs agree within 0.05:

| | native | Xwayland | Xwayland + satellite |
|---|---|---|---|
| xic sent the motion → window heard it | 0.02 | 0.10 | 0.18 |
| window commits → xic read it | 0.02 | 0.20 | 0.28 |

So the satellite adds about 0.08 ms each way (3% of a 165 Hz refresh together);
with every core loaded at SCHED_IDLE its p99 to hear stayed within 0.2 ms of
Xwayland's (up to 0.25 ms in a second run of the same). In the 8 kHz flood a
picture took a median 41.8 ms from motion to read, 33 ms of it after the X
window had committed, the same without the satellite; the native window's 9.2 ms is no comparison, as it draws into shared
memory and the X11 one is vsynced GL. The satellite's CPU, one thread: 11 µs a mouse report (9% of a core, 7700
wakeups a second, at an 8 kHz flood, where Xwayland takes 8% and xic 15%),
about 21 µs a frame (its CPU over 20000 and 60000 uncapped vkcube frames,
12000 to 13000 a second, two runs; 0.35% of a core at 165), and nothing at all
when idle. With vsync, vkcube ran at 60 of 60 with none missed both native and
through the satellite; the run on Xwayland alone, without it, had one stall of
133 ms (59.1 fps, 7 refreshes missed). Commit → shown was 32.6 ms through the
satellite, 32.5 on Xwayland alone, 32.8 native; a second run of the same gave
14.5 native, the other two as before. The native figures are one 60 Hz refresh
apart and why is not established, so do not take 32.8 for what a native window
costs. Not measured: the tty, relative motion, a heavy
game.

What the satellite does cost is behaviour, and only X11 programs outside
gamescope pay it:

- it offers its Xwayland 10 globals, `wp_tearing_control_manager_v1` not among
  them, so none of them can tear (Xwayland binds it where it is connected to
  xic itself; `wp_presentation` and fifo it does not bind either way);
- every new X11 window waits `X11_SETTLE` (200 ms);
- fullscreen asked before mapping is not passed on unless the window is exactly
  an output's size;
- all X11 programs are one client to xic's limits, and a broken connection
  ends it by a panic, every X11 program with it.

A window manager of our own (an X11 protocol crate, ICCCM and EWMH,
override-redirect windows, selections and drag and drop, `xwayland_shell_v1`)
is some thousands of lines for those four. Ask again if games stop going
through gamescope, or if one of the four hurts in use; the first and third
could be fixed in the satellite sooner than by replacing it.

**What the user's apps ask for and xic lacks** (2026-12-23, from the interface
names in their binaries and toolkits: a name says a program can use it, not
that it must). Chromium is Brave, Discord, Vesktop and Spotify; ghostty and
the gtk portal's dialogs are GTK 4 and 3; Wine is Proton's Wayland driver. mpv
is not installed.

| Protocol | Who names it | What xic does |
| --- | --- | --- |
| single-pixel-buffer-v1 | Chromium, GTK 4, gamescope, foot | done: drawn as a colour, no texture; black behind a fullscreen picture leaves it scanned out |
| xdg-foreign v1, v2 | Chromium, GTK 3/4, Qt, SDL, hyq export; GTK imports | done: portal dialogs float over the app they belong to |
| alpha-modifier-v1 | Wine, SDL | done: multiplied into what its element is drawn with |
| content-type-v1 | Chromium, Wine | done: kept (`xic dump` shows it); "game" makes its window one (SPEC.md, Games): see below |
| xdg-dialog-v1 | GTK 4, Qt, SDL, hyq | done: kept with the window; that a dialog floats is its parent's doing |
| color-management-v1 | nearly all | with HDR (M9) |
| pointer-gestures-v1 | Chromium, GTK, Qt, SDL, hyq | with the touchpad gestures |
| text-input-v3 | nearly all | only for input methods; the user runs none |
| tablet-v2 | nearly all | later (M9): the user has none |
| xdg-toplevel-icon-v1 | Chromium, GTK 4, Qt, SDL, Wine, foot | none: xiq takes icons from the app id's desktop file |
| pointer-warp-v1 | Qt, SDL, Wine | later: games that lock the pointer don't need it |
| xdg-toplevel-drag-v1 | Chromium, Qt | later: a tab dragged out drops as a window without it |
| xdg-session-management | Chromium, GTK 4, Qt | none: workspaces are declared |
| xdg-system-bell-v1 | GTK 4, Qt, foot, hyq | none |
| xdg-toplevel-tag-v1 | foot, Wine | with window rules, if they want it |
| xwayland-shell-v1 | satellite | none: it is for a compositor's own Xwayland |
| kde blur, appmenu, server-decoration; frog colour; eglstream | hyq, Qt, Chromium, GTK, NVIDIA | none: a standard one serves, or it is dead |

**What a content type could steer** (a proposal: nothing is switched yet, and
each needs a try on the panel):
- *VRR.* `vrr on-demand` follows any fullscreen window. A photo gains nothing
  from it, and a panel whose rate swings can flicker: leave it off for
  `photo`. For `video` keep it on: 24 pictures a second then each stay equally
  long; below the panel's lowest rate the driver repeats them. A surface that
  says nothing must go on counting as a game: few games say so.
- *Pacing.* For `game` alone, compose as late as the last frames allowed; for
  `video`, the usual margin, since steadiness matters and latency doesn't.
- *Tearing* stays the client's own wish (tearing-control), never implied.
- *The monitor.* The connector's `content type` property (HDMI) can pass the
  kind of the fullscreen surface on, which puts many screens in their game
  mode. It takes a commit of its own as the kind changes, never per frame.

### M7: Real hardware
DRM/KMS atomic modesetting and page flips, cursor plane, direct scanout,
overlay planes, VRR, async (tearing) flips, late composite scheduling, our
own D-Bus client for logind (TakeControl/TakeDevice, pause/resume), udev
over netlink, evdev, touchpad, static keymap, VT switching, monitor hotplug,
multiple monitors at their own refresh rates, TTY autostart,
`scripts/tty-run.sh`, panic-safe VT restore.
Part 1 exists: our D-Bus (`dbus/`, `backend/dbus/`), the logind session
(found by process, `XDG_SESSION_ID`, else the user's graphical one; taken
without force; a device asked back is acknowledged once we stopped using it),
graphics cards, connectors and input devices from sysfs, hotplug from udevd's
netlink group (not the kernel's: logind can give a device only once udevd has
done with it), and `xic --backend tty --probe`, which lists them, takes each
from logind and gives all back. Opening the session waits for logind; from
the loop, taking, releasing and switching only send, and what comes of them
is news, so no frame waits.
Part 2 exists: `xic --backend tty` shows on every connector with a display
(or only `XIC_CONNECTOR`'s) by atomic commits, never blocking. A built-in
panel runs at the highest rate of its preferred size, any other display at the
mode it prefers, unless the setting `modes` chooses another for it; each has its own CRTC and plane, two scanout images
(`backend/drm/scanout.rs`, allocated by GBM) and flips of its own, which pace its monitor alone.
The monitors are those of the desktop, named by connector and by what their
EDID says (`devices/edid.rs`, `pnp.ids`), placed by `config::PLACES` and else
to the right; the first, the panel, is the backend's own (number 0). A udev
change of a card's connectors looks again without probing, which would wait
for the display: new ones are plugged, gone ones darkened and unplugged, and
if the first goes another takes its number. Coming back from another terminal
looks again too. One renderer draws for all, one frame at a time, keeping each
monitor's textures and blurred pictures while another is drawn; it blurs, and
the tty says so. Vulkan draws what changed into the image not on screen; the
flip's event gives presentation times, and where frames get no fence (NVIDIA)
the commit waits for the waiter thread. A mode set darkens whatever else the
last master left lit. A device logind asks back
pauses drawing before it is answered; a resume sets the mode anew. With
`XIC_TTY_DIRECT` the card is opened as it is, the console keeps the keyboard
and the switching (`VT_PROCESS`, `KD_GRAPHICS`), and xic reads no input; a
panic drops master and restores text mode, and `xic vt-restore` does so after
a killed xic, turning the console's keyboard back on where it is off. Without
it (`scripts/tty-run.sh`'s default) logind gives the card and the input
devices and turns that keyboard off; the script ends a run after
`XIC_TTY_TIMEOUT` seconds (120, 0 never), by `SIGTERM` and then `SIGKILL`, so
a hung xic leaves no dead terminal.
Part 3 exists: input from the session. Keyboards, mice and touchpads (as sysfs
classes them) are asked of logind as found and as plugged in, read without
blocking on `CLOCK_MONOTONIC` (`input/evdev.rs`), let go of when paused or
unplugged, and turned into the backend events the nested backend gives
(`input/devices.rs`, `event_loop/devices.rs`). The keymap is
`keymaps/us-se.xkb`, compiled ahead by `scripts/keymap.sh`; xic works out
modifiers, Num Lock and the layout group itself (`input/keyboard.rs`), checked
against libxkbcommon's answers. Layouts or a Caps Lock other than those are
compiled by the system's `xkbcli` (`event_loop/keymap.rs`,
`backend/xkbcli.rs`). Mod is Super. Mod+Space is the next layout,
Ctrl+Alt+F1..F12 switch terminals through logind, Ctrl+Alt+Backspace ends xic.
Mice are raw and touchpads accelerated, by `config::Profile` per class
(`input/pointer.rs`); touchpads tap to click
(one, two, three fingers: left, right, middle), scroll with two fingers, click
by finger count when pressed, ignore touches begun while typing, palms and
touches at the side edges (`input/touchpad.rs`). Swipes and pinches are
recognised beside them (`input/touchpad/gesture.rs`, pure, in millimetres);
the desktop says what they are for (`desktop/gestures.rs`): it holds the
strip or the workspaces (`layout/src/gesture.rs`) and moves them once a
picture (every picture made while they are held asks for the next frame, and
the fingers' way waits for it), or hands them on to the client that was under
the pointer when they began (`server/gestures.rs`). A pad that is unplugged,
paused or left with the screen ends its gesture as cancelled. Recorded streams in
`input/devices/streams` are its golden tests. Not yet: tap and drag, a
touchscreen, per-device settings. The pointer moves across the monitors and
stays on one of them. Not there yet: the cursor plane, the CPU renderer as a
fallback. The user's first run on a terminal showed the panel with keyboard,
mouse, cursor and switching terminals working; two monitors and hotplug are
tried on hardware only as far as framebuffers and the monitors found
(eDP-2 2560x1600 at 165.04 Hz, HDMI-A-1 1920x1080 at 60 Hz, NVIDIA).
On the display xic draws the pointer itself (`event_loop/pointer_picture.rs`),
topmost in the scene of each monitor it reaches, so that a motion redraws only
where it was and is: a client's cursor surface, nothing where a client asked for
none, or a shape from the XCursor theme (`XCURSOR_THEME`, `XCURSOR_PATH`,
`XCURSOR_SIZE`; else `default` and what it inherits), read from disk when first
shown (`backend/xcursor.rs`, `render/xcursor.rs`), the theme's default for a
shape it lacks and xic's own arrow (`render/arrow.rs`) where it has none.
Nested, the host draws it.
After a key typed or `CURSOR_HIDES_AFTER` without the mouse the picture is left
out (`desktop/hiding.rs`, pure): one wake, set by the first motion and looking
at the last when it runs out, never one set anew per report. A key that moves
the focus takes the pointer to where that window comes to rest
(`desktop/jump.rs`, `Layout::resting`), a warp like a client's unlock hint.
Several monitors exist too. A backend plugs them in and out besides its own (`EventLoop::plug_monitor`, `Input::Monitor` for what
it reports of one; all recorded), each with its place, scale and rate. Each
has its workspaces (the declared ones belong to SPEC.md's monitors, the panel
the primary; those of a missing one move over, first to one the config does not
know, and go home), its `wl_output`
and `zxdg_output_v1`, its scene, its layer surfaces (the output asked for,
else the focused one; closed when it goes) and its lock surface, with the
blank where there is none. Moving the pointer onto a monitor focuses it.
Surfaces hear which monitor they are on and its scale, and a monitor's frames
and presentation reach only its own. Picture numbers are not shared between
monitors. A locker is told `locked` only once every monitor there is has shown
a picture of it covered; one plugged in meanwhile has to as well, and one
taken from us, as on a terminal switch, again (`Event::Darkened`). A chosen
scale stays with a monitor that goes and comes back, and a monitor keeps its
distance to those left of and above it as scales change their logical sizes
(`desktop/monitors/spread.rs`). A commit waiting for its time is let go by the
refreshes of the monitor its surface is on (`server/clocks.rs`).
**Done when:** xic starts from a TTY on the laptop and runs a session with
the internal panel at 165 Hz + HDMI at 60 Hz, survives VT switches and
replugging a monitor, a forced panic returns a working TTY, and a game in
gamescope runs with direct scanout and VRR active.

Direct scanout (`backend/drm/screen/direct.rs`): on a monitor with a focused
fullscreen window, where one client dmabuf is pixel for pixel the whole
picture (`render/scene/sole.rs`: its size, nothing over it, no effect; alpha
only over the black behind a fullscreen window), its framebuffer is flipped
to, once an atomic TEST_ONLY accepted it, and nothing is drawn; anything else
is composed. The
buffer is lent to the display until the flip that replaces it (`server/lent.rs`):
neither `wl_buffer.release` nor its release point comes before. `Mod+Shift+D`
or `xic set direct-scanout off` ends it (`desktop/direct.rs`): on NVIDIA a
buffer not allocated for scanout can pass every test and still show as
garbage. The log names each buffer scanned out.

What lies over a game (`screen/above.rs`, `config::OVERLAY_PLANE`): where all
that keeps a client's buffer from being the whole picture is clients' surfaces
over it (`scene::beneath`), as notifications are, they are laid by the CPU into
a dumb buffer of 768x384 on the display's overlay plane, just as the pointer is
on the cursor plane, and the game stays scanned out. Composing would cost it a
fifth of its frames at 165 Hz: gamescope commits about 4.4 ms after a flip and
composing adds about 2.3 ms, past the 6.06 ms of a refresh. What changes on the
plane goes with the game's next flip; by itself only on a refresh no picture is
due on, also to tell a client over the game of a refresh it waits for. The blur
behind such a surface is left out. Composed as before: what does not fit, is in
a dmabuf, faded or scaled, or drawn by xic; and everything once the kernel
refused the plane, until the terminal is back. The plane is first told anything
when something first lies over a game: the mode sets do not name it before.
Seen on the laptop's panel over a game; `scripts/overlay-tty.sh` tries it alone.

The cursor plane (`backend/drm/cursor.rs`, `screen/pointer.rs`): the pointer's
elements are taken out of the scene and laid by the CPU (`cursor/sprite.rs`)
into one of two dumb buffers of the plane's size. A new picture or place goes
with the next commit; with none coming, a commit of the cursor alone is made
1.5 ms before a refresh, never the one right after a picture nor one the next
picture is expected on from the times of the last (`cursor/pace.rs`): a commit
pending until a refresh costs a frame made meanwhile that refresh. Where the
refresh rate varies (VRR on) it also waits 33 ms after the last flip. The pointer is composed instead where there
is no plane or buffer, its picture is larger than the plane or in a dmabuf, or
the kernel refuses a commit that it passes without the cursor; then until the
display is ours anew. `config::CURSOR_PLANE` turns it off.

The night light (`drm/tint.rs`; its hours and colours, pure, in `night/`): a
table in the CRTC's `GAMMA_LUT`, so no picture is drawn for it and scanout goes
on. It goes with the next picture's commit, or alone where none is coming. A
glide takes a step of 8 mired each 100 ms, some 31 commits from neutral to the
warmest, and then nothing is due. A tearing flip may take only the framebuffer,
so a flip that carries a step waits for the refresh: tearing pauses for those
only. A commit the kernel refuses is tried without the colours, so they never
cost a frame, and they are tried again a few times, later each time. They are
told anew after a mode set, the terminal's return and a jump of the clock,
which is also how sleep shows. The hours are one `timerfd` on the wall clock
(`backend/wall.rs`), there only while the light is on, set for the next of the
two times. Leaving puts the colours back with the commit that lets the display
go. A switch to another terminal by logind takes the card first, so what runs
there may see them warm. Tested on the scripted card; not seen on hardware
yet: `scripts/night-tty.sh`, on a spare terminal, shows it.

Letting the card go (`drm/output/leaving.rs`): at the end nothing darkens a
display or blocks in the kernel. Framebuffers on screen are closed
(`CLOSEFB`), not removed, so the console takes over lit displays; the cursor
plane and VRR are switched off by a commit that does not block, and a
connected display xic did not show on (`XIC_CONNECTOR`, one given up) is lit
black the same way and given 300 ms. A display the console has to light by a
blocking commit is what hung exits on NVIDIA: flip events come through a
driver thread that a display being looked at anew can stall for 3 s a head.

### Switching from niri to xic
The user switched on 2026-12-05, after a TTY run that worked: the laptop
boots into xic, niri stays installed as the fallback.

- **Boot:** autologin on tty1; `~/.zprofile` (in fedup) starts xic unless
  the boot lock's switch picked niri or Hyprland
  (`~/.local/state/xiq/session`). `scripts/xic-session.sh` runs the installed
  xic on the terminal, covered from the start (`XIC_LOCK_AT_START`) with `xiq
  lock --boot` as its locker, logging to `~/.local/state/xic/`. niri starts
  instead if xic or xiq is missing, if xic ends with an error or is killed, at
  any time, or if it ends within 10 s at all (unless the boot lock switched
  meanwhile). Only a clean quit after that ends the login.
- **Updating:** `fedup sync` builds and installs xic and xiq into
  `~/.local/bin` whenever the installed one's `--version` is not the sources'
  (`scripts/source-version.sh`, put in by each `build.rs`, also in `xic dump`
  and the logs). The same step gives xic `CAP_SYS_NICE`
  (`scripts/xic-cap.sh`), and runs too when only that is missing. A running
  session keeps the old programs until it ends.
- **Going back:** each install keeps the pair in use as `xic.before` and
  `xiq.before`; `sh ~/source/projects/xic/scripts/xic-back.sh`, also from a text
  terminal, puts them back for the next login and keeps syncs from bringing
  the same sources again. `xic/scripts/rehearse.sh` rehearses update, mixed
  versions, the fall to niri and the way back.
- **Switching:** the boot lock offers the other compositors; from xic it ends
  xic with `SIGTERM`, which a locked xic obeys.
- **The desktop session:** once xic serves clients and X11 it runs
  `XIC_ON_READY` (`scripts/xic-environment.sh ready`), which tells systemd's
  user manager and D-Bus activation `WAYLAND_DISPLAY`, `DISPLAY`,
  `XDG_CURRENT_DESKTOP=xic:GNOME`, `XDG_SESSION_TYPE` and `XIC_SOCKET`, and
  starts `xic-session.target`: `graphical-session.target`, the XDG autostarts
  (the keyring's, as XDG_CURRENT_DESKTOP names GNOME) and KDE's polkit agent.
  After xic ends, `xic-session.sh` stops it all (`xic-shutdown.target`) and
  takes the variables back. The ready script can outlive a xic that ends at
  once, so it acts only while the session's `XIC_LIVE` file is there, holding
  a lock on it; `xic-session.sh` removes the file when xic ends and waits for
  the lock (10 s at most) before it takes anything back. A nested xic leaves the host's session alone;
  under a bus of its own (`dbus-run-session`, `XIC_NESTED_BUS=1`) it tells
  that. Portals: `xic-portals.conf`, gtk for file choosers and settings.
  What only GNOME's portal has (background, clipboard, global shortcuts, input
  capture, USB, wallpaper) is `none`: it needs GNOME's shell, so it never starts.
- **Screen capture:** `ext-image-copy-capture-v1` with monitors as sources and
  what the user picked, a monitor or a window (`xic_picker_v1`; no cursor on
  its own), for the portal xic starts itself on the
  tty: `xic portal` (`backend/screencast/`), our own process for ScreenCast
  and Screenshot. `xdg-desktop-portal-wlr` is started too, asked for nothing:
  `ScreenCast=wlr` or `Screenshot=wlr` in `xic-portals.conf` goes back to it. A share is its own
  connection to xic and to PipeWire, so one that fails ends alone; pictures go
  from the GPU into the viewer's buffer without a copy, no more of them than
  the viewer asks for.
- **Screenshots** by the user are xic's own: a picture frozen at the press
  (`event_loop/shot.rs`), picked from by a pure state machine
  (`desktop/picker.rs`) and saved by a short-lived `xic shot`
  (`backend/shot/`, `png/`).

What was asked for before switching, still to be proven in daily use:
- M0–M8 done with their proofs (M8 too: rounded corners, opacity and blur
  are part of the daily look, see SPEC.md).
- A week of daily use with no crash and no app you had to open in niri
  instead.
- Several full TTY sessions on hardware (M7) with no crash, including a
  gaming session and a monitor unplug.

### M8: Effects
Window open/close/move animations, opacity, rounded corners, blur (cached,
reduced resolution, `ext-background-effect`).
**Done when:** with effects on, idle is still 0% CPU; an animation stays
within the per-frame CPU budget; blur's cost is measured and is zero for
frames where nothing behind the window changed.

Blur, part 1, exists: surfaces ask for it over `ext-background-effect-v1`
(a double-buffered region, cut into rectangles none over another), the scene
carries the pieces under their surface, and `render/blur.rs` says which
blurred pictures a frame must make anew: one per surface, only when its area
or something under it within the blur's reach changed. `xic set` has `blur`,
`blur-passes`, `blur-offset` and `blur-ceiling` (the last step holds the
picture no brighter than it). xiq already asks for blur wherever the
protocol is offered and its theme is frosted. 
Part 2, the Vulkan pass: dual-Kawase over what lies under an area, drawn
again into scratch pictures from the frame's own rectangles, halved
`blur-passes` times and doubled back up, with SPEC.md's saturation and grain
on the last step; one picture per surface in the textures' last 16 places,
sampled by the backdrop pieces in the one draw, with the corners of what asks
for it. A change under a blur, within its reach, redraws its whole area; one
over it redraws only itself, from the kept picture. Frames with nothing
changed under a blur record no pass. The nested window says blur can
be had while Vulkan draws it, and that is recorded. The CPU renderer never
blurs. Cost per frame, measured (`xic-bench --vulkan --blur`, 2560x1600 on
the RTX 4070, loaded machine): CPU median 4-5 µs without blur, 27-30 µs with;
GPU mean 88-99 µs without, 185-193 µs with (p95 114 to 220 µs). A change away
from every blur makes no picture and costs the GPU nothing more (5 µs both);
one behind a blurred panel makes one picture a frame (GPU 131 against 5 µs,
CPU 25 against 8); one on top of it makes none and redraws only itself (not
measured since it stopped redrawing the panel's whole area, which cost the
GPU 38 µs against 5); a still screen draws nothing.

Rounded corners and opacity exist: `corner-radius`, `layer-corner-radius`,
`active-opacity` and `inactive-opacity` (`config.rs`, `xic set`). The library
begins with them off; the xic binary starts with the user's look
(`config::LOOK`: gaps 8, windows' corners 20, layer surfaces' 0, opacity 1, blur, animations), put on as
recorded settings. Both renderers draw the same
edge (`render/round.rs` and the fragment shader), in the one pass. A
fullscreen window stays square and opaque, popups too, and only it has black
behind it: elsewhere the wallpaper shows through a client's alpha and under
what its buffer does not cover yet. What shows through a window made faint is
blurred whether the client asked or not (`render/scene/xray.rs`), where a
renderer draws blur. Opacity is per surface,
so a subsurface over its window is seen through twice; each surface of a
layer surface is rounded on its own. SPEC.md's apps that are always opaque are
(`config::always_opaque`).
Frame cost (`xic-bench --effects`, release, 2560x1600, RTX 4070 laptop on a
loaded machine, mean µs off → on): Vulkan 7 → 7 scrolling, 5 → 6 cycling
widths, 4 → 4 switching workspaces, 90-110 µs GPU either way. The CPU
renderer 4030 → 6200, 2840 → 5280 and 1830 → 2660: over the budget without
them already, and half as much again or more with them. On that busy machine
(CPU means varying by about a third) the Vulkan differences are noise: they
show no large cost, and a run on a quiet machine has yet to prove M8's.

Shadows and the gradient ring exist (`shadow*`, `focus-ring-end`, `-angle`,
`-opacity`, `focus-fade-ms`; `render/scene/decor.rs`, `render/round.rs`). A
shadow is one analytic rounded box in the fragment shader, emitted as four
strips around the window so its middle is never shaded; a workspace's tiles'
shadows lie under all of its windows, a closing one's too, so none darkens a
neighbour. A float's lies just beneath the float, on everything below it, half
as strong again as a tile's (`config::SHADOW_FLOAT`); the tiles' rings lie
beneath the floats, and a float's ring beneath the floats above it.
The fade is kept in `desktop/fades.rs` only while it runs, and only for a window
that shows a ring or a shadow: with neither, the focus moving composes nothing
more. A ring or shadow that only changed damages the frame it draws on, not its
middle (`render/cpu/damage.rs`). `xic-bench --vulkan --effects 2560 1600`
against the same without `--effects` (release, RTX 4070, 3 runs, load 4.8),
mean GPU µs per frame, off -> on: scrolling 80 -> 89, a column's width 94 -> 100,
switching workspaces 37 -> 40, moving a column 64 -> 71, open and close
108 -> 118; CPU 7-9 -> 9-14 µs. The aim of 5 µs more at most is met only for
switching workspaces: the rest cost 6-10 µs, which we take to be the pixels
blended for the shadows and rings (not measured apart). The CPU renderer, far
over budget with or without them, takes about 1-2 ms more a frame.

Ring and shadow colours set while xic runs fade over in `focus-fade-ms`
(`desktop/fades/tint.rs`): several set in one turn are one fade from what was
shown, and the same colour set again starts none. xiq sets them as its theme
changes and once xic has told it its settings (`xiq`'s
`services/compositor/xic/theme.rs`), so nothing is written to `config.rs`.

Open, close and move animations exist, on by default (`config::LOOK`;
`xic set animations`, `animation-ms` for growing in and shrinking out,
`spring-stiffness` for sliding). A window grows in from nine tenths and
clear (`desktop/fades.rs`, eased over 200 ms); a closing one shrinks out from
where it was drawn, drawn from its last buffers, which the server holds
unreleased until the fade ends (`server/remains.rs`, also when the client
left). Windows slide to new places on the layout's view spring, measured so
that what the view's own spring already carries is not moved twice, and a
workspace switch slides both workspaces past vertically (`layout/motion.rs`).
Only where windows are drawn moves: placements, configures and input keep to
where they rest. Frames come from the host's frame callbacks; nothing is
scheduled once all is still. While something moves and a client draws, each
animation frame waits up to half a refresh for the client's commit, as the
host's frame callback is the one moment a picture can go. Off, everything is
where it was before. CPU per animated frame: to be measured (`xic-bench`, the
scenarios "moving a column" and "opening and closing a window").

### M9: Later
HDR, tablets, touch screens. (Floating windows are done: SPEC.md.)

## Status and next step

**As of 2026-12-05:** M0 to M5 are done (proofs under Milestones; M3 awaits the
user's own session). M4: alacritty and Brave draw GPU-accelerated in nested
xic, idle wakes nothing, and CPU per frame is within budget (headless KWin:
0.21-0.23 ms against 0.5; in niri "Brave GPU ... PASS (dmabuf+syncobj, 59.8 vs
direct 59.6, 30/30)").

**Toolchain facts** (checked 2026-12-01, Rust 1.99.1):
- lld is already rustc's default linker here (`-fuse-ld=lld`): no config needed.
- `ash = { version = "0.38", default-features = false }` (newest on
  crates.io; Vulkan 1.3.281 headers, which cover every extension we plan).
  Without its `loaded` feature ash pulls in nothing; we `dlopen`
  `libvulkan.so.1` via `libc` and pass `vkGetInstanceProcAddr` to
  `ash::Entry::from_static_fn`. Verified: reports Vulkan 1.4.363.
- The build scripts' modules (`wire/build/`) are tested by integration tests
  in `wire/tests/` that include them with `#[path]`.

**Wire format facts to get right** (from the spec; easy to get wrong):
- Header: object id (u32), then `(size << 16) | opcode` (u32), native
  endian; size includes the 8-byte header; messages max 4096 bytes.
- int/uint/fixed/object/new_id are one u32 each; fixed is 24.8.
- string: u32 length *including* the NUL, bytes, padded to 4; length 0 means
  null (only legal when `allow-null`). array: u32 length, bytes, padded to 4.
- `new_id` without an interface (only `wl_registry.bind`) is sent as
  string interface + u32 version + u32 id.
- fds travel out of band via SCM_RIGHTS, in message order. Receive with
  `MSG_CMSG_CLOEXEC`; send with `MSG_NOSIGNAL`.
- Client ids 1..0xfeffffff, server ids from 0xff000000. **A client must reuse
  ids freed by `wl_display.delete_id` (LIFO) before taking a new one, and
  never skip ahead**: libwayland servers reject gaps.
- After a client destroys an object (destructor request), the server sends
  `wl_display.delete_id`. Server-destroyed objects (`wl_callback` after
  `done`) get a `delete_id` too.
- New objects created by a request take the version of the object the
  request was sent on; `bind` takes the version asked for (≤ the global's).
- Protocol errors: `wl_display.error(object, code, message)`, flush, then
  disconnect.

**Nested backend facts** (M3): the host keymap fd from `wl_keyboard.keymap`
can be forwarded to our clients as-is (they must map it `MAP_PRIVATE`); key
codes are evdev codes on both sides, so keys pass straight through.
Use `cursor-shape` on the host for the pointer in nested mode.

## Reference reading (behaviour only, never copy)

- **jay** (mahkoh): Rust compositor with its own Vulkan renderer. The
  closest existing project to xic's approach; read how it handles dmabuf,
  sync and shm upload (it moved shm upload to a thread, which our zero-copy
  shm should make unnecessary: measure). GPL-3.0.
- **KWin** frame scheduling (render-time prediction, conditional triple
  buffering), **Mutter** frame-callback delaying, **niri** for scrolling
  behaviour, **gamescope** for direct scanout and VRR handling.
- Watch: KMS per-CRTC page-flip events and the "commit programmed" callback
  (Display Next Hackfest 2026), the KMS color pipeline API (HDR, M9),
  `xx-fractional-scale-v2` (wayland-protocols 1.49, experimental).

## Open questions

- ~~xiq on xic~~: answered at M5: xiq stays a separate process with a third
  backend (`xiq/src/services/compositor/xic.rs`) over `xic_shell_v1`, our own
  Wayland protocol for trusted clients. Not yet offered there, and so missing
  on xic: urgent windows, moving to another monitor, turning
  screens off when idle, and the gaps and corner rounding the bar follows
  elsewhere. xic's config stays Rust + recompile, so xiq's niri settings pages
  get no xic equivalent: xic's defaults live in `config.rs` (per-host sections
  picked by hostname at startup), and xiq's xic page changes the live settings
  and keeps those changes itself.
- ~~Keymap~~: answered by SPEC.md: one precompiled keymap with two groups
  (us, se) and caps:escape, others compiled by `xkbcli` when they are chosen;
  layout switching is a group change.
