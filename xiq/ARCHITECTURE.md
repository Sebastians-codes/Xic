# xiq architecture

xiq is an optimized Wayland desktop shell: a layer-shell bar first, growing into
a Quickshell-like visual system (custom designs, floating surfaces, hover,
modals) with a much smaller footprint than Qt/QML.

Design choices locked in (2026-11-24):
- **Language:** Rust.
- **Authoring:** a type-safe **Rust builder DSL** that constructs the scene tree
  (no config language, no scripting runtime; change = recompile).
- **Rendering:** **GPU** (wgpu) as the target backend; a CPU `wl_shm` renderer is
  the interim/fallback implementation behind the same `Renderer` trait.

## Where it lives

Beside xic, in one repo (`~/source/projects/xic`; until 2026-12-26 both were
part of the fedup dotfiles). Each copy of it (a git worktree too) builds apart,
by `.cargo/config.toml`: finished programs in its own git-ignored `target/`, the
rest (~1.5 GB) under `~/.cache/xiq/build/<hash of the workspace path>`; xic's
`scripts/sweep-builds.sh` deletes those of copies gone. The repo's
`scripts/install-built.sh xiq` installs it into `~/.local/bin` when that one is
of other sources; fedup's shared `packages.toml` runs it on every sync. niri and
Hyprland start and bind that binary.

## Layering

Organised by *what things are*: features (`bar/`, `launcher/`) build on the
toolkit (`ui/`) and on system access (`services/`); `app/` orchestrates;
`wl/` is the Wayland plumbing. A new feature gets its own directory.

```
main.rs       bootstrap, client mode, one poll() over every event source
config.rs     every tunable: features, palette, fonts, sizes, timings
tick.rs       the clock timer: each second only when needed, else each minute
ipc.rs        control socket + client (`xiq volume up`, ...)
model.rs      BarModel: shared state to display (pure)

app/          orchestration
  mod.rs      AppState; event intake (MPRIS, volume, backlight, art, IPC)
  sources.rs  the services' fds in the main poll(); an ended one is dropped
  needs.rs    what the widgets on present monitors need; tick rate
  surface.rs  Kind/sid, Surf (buffers, frame pacing, damage), Out
  veil.rs     a surface shown fainter as a whole, by the compositor
  fold.rs     menus unrolling and rolling up; passing.rs: applets coming, going
  render.rs   surface creation, frames for every surface
  input.rs    pointer + the hover state machine
  control.rs  IPC command handling
  dock.rs     the dock of each monitor: its icons, how it comes and goes
  dock/       look.rs: its looks, and where everything is in each (pure);
              joined.rs: the one piece that it and the bar are;
              more.rs: what an app itself offers in its menu (its tray menu,
              Steam's games)
  previews.rs an app's windows, small beside its icon in the dock: when they
              come and go; previews/plan.rs: where everything is (pure)
  stand.rs    where the launcher, the picker and xlip (and the soundboard, as
              xlip) stand, and their looks
  wallpaper.rs  each monitor's wallpaper, and how the next one comes
  carousel.rs   the wallpaper picker; carousel/: its looks (pure)

  xlip/       the clips xic keeps of games (`xiq xlip`, or the launcher)
    mod.rs      its state and what each key and press does
    view.rs     the player, the timeline and the rest's places (pure)
    timeline.rs the strip with its parts, cuts and fades (pure); under it
                blocks.rs, lanes for text, zooms and music, and mixer.rs, one
                for the sound of each program
    pick.rs     the one thing that is picked, several.rs: or several parts;
                inspect.rs: what can be done to it, beside the player (pure)
    moving.rs   what is pulled on the strip: parts, cuts, how long two meet
    share.rs    how large a copy is to be (pure)
    tabs.rs     the bar over all of it, and the tools under the player (pure)
    render.rs   its surface; drag.rs: a clip dragged out or copied
    sounding.rs what of a clip goes to the soundboard: only what is heard
    wave.rs     sound alone, where a clip has pictures (pure)
  xsboard/    the soundboard (`xiq xsboard`, or the launcher)
    mod.rs      its state, its window and what each press does
    keys.rs     each sound's key, which xic hands to us; adding.rs: a new sound
    view.rs     where everything is (pure)
  standing.rs what xlip and the soundboard share: a panel that stands while the
              user works beside it; page.rs: what is drawn and pressed on one;
              files.rs: a list of the user's files to search and choose from

bar/          the notch bar and the classic ones
  notch.rs      geometry, scene builder, workspace indicator, droplet, hits
  full.rs       the classic bars: their frame and song (pure)
  along.rs      where the middle, the song and the sides are along one (pure)
  parts.rs      what is at a bar's sides and in its middle, as the user
                arranged it (pure)
  status.rs     draws those parts, and leaves out what has no room (pure)
  size.rs       how wide and high a bar is, and how large its icons are
  syspanel.rs   what the icons' popups show (pure); syspanel/equalizer.rs:
                the sound popup's curves, and changing one
  nowplaying.rs now-playing droplet panel (pure)
  calendar.rs   calendar droplet panel (pure)
  art.rs        album-art fetch (curl) + decode (zune) worker

launcher/     the app launcher
  fuzzy.rs    optimal-alignment fuzzy matching (DP), 0..1 quality
  calc.rs     calculator row (arithmetic parser)
  pins.rs     the apps pinned to its shelf, as a file

services/     talking to the system
  mod.rs        volume/backlight read, set, change events; command runner
  mpris.rs      native MPRIS over D-Bus (libdbus)
  arrival.rs    the ways a new wallpaper comes to the screen (pure);
                arrival/moves.rs: those in which the pictures move
  tray.rs       the tray's icons and their menus (StatusNotifierItem, DBusMenu)
  steam.rs      the games Steam has here, from its own files
  eq/           the equalizer: what a curve does to sound (pure), store.rs (the
                curves as a file), device.rs (has PipeWire play them)
  xlip/         clips: edit.rs (an edit -> ffmpeg's arguments), keep.rs (what
                the user's rules delete), voice.rs (how loud a track is where),
                sound.rs (waveforms, playing), pulled.rs (parts and cuts that
                are pulled), pasted.rs (copies that are only pasted),
                note.rs (an edit as a file), level.rs (joined clips made
                equally loud), beat.rs (where a song's beats are),
                store.rs, the worker running ffmpeg
  xsboard/      the soundboard: take.rs (a sound out of a file or a clip, as
                loud as the others), play.rs (playing them), who.rs (who hears
                the microphone), store.rs (the board as a file)
  compositor/   xic, niri + Hyprland backends (workspaces, focus)

ui/           the toolkit (pure, tested)
  anim.rs       springs + tweens
  scene/        scene graph, builder DSL, CPU renderer, damage diff
  render/       framebuffer, fonts, path rasterizer; quad.rs: a card turned in
                space; glow.rs: a picture's light

wl/           Wayland plumbing
  dispatch.rs   Dispatch impls: compositor events -> state changes
  shm.rs        wl_shm memfd/pool/buffer allocation
```

Pure layers (`ui/`, `bar/` panels, `launcher/` algorithms, `model.rs`) are
unit-tested with no compositor; integration layers are exercised end-to-end
by hand (launch + screenshot), with their decision logic factored out and
tested.

## Event sources (nothing polls)

One `poll()` waits on: the Wayland socket, the clock timer (`tick.rs`), the
compositor IPC socket, the session D-Bus (MPRIS `PropertiesChanged`,
`Seeked`, `NameOwnerChanged`), the album-art worker's wake pipe, `pactl
subscribe` (volume), the backlight's `actual_brightness` (sysfs notify,
`POLLPRI`) and the control socket. The playback position is extrapolated
locally between MPRIS events. Volume/brightness fall back to a 2 s poll only
where their event source is missing.

The bar's icons have a popup each: network, Bluetooth, sound and the machine.
There is one panel for them (`Kind::Sys`), as one shows at a time; it glides to
where the next hangs. `app/popups.rs` says which one is open: hovering an icon
opens it, a click keeps it (then it has the keyboard as a window does, and
Escape closes it), and so does what is typed or asked in it.

The machine's popup ends with icons to lock, log out, restart and shut down
(`config::POWER_ICONS`), done as the launcher does them. All but the lock take a
second click on the same icon (`PowerAction::ends`); the pointer going elsewhere
takes the first one back. No live check may click them: in a session nested in
another, a restart is one of the whole computer.

The popups (`bar/syspanel.rs`, `app/sys.rs`, `services/sys.rs`) cost
nothing while closed. Open, one reads stats straight from the kernel every
2 s (`/proc/stat`, `/proc/meminfo`, `statvfs`, sysfs battery,
`/proc/net/route`), and a worker thread looks at the slower sources, waking the
loop through a pipe. It waits for news rather than looking by the clock:
NetworkManager, BlueZ and the power profiles' daemon say over the system bus
when something changes (`services/sys/bus.rs`, told only of what is shown and
only of the properties that matter), and `pactl subscribe` says so of sound. A
burst of changes is one look (`services/sys/agenda.rs`). By the clock go
fedup's HTTP API (60 s), networks that merely got stronger, weaker or came into
sight (3 s in an open popup, 15 s for widgets and the icons of a bar that
shows: `Pace`), and everything if
there is no bus. What is asked of a service is not waited for: its answer, a
refusal too, is a reason to look again. The tests have services of their own on
a bus of their own (`services/sys/fakes.rs`, needs `dbus-daemon`).

A network never connected to before asks for its password in the panel
(`app/password.rs`), which has the keyboard to itself only while it is typed and
gives it back as soon as it is sent. It is kept as the lock keeps one
(`lock/secret.rs`) and goes to NetworkManager alone, which saves it. How it went
is heard (`services/sys/joining.rs`); what did not work is deleted again, or the
network would be a known one that is never asked about. The panel is as high
with the field, and on every page of networks, as without: else it could shrink
from under the pointer and close.

New Bluetooth devices are searched for only while the panel lists them
(`app/pairing.rs`): the adapter shares its time with whatever is connected. To
pair one xiq is BlueZ's agent for just that long (`services/sys/pairing.rs`),
and answers for the device that was clicked and no other. The panel stays open
meanwhile, as a code may be asked about at any moment, and has the keyboard
only for one that is typed here. An adapter that is not "pairable" forgets a
pairing as the device disconnects, so it is made so for as long as it takes. A
paired device is trusted: it may connect by itself.

While a fullscreen window has
the focus (`CompState::fullscreen`, told by xic only) widgets get none, no
sound is captured, nothing moves for show (`Needs::resting`), and the second
hand, rings and graphs step instead of gliding (`WData::still`). Its clicks go through that
worker too.

What moves by itself on the widgets (record, bars, meter, graphs, rings) is
redrawn on one shared beat of at most 30 a second (`WData::due`): each picture
has the compositor compose its monitor. Only what a click, a new track or the
clock's tick moves is drawn at the display's rate, and the heart while it beats. A surface's blur region
comes from `Surf::frost` alone, which also says when none is wanted: a hidden
panel left waiting for an exact region is drawn again at every refresh. Shapes
are filled only on the rows being repainted, into memory kept between them
(`path::fill_outline`): a turning record repaints the card behind it each time.
`cargo test --release bench_vinyl -- --ignored --nocapture` times its steps.

The night light (`services/nightlight.rs`) has its state in
`$XDG_STATE_HOME/xiq/nightlight.json`. On xic the compositor warms the displays
itself: xiq has it take what was saved as they first meet, and from then on
follows xic's `night-*` settings, whoever changes them. A locked xic drops what
it is asked for, so only a value that xic told anew counts as someone's change,
and after an unlock what xic does not have is asked for again. The hours and the
switch per monitor are offered only there. On other compositors it is one
`wlsunset` that xiq owns, with debounced restarts. Only that one is ever ended: another's,
as a host desktop's under a nested xiq, is left alone.

The equalizer (`services/eq/`, `app/equalizer.rs`) is a graph of filters in the
output's own converter: a node of PipeWire takes one as the property
`audioconvert.filter-graph.N` (without a number it does nothing), and the
outputs keep their latency. A filter sink of its own, as other equalizers are,
would make everything one turn of the sound server later, 21 ms and more: too
much for a game. PipeWire's filters forget what they heard whenever they are set
anew, which clicks, so each output has two chains of them: the one that is not
heard is set, settles, and is faded over to (`Chains`). A curve that is pulled
at is followed that way as fast as the fades go. Music is
played as loud with a curve as without, by the measure of streams and broadcasts
(`quieter`), so a curve that goes up is played a little quieter as a whole. The
loudest moments can still come out over what an output can play; those alone are
turned down behind the chains (`HOLD`), where they would be cut off. The curves
that come with xiq are published ones (`BUILT_IN` says which), fitted to eight
bands within 0.01 dB: a new one needs a source, and its numbers in the tests. Each output has its
own choice, kept with the user's curves in `$XDG_STATE_HOME/xiq/eq.json`; one
that comes back is set again. What an output plays stays when xiq ends. The
thread that does it talks to PipeWire's socket itself (`xic/pipewire`), and is
there and connected only while an output has a curve. The drawn curves are
PipeWire's own arithmetic, so what is seen is what is heard:
`xic/scripts/equalizer.sh` picks, draws and names curves in a nested session with
a sound server of its own, and measures what comes out of its speakers; run it
after a change here. `on_a_sound_server` does the same to the thread alone, on a
server the environment names. Neither is ever for the session's own.

Helper processes that would stay on their own (`pactl subscribe`,
`wlsunset`, the file index's `fd`) are tied to the bar with
`PR_SET_PDEATHSIG` (`services::dies_with_us`), so they end even when it is
killed. Apps and the lock screen are never tied: they must outlive it.

## Sleep and the lock (logind)

`app/idle.rs` locks before suspend, holding a delay inhibitor, and on
`loginctl lock-session`. The session is the one xiq's process is in, else
`XDG_SESSION_ID`'s, else the user's graphical one (`app/session.rs`): a user
unit is in none. With none, only the lock signal is missing. Under a nested
xic (`XIC_NESTED`) nothing of this starts: the host's session sleeps.

## A bar's settings

`scale::BarMon`, per monitor in `$XDG_STATE_HOME/xiq/bar.json`: style, size,
the parts at its sides, and what hangs from it. Its styles (`BAR_STYLES`) are
the notch and the classic bars of `bar/full.rs`; one of these can be in pieces
(`Laid::shapes`), and then the pointer goes between them and what opens under
it stands free below. `Out::bar_size` is what its
surface is set up for, and `Out::bar_edge` where. Settings → Bar changes them (`app/settings/bar.rs`; the parts are
dragged about in `arrange.rs`). Tests neither read nor write that file.

A classic bar may be at any edge (`BarMon::edge`; the notch is only at the top).
Its shape is worked out as at the top and turned (`full::turn`). At the bottom it
is the top one upside down; at a side its parts are stacked (`bar/upright.rs`):
the clock's hours stand over its minutes, levels stand up, and what only text
tells (the window's title, names beside icons) is left out. Panels come out of
its inner side: where that is, `Out::hang` tells, and `Out::panel_from` where a
panel is on the screen. `Out::free` is what the bar leaves of the screen. Moved,
the bar has its surface unmapped and set up afresh (`bar_moves`).

The clock and the date are parts of a classic bar, usually in its middle; the
notch has its own middle, where they stay (`Part::fits`), and shows what others
have in theirs at its right (`Parts::seen`), so the arrangement is there again
with another style. Whether they are shown is `BarMon::clock` and `date` for both.
The middle is centred on the screen and the sides make way for it; only a title in
it makes way for them (`bar/along.rs`). The song is left of the middle, or takes
its place where that is empty. The calendar opens under whichever of the two is
pointed at (`Laid::hours`).

The bar begins with xic's mark (`Part::Launcher`), which opens the launcher on
its monitor; it is moved and hidden as the other parts are.

The heart (`Part::Pulse`, `app/heart.rs`) is there where pulse is installed: the
beat and the colour of pulse (`bar/heart.rs`), from 50 beats a minute at rest to
180 with every thread busy. An open pulse tells of each beat as it begins (`xiq
heart`), so that the two beat together; while none is open its recorder says every
5 s how fast it goes, and without either it goes by the stats the bar takes anyway.
Nothing is asked for it. Only the bars that show it are drawn, at most every 16 ms
and only while a beat is felt, about half a second; between two nothing
wakes. Beside a fullscreen window and on a monitor that is off it does not move.
A click goes to the window of pulse (`pulse`, or `pulse · …` in hyq), or opens one in
the terminal that was chosen. Where a side has too little room it goes before the levels do.

The dock's size (`app/dock/size.rs`) is each monitor's own as well. Its heights
and widths are the bar's, so that the same choice has the two match; every
other measure of a look goes by the height, and by the icons' share of it.
Where nothing was chosen the bar and the dock are the curved ones, always there
and with their space reserved, and the launcher is in the middle
(`BarMon::default`, `DockSettings::usual`, `Panels::default`). A file from before
the bar's or the dock's could be chosen is read as what there was then.

A window that is clicked in the dock, its pictures, its menu or the launcher is
gone to with `Backend::go_to_window`: xic takes the pointer there. The wheel over
a dock's icon only gives the focus (`focus_window`), so that it can be turned on.

## Settings

One panel (`app/settings.rs`), whose pages are the rows of one table: `PAGES`,
each with what it is about (the sidebar's headings), its icon, the compositor it
is for and its module. A page says nothing of its size: it calls for groups and
rows on a `Ctx` (`settings/rows.rs`), which puts a card under each group, gives a
name the room that its controls leave and hides what is scrolled away. A row's
name is told as it is drawn, so the search (`settings/find.rs`) knows every row
of every page without a list of them: it lays the pages out unseen. Words that
are not on the row but that somebody may type go with it (`Ctx::also`).

xic's settings are xic's own list. `settings/known.rs` has what each is called
for a person, on which page and under which heading; one that is missing there is
on the Advanced page under xic's name, so a newer xic loses nothing. The control
comes from the shape that xic tells.

The Shortcuts page (`settings/shortcuts.rs`) has every key there is, in two
columns of small cards that it draws itself, and is where they are changed. `?`
goes there and back, as does the button beside the cross. On niri `?` shows its
own page of binds.

- What xic's keys do as it comes is xic's list (`../xic/shortcuts.txt`, read in
  `shortcuts/list.rs`), and what a key can do its other one
  (`../xic/actions.txt`). Tests there hold both against its keys, so what has a
  key is reckoned here (`shortcuts/keys.rs`, pure): xic's binds with the user's
  changes, the settings that say a key, the soundboard's sounds and the user's
  commands. A key is of one of them.
- Only what is different is kept, as xic's setting `binds` in `xic.json`; it is
  sent before the settings that say a key, as those are refused one that does
  something. What moves leaves its old key to the programs, and comes back to it
  by itself if the new one is taken while the old one is free.
- The next key is told by xic (`Backend::catch_key`): what does something already
  would never come as a key of the keyboard. A row of two keys asks for one after
  the other; one of ten digits changes by what is held with any of them.
- A key that is something else's is asked about: they swap, or that one has none.
  What lost its key is said at the top, and its row says "No key".
- What the user has keys start is in `commands.json` (`services/commands.rs`), an
  app by its desktop id. xic is told only `Mod+B=shell` and says when that is
  pressed (`AppState::shell_key`); it never hears what is started.
- With an xic from before `binds` the page shows the keys and changes none.

`xic/scripts/shortcuts.sh` goes through it nested, by real keys.

The Keyboard page (`settings/keyboard.rs`) has xic's `keyboard-layouts` as a
list of languages by the names people know, from xkeyboard-config's `evdev.lst`,
which is read as the panel opens and let go of as it closes. xic makes the
keymap and says so itself if none comes of it. In a nested xic the page says
that it changes nothing: the keys are then the host's.

The Clipboard page (`settings/copies.rs`) has xic's `copies…` settings. The
programs no copy is kept from are switches, one for each that is left out and
each that has a window as the page opens, so nobody has to know an app id.

The Default apps page (`settings/defaults.rs`) is for every compositor and has
nothing of xiq's own: `services/defaults.rs` reads and writes `mimeapps.list` and
`xdg-terminals.list` in the user's config folder, where `xdg-open`, GTK and
`xdg-terminal-exec` look too, and leaves the rest of them as it was. What can be
chosen for a kind is what names it as `MimeType`, and what names it as
`X-Xic-Opens`: an entry with the first is the default wherever nobody chose, and
files, which shows pictures, videos and PDFs, is not to be that. All that
starts a terminal asks there (`Places::terminal`): the launcher, the dock, a key
of the user's, the updates pill and `xiq terminal`, which is what xic's terminal
key runs; `xiq terminal pulse` starts that in it, the one beside xiq if there is
one there. `--app-id ID` before the command is handed to the terminal in the way its
entry says (`X-TerminalArgAppId`), and so is a `StartupWMClass` with a dot in it: by
that xic has the window of `copies` float. With none chosen it is `$TERMINAL`, then hyq, ghostty, foot, then any
that says it is one. What xiq starts gets it as `$TERMINAL`.
`xic/scripts/defaults.sh` goes through it nested, by real presses.

The Screens page on xic (`settings/screens.rs`) shows the screens where
`xdg-output` says they lie. A screen that is let go stands beside the nearest
other one, and what lost its neighbour comes along (`screens/place.rs`), so the
pointer always gets from each to the next. xic is told in its settings
`screens`, `modes`, `primary` and `workspaces`, by each screen's make, model and
serial (its `wl_output` description), with what was said of screens that are
away left in. niri's page is another one (`settings/monitors.rs`).

What sizes and rates a screen offers xic tells from version 14 of its protocol
on (`Backend::modes`); with an older one the page only says what it has. One
that is chosen (`screens/modes.rs`) is on trial for 15 s (`screens/trial.rs`):
xic has it, but it is not saved, and the one before is back unless the button is
pressed, which is only there once the screen really has it. The app holds the
trial, not the page, so that closing the panel or a dark screen changes nothing.

Tests lay out every page on each compositor: nothing may be cut short, lie under
a control or outside the panel.

## Desktop widgets

Click a panel's background (now playing, calendar) or the background of a
popup's section (stats, network, Bluetooth, audio, night light,
power) and it detaches into a desktop widget (`widgets/` draws them,
`app/widget.rs` hosts them). The card peels off: its fillets retract, its
top corners round, and it drops away (`Item::Card`). It then sits on the
Bottom layer, or the Top layer if you choose. Drag it anywhere. Layer
surfaces can't be moved by the compositor, so a drag changes the margins,
measured from the position the compositor confirmed through a
`wl_display.sync`. Right-click opens a menu: style (now playing), lock,
layer, position presets, back to the bar. State is kept in
`$XDG_STATE_HOME/xiq/widgets.json`, keyed by the output names the
compositor reports; a missing output falls back to the first connected
one. Data flows only while a widget needs it: 2 s samples feed the
graphs, the sys worker refreshes the network/BT/audio/power lists, and
`parec` on the default monitor drives the audio level meter.

## Coming and going

Nothing appears or goes in one step. Panels unroll from what they hang from, and
one over the whole screen fades (`Stand::comes`);
menus unroll from the point they were opened at (`app/fold.rs`); an applet put
on the desktop fades in, one taken off rises as it fades out
(`app/passing.rs`).

Where the compositor has `wp_alpha_modifier_v1`, a fade is its work: `Surf::veil`
sends a factor and `Surf::recommit` commits it without a new picture, so that a
large panel fades at every refresh without being drawn once more. Settings rises
by its margin alone, so it is drawn once. xic fades the blur behind it as well. Elsewhere Settings fades as it is drawn, and menus and
applets go at once. One on its way out keeps the picture it had, takes no input
(`Surf::let_through`), and is unmapped at the end. It is never made quite
invisible before that: a compositor may hold back the frame callbacks of what
cannot be seen.

## Rendering: partial redraws

Each frame is a display list (`Vec<Item>`). `scene::damage` diffs it against
the previous frame's list; only the union of the changed items' bounds is
cleared, redrawn (into a clipped `Buf`) and reported as `wl_surface.damage`.
`app::surface::Damage` tracks, per buffer slot, what changed while that slot
was not on screen (double buffering). Frames where the bar slides are full.
A test asserts partial == full redraw pixel-for-pixel.

Pictures (cards, their glow, a wallpaper arriving) and the shapes of panels may
cover the whole screen at every refresh. Those are drawn some rows at a time by up
to six threads, which live no longer than the frame (`ui/render/shared.rs`):
`Buf::in_strips` cuts the buffer, and what draws in one must do each row by
itself. Text stays on the main thread; its glyphs are kept for one.

## Control API

`xiq <command>` talks to the running bar over
`$XDG_RUNTIME_DIR/xiq-$WAYLAND_DISPLAY.sock` (one line in, one line out):
`volume up|down|set|mute|unmute|toggle-mute`, `brightness up|down|set`,
`media play-pause|play|pause|next|previous|seek`, `bar open|close|toggle`,
`launcher toggle|open|close|power|windows`, `night on|off|toggle`,
`pulse` (to the open one, or opens it), `window N` (to the one `xic windows` numbers so),
`heart` (what pulse says of a beat),
`status` (JSON). Meant for compositor keybinds.

## Scene graph (the core abstraction)

A retained tree of `Node`s. Containers lay out children; leaves draw.

- Containers: `Row`, `Column`, `Stack` (overlay), plus `Spacer` for flexible gaps.
- Leaves: `Rect` (fill/border/radius/shadow), `Text`, later `Icon`/`Image`.
- Every node carries a `Style` (colors, radius, border, padding, gap, opacity)
  and resolves to a hit-rect for input.

Layout is a two-pass measure/arrange (flex-like) producing positioned drawables.
The builder DSL is just functions returning `Node`:

```rust
Row::new()
    .gap(8)
    .child(Rect::new().w(4).h(16).bg(ACCENT).radius(2))
    .child(Text::new("xiq").size(14).color(FG))
    .spacer()
    .child(Text::dynamic(/* reads model */).size(14))
    .style(Style::bg(BG).radius(0))
```

## Renderer seam

```rust
trait Renderer {
    fn resize(&mut self, w: u32, h: u32);
    fn render(&mut self, root: &Node, size: Size) -> Frame; // Frame -> shm/dmabuf
}
```

- `CpuRenderer` (now): walks the tree, draws into a `render::fb` framebuffer
  (rounded rects, borders, shadows, AA text). Presents via `wl_shm`.
- `GpuRenderer` (milestone 2): wgpu pipeline; same scene tree, shaders for
  rounded rects/shadows/blur; presents via wayland-egl or dmabuf.

Swapping backends touches only `app.rs`/`shm.rs`, never the scene or DSL.

## One border, one accent

A line round something is `config::border`: a style and a width for the bar,
panels, dock, launcher, applets, notifications, xlip, the lock and, through the
`Backend` trait's `theme`, the windows. `chrome_deco()` has it for a surface,
`border::line()` for anything else. Its width is in the screen's pixels whatever
size the monitor's UI has. xic's settings for its ring are therefore not among
its pages, and ones an older xiq saved are not sent. An applet can only be
without the border, not have one of its own.

Three accents (`config/accents.rs`), and each says one thing wherever it is:

- `N::accent()`: what is chosen or on, and the button most come for.
- `N::level()`: how much there is of something: what is pulled, a level, how far a
  song is, what a sound looks like.
- `N::mark()`: what stands out: a star, a mark in a clip, what is new or waits, a
  hint of the shell's own.

How many are in use the user says (Settings, Theme, Accents): one, unless they choose more.
The first then stands in for those that are not, so that everything asks for the one it means and
needs no case of its own. Where one colour for two things would say less than a grey, it asks
`several()`; with one accent the shell looks as if there were no others. xic is told those in
use, the first one again for the rest.

Where things of a kind stand together (the CPU, the memory and the disk; received
and sent; volume and brightness; the settings' topics) they have one each, which says
no more than that. What the user is asked about or warned of is not a matter of
accents. They are frosted if the theme says so and are the monitor's own while it
takes its wallpaper's colours; `accent_solid()` is for working out other colours.

The other two are always a family of the first (`wallpaper::beside`), for one picked by
hand as for a wallpaper's: its neighbours on the colour wheel, one a bit lighter and one a
bit darker, and how far off they are the picture says. Colours picked from it far apart
clash, whatever picture they are from. None is ever between mustard and moss, which looks
dirty beside anything, and a yellow is always a light one.

The border style Blend (`border::BLEND`) runs through those in use, the first in the
middle, round windows as round the bar, dock and panels. xic gets three colours for it
(`ring-colours`); other compositors know two.

Text on them is `on_accent()`, `on_level()`, `on_mark()`. Any preview has a wallpaper's
with `XIQ_WALL=/a.jpg`, as many as `XIQ_ACCENTS=3` says, and the border's style by
`XIQ_LINE=3`.

When a wallpaper changes, `step_colours` turns them over as long as it arrives, and xic
is told that time (`colour-fade-ms`) with the colours, all three of each monitor among
them as they look on the bar (`accents::told`), for programs that ask xic (`desk/` is what
ours ask with). Both use the same curve (`Tween`'s sine,
xic's `fades/tint.rs`): change one, change the other. The border and shadow are in no display list, so that
`render` compares them itself (`Surf::redecorate`) and draws a surface anew
whose border is no longer the theme's. A new kind of surface with one goes in
the list there.

## The bar and the dock as one piece

A dock may be at any edge, the bar's own too. Where a bar that is one all along
its edge (Full, Curved) and the dock touch, they are one shape: the dock's curve
leads into the bar, and one line and one shadow go round both. They stay two
surfaces. Each paints its own part, split at a whole pixel at the bar's inner
side, and works its line and shadow out from the shapes of both
(`deco::Cache::beside`; the dock's `Open::solid` for the bar's side). So neither
paints what the other does, and nothing shows twice through a clear one. The bar
is told of the dock's part in `Out::joined`, which `join_dock` renews before
every frame, also while the dock or a hiding bar slides. Beside a bar in pieces
the dock is a piece of its own (`DockLook::off_the_edge`).
Where the two share an edge and both always stay, the bar's panels open past the
dock as cards (`Geom::past`); a dock that hides makes way for them instead.
`joined_tests.rs` compares the two surfaces with one that has it all, at every
edge; `xic/scripts/frame.sh` takes real pictures and looks for a seam.

## Blur reality (Wayland constraint)

A client cannot sample what's composited behind its surface. Frosted-glass
requires one of:
1. compositor blur hints (Hyprland `blur`, KDE; niri support varies), or
2. xiq rendering the wallpaper itself (a background layer surface) and blurring
   that copy — the Quickshell approach.

Plan: default to translucent-flat + shadow (cheap, works everywhere); treat true
blur as an opt-in per compositor backend.

Where the compositor offers `ext-background-effect` blur, the bar family (bar,
panels, notifications, dock, launcher, menus, settings) thins its background to
at most `BLUR_ALPHA` (85 %), draws secondary text stronger where that thinned
it (`MUTED_FROSTED`) and asks for blur behind its shapes (`config::bar_bg`,
"Frost when blurred" on the Theme page, on by default). A background already
thinner, and the clear look, stay as they are; so does everything without blur.

Text on a see-through background must read over any window or wallpaper: 4.5:1
for main text, 3:1 for secondary (`readable`). xic holds its blurred backdrop
to `blur-ceiling` of white (42 %), and xiq, told that setting, covers more or
strengthens secondary text only where the worst backdrop would still hide it;
without blur, or under a compositor with no such setting, the worst is white.
Text on a fill of its own (a track, a field, a tint on a tint) takes `fg_on`,
`dim_on` or `quiet_on` with those fills, which moves it towards white only as far
as it takes. Draw text in a colour of its own (`ERROR`, the accent) through `error_ink` or
`quiet_ink`. The clear look has no background and is left: its bar, dock and
applet text lies on whatever is there (its menus keep 75 % and do read).

## Input & surfaces (milestone 3+)

- `wl_seat` pointer/keyboard -> hit-test the scene tree -> hover/focus/press
  states feed `Style` variants; click handlers are part of the DSL.
- Multi-surface manager: bar (layer-shell, exclusive zone), popovers/modals
  (on-demand layer-shell surfaces), floating windows. This is how "floating
  stuff / hovers / modals" appear.

## Compositor backends (`src/services/compositor/`)

Data feeds the model, not the view. The backend is picked with no
configuration: xic if `xic_shell_v1` is among the Wayland globals, else by
`compositor::detect()` from the environment — `NIRI_SOCKET` → niri,
`HYPRLAND_INSTANCE_SIGNATURE` → Hyprland. All produce the neutral `CompState`
(`Workspace { id, idx, name, output, active, urgent }` + focused title) behind
the `Backend` trait, and expose one non-blocking fd that joins the main
`poll()` (Wayland + timerfd + IPC), so idle CPU stays ~0.

- xic: its own protocol (`../xic/protocols/xic-shell-v1.xml`, bindings
  generated from there) on xiq's one Wayland connection, which is the one xic
  trusts; no fd of its own. Window order by focus is kept here. Locking is
  asked of xic (`lock`), since a locker xiq started would not be trusted, and
  `locked` is what the suspend waits for. Logging out is its `quit`. The
  theme's border and background set its ring and the colour of its shadows
  (`xic/theme.rs`; see One border), sent again after a restart of either and after unlock. xic's
  live settings come over the same protocol and are pages of the settings
  panel (`app/settings/xic.rs`; see Settings). What was changed there is kept in `xic.json` (`xic/saved.rs`) and sent again like the theme,
  over which it wins.
- niri: one `$NIRI_SOCKET` connection in `"EventStream"` mode; full state is
  pushed up front, incremental events after. Actions (`FocusWorkspace` by id)
  use a short-lived second connection.
- Hyprland: `.socket2.sock` event lines trigger one re-query per drained batch
  of `j/workspaces`, `j/monitors`, `j/activewindow` on `.socket.sock`;
  `urgent>>` is resolved via `j/clients`. Actions: `dispatch workspace <id>`.

Each bar shows the workspaces whose `output` equals its `wl_output.name`.
Event parsing is pure and unit-tested against captured JSON.

While a game is played (xic's `quiet` event, its game mode) notifications
that are not critical are held (`app/notifs/quiet.rs`); afterwards one card
says how many there are and shows them. They are held in memory only: xiq
ending loses them.

Windows' titlebars are xic's, but for their titles and the marks on their
buttons (`app/titlebars.rs`). Those are drawn on a surface for each monitor that
is never shown: xic takes each bar's pieces from it (`titlebar_surface`).
`xic/scripts/windows.sh` handles windows by them, with the mouse, nested.

## Configuration

User configuration is Rust (`config.rs`, builder DSL + theme): type-checked,
zero runtime cost, change = recompile (decided 2026-11-24).

## Roadmap

1. ✅ Layer-shell bar renders (CPU), refactored into pure layers, 15 tests.
2. Scene graph + builder DSL, bar re-expressed through it, CPU `Renderer`.
3. `GpuRenderer` (wgpu) behind the same trait; animation/damage.
4. Input: hover/focus/click; popover + modal surfaces.
5. niri IPC -> real workspaces/title/focus in the model.
6. Hyprland backend; theme presets; wallpaper/blur.

## Performance notes

- Release profile: `opt-level=3`, `lto=fat`, `codegen-units=1`, `panic=abort`,
  `strip` -> ~630 KB binary, ~13 MB RSS on the CPU path.
- Idle: zero redraws (dirty flag); a clock tick is one small full redraw of a
  32px bar (sub-millisecond) — the earlier release->commit spin was a real bug,
  fixed by not marking dirty on buffer release.
- No per-frame allocation when nothing changed; clock string only reformatted
  when its value changes.
- GPU path will use surface damage for partial present; per-region CPU damage is
  deferred (negligible at 1 Hz) until it earns its complexity.

## The launcher, the wallpaper picker and xlip

Each stands where the user put it (`app/stand.rs`, `Place`: at one of the four
edges, joined to it or a little off, in the middle, or on the whole screen) and
has a look of its own; `Panels` holds that and is kept in `panels.json`. A
`Stand` says what follows from a place: the surface and its margins, what shows
while it unrolls, its shape, where it takes the pointer. Content is laid out
from the body's corner and knows nothing of the place but the room it has.

Apps are pinned to the launcher from the same menu as to the dock, or with
Ctrl+Shift+D (Ctrl+D is the dock's), each apart (`launcher/pins.rs`,
`launcher-pins.json`). They stand on a shelf between the field and the others.
In `Launcher::rows` the first `shelf` ones are on it, so a click, the menu and
the selection know nothing of it; `scroll` and `fits` are of those below. It
stays while something is typed, but what is selected then is the best of what is
found, for Enter. An app is not on it and among the others too, unless it is
searched for. It has at most half of the room (`view::Shelf`); pinned ones that
do not fit come first below it, and so do all where the launcher is only a field.

`Panels::power` has the icons to lock and to end the session at its bottom left:
the ones of the machine's popup (`syspanel::power_icons`), with the same second
click (`power_press`).

It grows as the first app is pinned, so rows can come under a pointer that
rests: one is selected only as the pointer moves on the screen
(`launcher_ptr_moved`). `xic/scripts/launcher.sh` pins, searches and opens an
app's menu nested, and looks that no picture is without the launcher meanwhile.

The picker's looks are in `app/carousel/`: `grid.rs`, the row of slices, and
`cards.rs`, where a look is a function from how many places a card is from the
chosen one to its four corners (`pose`). All follows from the sprung selection,
so a look has no animation of its own. A card is an `Item::Quad`
(`ui/render/quad.rs`); its middle is gone through quickly, and what a nearer one
hides (`over`) is not drawn, which is what makes a deck of them affordable:
`bench_glide` says what a frame costs. Behind the cards is the chosen one's
light (`glow.rs`), which passes into the next one's.

The large looks (`space.rs`: tunnel, galaxy, globe, video wall, spiral,
billboard) have a body of their own size and lean into the turn by how fast the
selection goes. The globe and the wall have the wallpapers on `Lines`, so up and
down go from one to the next. They show the chosen picture larger than its
thumbnail is: once it is about to come to rest the worker is asked for it at
1280 by 720 (`Job::Sharp`), and that comes up over the thumbnail. At a side of
the screen each look but the grid is the same drum.

The wallpapers are the pictures in one folder (not in those inside it), chosen
under Settings → Launcher & pickers (`app/settings/walls.rs`) and kept in
`wallpaper.json`; to begin with it is the first of `config::WALLPAPER_DIRS` that
has any. One without pictures is not taken: there would be nothing to pick or rotate.

A new wallpaper comes in one of the ways of `services/arrival.rs`. Many are only
the moment at which each point of the screen changes (`Field`): the worker works
it out once, and a frame looks up how far each point is, for the rows that move.
In the others the two pictures themselves break, bend or turn in space
(`arrival/moves.rs`): each frame is all of the screen, by several threads, and on
a very large screen what is under way is drawn half as large, but for its first
and last frames, in which it is slow enough to tell. `bench_arrival` says what
a frame costs (`XIQ_LARGE=1` for 2560 by 1600), `arrival_preview` shows them.
Picked in the picker, it comes out of its card.

## xlip

`app/xlip/view.rs` places everything for a tab (`Shape::on(screen, panels,
tab, tracks)`), the panel being as high for each: Clips (`gallery.rs`: starred
ones, then by day, small days sharing a row; a clip plays silently under a
resting pointer, which is `Glance`), Edit, and under the gear the settings
(`recorder.rs`: two columns, what is kept by itself, of games and of all sound,
and what is recorded when asked). A clip has 30, 60 or 120 pictures a second (`Source::rate`), and a copy no
more than that; the player shows 30 of any. A press, a key or a turn of the wheel over one thing is one
`deed`, and all it changes is one step of undo (`undo.rs`, kept while the panel
is open). What is dragged keeps to edges near it (`Panel::snapped`), never to
the one that moves.

The editor is one page: the player as large as it can be, and under it one
timeline (`timeline.rs`) with the strip, lanes for text, zooms and music, and one
for each program's sound. The player gives way only to more than four of those
(`Shape::sized`), and the lanes grow thinner before one is left out
(`Shape::stack`). One thing is picked at a time (`Pick`): a part, a cut, a text, a zoom,
a song, a track or a part of it, or the frame of the whole; or several parts, by
clicks with Ctrl or Shift held (`several.rs`), known by their places among all
parts, so a change that leaves more or fewer lets go of them. What is done to a
part asks `Panel::spans`, which has one or all of them. The column beside
the player shows what can be done to that and nothing else (`inspect.rs`), and
how large a copy is to be only when asked (`Panel::sharing`), as it is under the
clips (`share.rs`). So a new thing on the timeline is a `Pick`, a column for it,
and its hits; Escape lets go of the pick before it leaves the editor, and what
changes the clip under a pick (undo) has to clear it. After every press, motion,
release and key `AppState::picked` sees whether the player is to show the whole
picture now, for a frame, or what the copy will show.

What can be pulled on the strip is in `moving.rs`, and what that does to the
`Edit` in `services/xlip/pulled.rs`, which is pure. A part goes by its handle, or
by its pictures once it is picked, and changes places as it is let go, so that
the strip stays still under it. The knob where two parts meet, and the ends of
the shade beside it, say how long both are seen (`Edit::overlap`): from nothing
it becomes a fade, and to nothing a straight cut, but while it is held it is
still known what it was. The line of a split pulled away from its place cuts
that much out. Hits are looked through in order, so what is small comes before
what lies under it: knobs, edges, handles, then the strip.

The strip and the lanes show one `Span` of the clip, and `Roll`
(`app/xlip/span.rs`) takes that to where it is to be, gently or, under a hand,
at once. The wheel and two fingers go along it, with Ctrl closer to what is
under the pointer; so does the bar below, by its middle and its ends
(`app/xlip/nav.rs`). What plays is followed: it stands at 60% and the rest
glides on under it (`Roll::follow`). The user comes first: a view moved by hand
stays until what plays comes into it. Between two pictures what plays goes on by
itself (`glide`), or it would shake against a strip that moves at the screen's
rate. Everything drawn on the timeline keeps to places in the clip, not on the
strip: a picture (`app/xlip/reel.rs`) or a bar of sound stands for an even part
of it, half as long at each level closer, so that it slides along and is never
made anew. Until one is there a longer part's stands in for it: the strip is
never black.
Left and Right go one picture back and on, as `,` and `.` do, a second with
Shift; Home and End go to where the clip begins and ends, Page Up and Down a
view back and on, `+` and `-` closer and further, `z` to all of it and back, `[`
and `]` change the speed, `b` splits where one looks and Up and Down go from
edge to edge. A split is a cut of no length (`Cut::is_split`): it makes two
parts to be picked, can have a transition as any cut, and without one changes
nothing in the copy (`Edit::asked`). What the pointer is over is looked at
without going there (`app/xlip/blade.rs`, `Skim`), and what is done by a key is
done there (`Panel::looked_at`): always to the picture that is seen.
A part can have a speed
of its own (`Pace`), and a cut (`Cut`) a way for its two sides to meet:
`services/xlip/join.rs` makes ffmpeg's graph for that and says where in the clip
a moment of the edit is from. The player, the copy and the length shown all go
by the same pieces (`Edit::joined`). A transition takes at most 45% of the
shorter side, as each part may have one at either end.

What of the picture is seen is worked out in one place (`services/xlip/
frame.rs`, `Edit::seen`): a `Frame` for all of the clip, its shape among that,
and `Zoom`s, parts that go closer to a place and back. The same sums draw the
frame in the player, make the player's pictures and tell ffmpeg; its graph
works out each picture only where the frame moves. Everything there is in the
clip's own time, before cuts and speeds. While the frame or a zoom is picked the
player has the whole picture with the frame on it, else what the copy will show
(`Panel::to_play`). What comes and goes stands on a lane under the strip
(`app/xlip/blocks.rs`), whose `Sort` says what that is; the lane knows only
from where to where each is.

What is written on the picture is drawn by the shell (`services/xlip/title.rs`),
once for each size it is seen at: the player shows it over its picture
(`app/xlip/titling.rs`), and ffmpeg gets the same drawing as a picture in memory
(`Title`, a memfd that lives as long as the copy is being made) and only lays it
over the clip and fades it. So both look the same, whatever fonts ffmpeg knows.
Where it stands and how large it is are shares of the picture that is made, and
when it is there is in the clip's own time.

Music (`services/xlip/song.rs`, `app/xlip/music.rs`) begins at a moment of the
clip but goes on at its own speed over whatever is cut, slowed or joined, so
where it is heard is worked out in the time of what is made (`Course`, the
other way round from `Edit::place`). It is mixed in after the parts are put
together. Playing, each song is two more channels beside the tracks, so that its
volume, too, is heard at once. Songs are looked for in the Music and Downloads
folders when one is to be chosen, and only read; one can be heard there first,
by the same player (`Worker::listen`), so in place of the clip. Two may overlap: over just as
long as they do the one that ends goes and the other comes, as loud together as
one (`Edit::slopes`), which ffmpeg does and the lane draws.

A clip can be put together of several (`services/xlip/shots.rs`): its `Edit`
then has `Shot`s, parts of files one after the other, and everything else in it
is in the time of the whole, whose `Source` is `Edit::together`. A part goes
somewhere else, or comes twice, by putting the whole together anew
(`Edit::rebuild`), with all that is done to it going along; files that go on
where they were left become one again. Each part that is made is of one file.
A clip that is added comes with what was cut out of it, its speeds and its
texts, and fades in (`append_edited`).
ffmpeg reads only as much of each file as is seen, but opens all it is given at
once and keeps pictures of each, 6 MB apiece at 2560x1600: twelve took 2.7 GB.
So never give one program all of them. What is made of more than two files goes
in stretches (`stretch.rs`), each from the middle of a file to that of the next,
by one program after the other. Played, the next is started three seconds
early; for a copy they all write raw pictures to the one that encodes, which
reads the sound itself (`Edit::feeds`). That is about 0.6 GB for a copy and
0.4 GB for the player, however many files there are. For the same reason a
file's sound is never read along with its pictures: what is wanted of the one
early brings the other along, to wait in memory. The timeline's pictures and
waveforms are kept for each file, so nothing is made anew for a part that moves.

Clips that are joined are made equally loud (`level.rs`), unless that is
switched off: each file as a whole, by how loud its tracks that are on are
together. How loud they are is measured as the file is listened to for its
waveform, and is kept with the shot; what a copy still lacks is measured before
it is made. The player and a copy get it from the same graph (`Edit::track`).

What was recorded of sound alone (`~/Music/Recordings`) is among the clips and
edited as they are. Its `Source` has no size (`Source::is_sound`), and all that
differs goes by that: it looks like its wave (`Look::Wave`, `app/xlip/wave.rs`),
its player tells the time and has no pictures (`go_along`), a copy is an MP3 of
`Edit::sound_alone`, saved in `Recordings/Shared`, and what is about pictures is
neither offered nor done (`wave::needs_a_picture`). In the player are the two
seconds before and after where one is, to cut between two words. It is joined
with other sound only: under a video it goes as music. No rule is about it.
Each program is on a track of its own, as in a clip, but the file's first is all
of them together, for what plays only that: a song, the soundboard, the wave on
its card. `Source::mixed` says so, and `Source::stream` which of the file's
tracks one of ours is; never count them otherwise.

A song is also listened to for its beats (`beat.rs`), which are drawn on its
lane where they can be told apart, and which what is pulled keeps to where no
edge is near (`app/xlip/beats.rs`). The song goes on at its own pace: only what
comes before a cut says when that is heard, so the end of what is cut out keeps
to none. B pressed as it plays splits on the beat. A song that goes very fast is
often counted at half of that: `Song::beats` says how many are kept to.

What was done is written down as it changes, once the button is let go
(`Panel::keep_works`): a file for each clip and each project under
`~/.local/state/xiq/xlip` (`services/xlip/note.rs`), by a thread that is there
only meanwhile. So a new field of `Edit` goes into `Note`, too, and into
`Note::holds`: in tests every edit that is kept is read back and has to be the
same. A project is an edit of several clips, made as clips are added to one,
which stays as it was (`app/xlip/works.rs`). It goes by the path of its file,
which stands where a clip's path does: as a card, for what was done and can be
undone. What video that is about only `Panel::own` and `by_itself` say, so
never open `Panel::path` as one. Left with a single clip it ends, and what was
done is the clip's. A file that is gone is left out of what is shown, but not of
what is written (`Works::lacking`): its disk may be back tomorrow. Only what the
user changes in such a project is written over it. No rule deletes a clip that a
project needs, nor any at all while a project cannot be read (`Works::needed`).

A clip is never changed: what is done to it is an `Edit`, applied by ffmpeg to
a copy. Copied or dragged, that is only a file for whoever takes the link:
it lies in `~/.cache/xiq/pasted` and goes an hour after it was last copied, but
for the one on the clipboard (`pasted.rs`). Never put one among the user's files
unless they press Save: that makes it in `Videos/Clips/Shared`, or gives the
one just copied a second name there. A clip that many are heard in, or whose sound
is as it was recorded (PCM, which browsers do not play), is never shared
itself: a copy with the voices that are on is made, its pictures as they are if
nothing else is asked. Each `Voice` has a volume and `Part`s with their own,
faded into; ffmpeg and the player take it from the same description. Playing,
ffmpeg hands all tracks over side by side and xiq mixes them, so that a change
is heard at once; `pw-cat` plays that. Only files xic named (a date and time in the
name, `keep::ours`) are ever deleted by a rule, starred ones never, and a
rename keeps the time for that. A state file that cannot be read means no
rules. Closed, xlip has no thread and no process unless a copy is being made or
an edit written.
There is one player (`services/xlip/stage.rs`): whatever is asked for ends what
was, at once, though that has shown nothing yet, and what never began never
does. The timeline's pictures have a stage of their own (`film.rs`), with one
program for a row of them. Never start one for a picture or a sound past those: a drag asks a
thousand times a second, and one ffmpeg for each once filled the memory. A drag
along a clip that plays shows stills, and it plays on once let go. ffmpeg is
also the first to go should memory run out (`command`).
xlip stays open until Escape is pressed in it, while the user works in other
windows: it takes the keyboard on demand, and a key is its only while it has it
(`AppState::xlip_has_keys`), never because it is open. So nothing in it may
count on having the keyboard: the clipboard is set without
(`ext_data_control_v1`), and clips saved meanwhile are listed as they come
(`xlip_refresh`). It makes way (`Panel::away`) for the launcher, the wallpaper
picker and the settings on its monitor, and for what a clip is dragged onto,
and comes back after. During a drag xic leaves the keyboard with the panel: the
window under it would else be told of the clipboard in the middle of the drag,
at which foot crashes.

What the keys do is on a page of its own (`app/xlip/keys.rs`), shown by `?` and
the button beside the gear. A key that is added goes into its table, too: a test
presses each that is named there and wants to see something change.

A copy's exact size (`share.rs`) is stepped or typed after a press on it, which
takes the keys (`Panel::typing`); without that press digits set it too.
The words on xic's panel that asks what to record are `app/titles.rs`'s, as
Alt+Tab's titles are; which and where is xic's to say (`choice`, `label`).
What xic records (`xic_shell_v1` version 10) is told by `app/recording.rs`: a
red dot and the time beside the clock on every monitor, though the clock is
switched off or would tuck away. A press there ends it before the bar has slid
open too, and the open bar has "Stop recording" in the same place.
A recording left by a recorder that is gone (`*.recording`, not locked) is made
a clip as the folder is listed. `xic/scripts/xlip.sh` goes through all of it
nested; run it after a change here.

## The soundboard

`app/xsboard/` is a window as xlip is (`app/standing.rs`): it stays while the
user works beside it. The sounds are kept in `~/.local/state/xiq/xsboard`, each
as a WAV file of its own beside `board.json`, so the file one came from may go.

A sound is to be heard as if it came from the microphone, with nothing chosen
anywhere. So there is no made-up microphone: the player's stream has no speakers
to go to, and is linked to each program that is linked to a microphone already
(`services/xsboard/who.rs` reads that out of `pw-dump`). Several streams into
one input are mixed by PipeWire, so the voice goes on beside it. While something
is heard it is looked twice a second who came or left, and with nobody left the
player ends. A player waits for its first link, so that nothing of the start is
lost. The user hears it by a second stream with a volume of its own. Both take
their sounds from one thread each, that is there only while something is heard.

The keys are xic's to give: its setting `shell-keys` is what the board's file
says, and a key pressed comes as an event of `xic_shell_v1` (`key`), wherever
the user is. A new key is kept on the board only once xic took it.

What is taken out of a clip, by the button and `K` in xlip or from the list of
files, is what is heard in its copy: `Edit::sound_alone` is the same graph
without the pictures. With something picked it is only of that
(`app/xlip/sounding.rs`). xlip makes way for the board, and is back once that is
closed.

`xic/scripts/xsboard.sh` goes through it nested, with a sound server of its own
whose speakers and microphone are made up, on which it also has xic record
sound; run it after a change here. Never try
it on the session's own sound server: whoever listens to the microphone then
would hear it.
