# xic behaviour spec

What xic does, taken from the user's niri setup on 2026-12-01 (in the fedup
repo: `dotfiles/niri/config.kdl`, `hosts/*.kdl`, `autofull.py`, `ws-move.py`,
`ws-pin.py`, `output-pin.py`). The goal: the same desktop, with everything
the Python scripts do built in, and a better workspace model. This file is
the M2 layout spec and the default `config.rs`.

## Workspaces

- **Fixed, declared workspaces.** No dynamic workspaces and no spare empty
  one at the end. The config lists them (today: "1".."10").
- **Any number on any monitor, including none.** Each workspace is assigned
  to a monitor by identity (make/model/serial, never the connector name,
  which renumbers). Today: 1–5 on the laptop panel, 6–10 on the ASUS.
- **Or on no monitor until they are opened,** with the setting
  `free-workspaces`, which is off unless chosen. An empty workspace then opens
  on the monitor with the focus, whichever that is, by a key, a click or a
  column moved to it. One that is shown or has windows, minimized ones too,
  stays on its monitor: `Mod+<n>` goes there. The wheel goes past those that
  are open elsewhere, and a monitor with nothing to show takes the first that is
  free. An unplugged monitor's come back to it. A session in which nothing was
  opened yet begins with 1, 2 and so on. Switched on later, everything that is
  open stays where it is; switched off, each goes back to its own monitor.
- **Empty workspaces still exist** (so `Mod+7` always works) but the bar
  only shows them if xiq decides to.
- **When a monitor is missing,** its workspaces live on a connected monitor
  and go home when it comes back, with their windows: on one that the config
  does not know, if there is one, so that any monitor plugged in has some, else
  on the primary. Two missing and two unknown: each stands in for one.
- **Moving a workspace to another monitor** is a built-in action (replaces
  `ws-move.py`). `Mod+<n>` focuses workspace n wherever it lives, moving
  keyboard focus to that monitor.
- Workspace switching is instant (no animation; the user turned niri's off).

## The strip (per workspace)

- Columns on a horizontal strip, windows stacked inside a column.
- Gaps 8, default column width ½, presets ⅓ · ½ · ⅔ · full (`Mod+R` cycles),
  `Mod+-` / `Mod+=` change width by 10%.
- **Auto-full (replaces `autofull.py`):**
  - A workspace with a single column shows it full width, one window or a
    stack of them.
  - When a second column comes, windows that were full only because theirs was
    alone go back to the default width **in the same layout step as the new
    window appears**: no scroll-then-jump, so the old "prepare" hack is gone.
  - Widths the user set themselves are left alone.
  - **Pin full width (`Mod+F`):** a pinned window stays full when others open.
    Un-pinning returns it to ½ with its left neighbour scrolled into view;
    focus never moves.
- **No wasted space (replaces `refit_after_close`):** if all columns of a
  workspace fit on screen, the view shows them all, left-aligned, never with
  blank space beside them while columns hide off-screen. Checked as a layout
  invariant.
- Focus follows the mouse, but **hovering never scrolls the strip** (niri's
  `max-scroll-amount="0%"`), with one exception: a window that is fullscreen
  or pinned to full width (`Mod+F`) scrolls wholly into view whenever it gets the
  focus, also from the mouse.
- A panel over the windows that one works beside (a layer surface on the
  overlay layer with the keyboard on demand, as xlip) has the keyboard as it
  opens, or as it becomes one, as a popup of the bar's that is pinned. From then
  on it is turned to as a window is: with the mouse, a click, or away from it
  with a key or a window that opens. One that closes gives it back to the panel
  that had it before, unless the user turned to something else since. What takes
  the keyboard on demand on the other layers, as a widget, gets it of a click
  alone.
- View scrolling: a stiff spring (niri: damping 1.0, stiffness 2500), fast
  and without overshoot.

## Floating windows

- A float lies above the strip and does not scroll with it; focusing or
  clicking one raises it. It is not counted by auto-full or "no wasted space".
- A window that names a parent, its own app's or one another app handed it as
  to a portal's file chooser, or takes only one size, floats by itself,
  centred on its parent at its own size, or the largest that fits the screen if
  its app takes one. It stays centred when it, its parent or the screen changes
  size, until it is moved or sized by hand. Closed, it gives the parent the
  focus back. A window asking for fullscreen never does.
- Mod+V puts a window back next to where it left the strip; floating again, it
  has its old place and size.
- With a float focused, Mod+H/J/K/L go among floats by direction (floats on one
  spot are gone through one by one; where there is none, H/L go to the next
  monitor and J/K to the next workspace), Mod+Shift+H/J/K/L move it (J/K at the
  edge of the screen on to the next workspace, at the same place), Mod+R and
  Mod+-/= change its width, and Mod+Shift+1..0 take it to a workspace. Mod+F has
  it fill the screen as a column pinned to full width does, and again gives it
  its own place and size back.
- The setting `new-windows` says what a window opens as that is none of these
  and that no rule speaks of: `tile`, or `float`, which has it in the middle
  of the screen at the size it wants, each a little off the one in that place
  before it. One that opens fullscreen then floats once it stops.
  `workspace-windows` says it of single workspaces (`3@float; 5@tile`), which
  the others and `new-windows` then do not reach. xiq has the one on its
  settings' Windows page, and an icon on each bar that turns the workspace it
  shows; Mod+V changes a single window as ever.
- A workspace that turns from tiles to floats has its tiles float where they
  lie and as large. One the strip had scrolled out of sight comes in to the
  side it was at, beneath the others; one pinned to full width stays maximized;
  one that covers the screen floats once it stops, one minimized as it comes
  back.
- One that turns from floats to tiles has its floats tiled: those that were
  tiles go back beside the neighbours and at the width they had, the others
  follow in the order they were opened.
- Neither reaches those a rule or their own kind (dialogs, a fixed size) makes
  the other, nor the scratchpad's.
- On a workspace of floats Mod and an arrow place the focused window, which
  stays a float: ↑ on all of the work area, ←/→ on that half of it, ↓ where it
  lay before. Mod+H/J/K/L go among the windows there as ever, and so do the
  arrows with a fullscreen window focused.
- A float stays in reach on its monitor; on a monitor of another size it is
  brought wholly inside.
- Under the fullscreen window that has the focus floats are not seen, its own
  dialogs apart.

## Window rules

- A rule names windows by app id and title (the whole, or with `*` for any
  text), whether they are dialogs and whether they are X11's. All it names must
  hold. It sets: floating or tiled, a float's size and place, the workspace or
  monitor, fullscreen, opacity, no focus on opening, being kept from screen
  shares, not being remembered for the next start, and having no titlebar. Of
  two that set the same, the later wins.
- Rules are looked up as a window opens, and once more for an app id or title
  that comes only after that. What is done with a window afterwards stands.
- A float a rule gives no place is in the middle as a dialog is, and stays
  there until it is moved or sized by hand.
- A window opened on another workspace or monitor does not take the user there.
  One opened without focus has it anyway where it is alone.
- Kept from shares, a window is solid black in screen shares and screenshots,
  and its popups are not in them: black shows the one sharing that something is
  there, and gives away nothing of what lies beneath. The screenshot picker
  shows it black as well, as it will be saved.
- `xic windows` lists each window's app id and title, the monitor it is on, its
  program's process and the rules that matched, numbered from 1 as in
  `config/rules.rs`, and says which are games. pulse finds the monitor it is on
  by it, and has the accent that one has.
- Shipped: picture-in-picture floats in the bottom right corner without focus;
  file pickers, calculators, what was copied (`xic.copies`) and a picture that is
  drawn on (`xic.shots`) float. So does the window `wl-copy` opens for a moment to have the focus: no other moves as
  something is copied.

## Games

- A window is a game where a rule says so; where no rule says either way, where
  it or one of its subsurfaces says it shows one (`content-type-v1`). A video
  or a browser says neither.
- A rule can say a window is a game, or that it is not, whatever it says.
- Shipped as games: `gamescope`, and Steam's `steam_app_` ids.
- `xic frames` lists the games in sight by app id and title, each with when its
  newest thousand frames were shown: the time of the last, and how long each
  came after the one before (0 for the first once it is in sight again), with
  how many the game drew for it where that is more than one. pulse shows a
  game's rate and its stutters by it.

### Game mode

- On while a game is fullscreen and has the focus. A game in a window, or a
  fullscreen video or browser, changes nothing.
- It stays on for 3 s after the focus left the game, so a glance elsewhere
  switches nothing; it ends at once when the game is closed.
- While on:
  - The shell is told to keep notifications quiet: xiq holds them back and
    afterwards shows a card with their number, whose button shows them;
    critical ones still show.
  - The night light is off, gliding there and back. A display that shows a
    game takes the change in one step along with the game's own picture (by
    itself only where the game draws nothing for half a second).
  - No build is started beside another (the cargo wrapper in fedup's dotfiles;
    without a game, four at once). A build that runs is neither
    stopped nor slowed.
- `game-mode` turns all of it off; `game-notifications`, `game-night-light`
  and `game-builds` each their part. All four start on.
- Nothing is kept: xic ending, by a crash too, leaves all as it was. xiq
  ending loses the notifications it held.
- Switching costs the game no frame.

## Clips

- With `clips` on (off from the start), the last 30 s of a fullscreen game with
  the focus are kept in memory: the monitor's picture as it is captured, in its
  own size, 60 pictures a second, 30 or 120 (`clip-rate`), H.264 at 60 Mbit/s.
- The save key writes them to `~/Videos/Clips` as an MP4 named after the game
  and the time, and says so, also while notifications are quiet.
- Choosing a key for clips in xlip switches them on.
- `clip-key` is `none`, or any key that does nothing in xic, as it comes or as
  the user changed it (Keys of the user's own): one that types needs Mod, Ctrl
  or Alt with it, one that does not (F9, Insert) can stand alone, and so can
  those of the number pad (`Num5`), whose signs are on the rest of the keyboard
  too. The key is not the game's while clips are on.
- Another window in front, or a locked screen: nothing new is kept, and what
  was can still be saved. The game closed: all is let go of.
- What plays meanwhile is kept with it, each program's sound on a track of its
  name: the game's first, then up to six others', and "Others" for the rest.
  `clip-sound` is `all`, `game` or `off`. The microphone is recorded only with
  `clip-microphone` on (off from the start), on its own track. The file holds
  them all; which are heard in a copy, and how loud, is chosen in xlip.
- A program started or ended meanwhile has silence where it did not play.
  Listening keeps nobody who plays waiting, and without a sound server the
  clip has no sound.
- `clip-seconds` (10 to 120), `clip-megabits` (10 to 100) and `clip-rate` (30,
  60 or 120) hold from the next game on. A screen too large for 120 in H.264 (4K) has
  60, and never more pictures than it shows.
- Asked for with nothing kept, a message says why.

## Sound alone

- With `sound-clips` on (off from the start), the last `clip-seconds` of all
  sound are kept in memory all the time: with a game or none, behind the lock
  too. `sound-key` (Mod+Shift+A, or any key as `clip-key` is) saves them up to
  the press; choosing one in xlip switches it on.
- The record key's panel has a tile for it as well: all that is heard is then
  recorded until that ends as other recordings do, only not by the lock.
- Each program is on a track of its name, up to six and "Others" for the rest,
  and the microphone on its own, only with `sound-microphone` on. That one is
  apart from clips' as it would always listen, and some headsets sound worse
  while their microphone is open. Before them is a track of all together, which
  is what other players play; with one program there is only that, by its name.
- It is an M4A file in `~/Music/Recordings`, named by the time, where xlip has
  it to edit, each program for itself, or to put under a video. A recording
  that is cut short is kept up to the last second, and one ends by itself after
  twelve hours or with the disk nearly full.
- What is saved begins with the first sound there is. Without any nothing is
  saved, and a message says so. No sound server, or a new one: it is tried
  again every five seconds.
- While nothing plays, nothing runs.

## Keys of the shell's own

- `shell-keys` names keys, each as `clip-key` can be, that are the shell's
  wherever the user is: pressed, no window gets them and the shell is told
  (`xic_shell_v1.key`). A game keeps the pointer meanwhile. xiq has the keys of
  its soundboard there.
- A key that is xic's, or one of the clips', stays that. None are the shell's
  behind the lock.

## Keys of the user's own

- `binds` has what keys do instead of the table under Keybindings, and only
  that: `Mod+X=close Mod+Q=none`. What is not in it stays, so a new bind of
  xic's reaches everyone who has nothing else on its key. `none` for all of it
  is no change.
- A key is written as `clip-key` is, and can be one that xic uses, the media
  keys and Print among them. It is a place on the keyboard: the name is what a
  US keyboard has there, whatever the language.
- What a key can do has a name (`input/bindings/named.rs`; `xic set binds`
  with one that is not says them all). `none` gives the key up: programs get
  it, or a setting such as `clip-key` can have it. `shell` has the shell told of it
  (`xic_shell_v1.key`), for whatever the shell has it for. A command cannot be
  named: xic runs only its own.
- One key does one thing: the user's change goes before `clip-key`, `sound-key`,
  `record-key` and `shell-keys`, and those before a bind of xic's that was given
  up. They are refused a key that does something.
- Not to be changed: Ctrl+Alt+Backspace, Ctrl+Alt+F1–F12, what the mouse does
  with Mod held, the keys that count while Alt+Tab chooses or in the overview,
  and which modifier Mod is. Alt+Tab can be given up or do something else, but
  no other key starts it: it ends as Alt is let go of.
- Behind the lock a key does what it could do there anyway (sound, brightness,
  music, lock, the next language), whichever it is.
- For a settings page that asks for a key, the shell can have the next one told
  instead of done, with what it does now (`xic_shell_v1.catch_key`, 17): one
  key, for ten seconds at most, never behind the lock. Esc alone ends it, and so
  no shortcut can be changed to it.

## Sharing the screen

- An app that wants to share the screen has the user asked with the panel a
  recording has, "What do you want to share with Discord?", or without a name
  where the desktop portal does not know the app: live pictures of each monitor
  and of the windows, those used last first and those on other workspaces too,
  or only of the kind the app takes. It is told of nothing but what is picked,
  and of nothing at all if the user leaves the panel.
- Nothing is marked as the panel opens: Enter shares only what the user went to
  with an arrow key or the pointer, so none typed elsewhere shares anything. A
  window picked is not gone to: whoever is in a call stays in it.
- A window is shared alone, whatever is in front of it, in its own size. Where
  it takes another, viewers get that; while it is dragged, once it is let go.
- Out of sight, on another workspace, it is told to draw 30 times a second.
- Its pictures stand still while the screen is locked, and while it lies in the
  scratchpad. The share ends as the window closes.
- A window kept from shares can be picked, and is black.
- One question at a time: another app's waits for the answer to the first, and
  an app that asks again meanwhile is told no. While the screen is locked, all are.

## Recording anything

- The record key (`record-key`, any key as `clip-key` is) opens a
  panel that asks what to record, with live pictures: each monitor, "Select an
  area", and the windows, those used last first and those on other workspaces
  too. A click takes one, as do the arrow keys and Enter; Esc, the key again,
  another button or a click beside the panel leaves. Windows that come or go
  meanwhile do so on the panel. A window taken is gone to. Shares do not
  show the panel.
- For an area the picture then stands still, as for a screenshot, and a line
  on it says what to do: a drag takes an area, a click a window.
- It asks every time, with a fullscreen game in front too. A game has no bar to
  show the red dot in: a message says which key ends it.
- A message says when it is saved, or why it is not, over a game too. xic's
  messages go by themselves after 3 s.
- The key again ends it, as does a click on the red dot the bar shows beside
  the clock with the time so far; so do the window closing and a locked screen.
- A window is recorded alone, whatever is in front of it, in the size it had: if
  it takes another, it is fitted into that, black around it. The pointer is in
  the picture. What is hidden from shares is black.
- It lies in `~/Videos/Clips` with the clips, at `clip-megabits` for a whole
  monitor and less for a part, at `clip-rate`, with sound as clips have it. Of a screen or an
  area all sounds are on, of a window or a game its own alone.
- It is written as it goes: at worst its last second is lost to a crash. It ends
  by itself after 12 hours, or with less than 1 GiB free on the disk. A message
  says so before that: with room for less than ten minutes more, and again with
  less than two. A clip that is saved says it too.

## Scratchpad

- A window sent to the scratchpad is on no workspace: unseen, suspended and
  asked for no frames, unless the pinned preview shows it. Closing and
  asking for attention still reach it.
- Mod+S brings the next one as a float in the middle of the focused monitor, at
  the size it had as a float. With one in sight it turns to that one, and with
  it focused sends it off again, to the back of the queue: several take turns.
  With all of them in sight elsewhere, it brings one here.
- Mod+V on one puts it on the strip, and it is the scratchpad's no more.

## Minimized windows

- A minimized window is on no workspace, unseen and suspended like one of the
  scratchpad, and what it left goes to its neighbours. A fullscreen one is not
  minimized.
- It has a card in Alt+Tab, and is among its app's windows in xiq's dock, where
  each app has one icon: a click on that goes to the app, and with the app
  focused to a window of it that is minimized. Turning to it there, or its
  asking to be activated, brings it back to its workspace and its place there:
  a tile beside the neighbours it had and as wide, a float where it lay.
- After a restart it is open again in that place.

## Titlebars

- Off as shipped (`titlebars`). On, every window whose client draws none itself
  has a bar over it, 32 high, in xiq's colours: its icon and title on the left, and on the right what
  minimizes, maximizes and closes it. Without the focus they are fainter.
- The bar is part of the window's place: a tile's client draws that much less,
  a float is that much higher than what its client draws. The border, the
  shadow and the round corners are the whole window's, bar and all: the bar
  lies inside the border and has its corners. Switched while windows are open,
  it goes for them at once.
- Dragging the bar carries the window as `Mod` with the left button does, to a
  monitor's edges too. A double click maximizes, as `Mod+F` has it, and so does
  the button; on a window that is maximized both give it its size back.
- A button acts once it is let go of with the pointer still on it. A bar too
  narrow for all three has the one that closes alone, or none.
- No bar: a fullscreen window, picture-in-picture, the window of `wl-copy`, and
  any a rule leaves without.
- Whether a client draws its own it says by `xdg-decoration`: one that makes no
  such object does (GTK's), and so does one that asks to (Chromium's), which is
  told that it may. Every other leaves it to xic, until it says otherwise. A
  rule's `titlebar` counts for more. A bar is as see-through as the opacity
  settings and rules make its window. With `titlebars` off all are asked to draw
  none.
- What shows a window alone is without its bar: Alt+Tab's cards, the pinned
  preview, a screenshot, share or recording of it. A share of the screen has
  the bar of a window kept from shares, without its title.
- xiq draws the titles and the marks on a surface of its own which xic never
  shows but takes the pieces from (`titlebar_surface`); the rest xic draws.
  Without xiq the bars are plain and work.

## Dragging with the mouse

- **Mod+right drag on a tile resizes it:** its column's width by the side
  nearest the pointer, and in a stack its height by the edge nearest, taking
  from the window beyond that edge (the only edge with one in the first and
  last row). The other side stays where it is, except where the strip ends:
  there it moves, rather than leave a blank. A width so chosen is the
  user's, as with `Mod+-`; a stack keeps its rows' proportions.
- **Mod+left drag on a tile carries it:** it lifts out of the strip, keeps
  its size and follows the pointer, a touch see-through, while a hint under
  it shows where it would land: a column of its own between two (a bar), or,
  over the middle half of a column, above or below a window in it (the very
  place it would have, tinted and outlined). It lands there on release,
  on whichever monitor, in a column as wide as the one it left. Mod+V during
  the drag keeps it floating instead. At a monitor's left or right side the
  strip shows one column more every half second.
- Where windows float (see Floating windows) a tile, as one put back with Mod+V,
  is not carried: it comes loose at the size it has as a float, maximized or
  not, and is one from then on. Esc puts it back as it was.
- **Borders:** beside a window, up to 8 px from it, the pointer has the shape
  that resizes, and the left button drags the side it is by there, or both by a
  corner. Between two windows the nearer has it; a float has its own over what
  lies beneath. What a client draws is never taken from it. None for a side
  that cannot be moved: a lone tile's top and bottom, a window of one size, a
  fullscreen one.
- **Floats:** Mod+left drag moves one with the pointer, also to another
  monitor; Mod+V meanwhile ends the drag and puts it back in the strip. Mod+right drag sizes it by the side or corner nearest the pointer
  (by thirds; the nearest corner from the middle), the far side staying put,
  within the client's limits; an app that takes less than asked, as a
  terminal of whole cells does, leaves the far side put too. One that makes
  itself another size meanwhile keeps it, but for a side being dragged, which
  stays the pointer's.
- **Let go of at an edge of a monitor** a window takes that part of it: at the
  top all of the work area, as `Mod+F` has it, at the left or right side that
  half; the hint shows it. A tile becomes a column of its own, full width where
  it was, or half as wide and scrolled to lie on that side. A strip shorter
  than the screen is then at its right side, and the next window opens in the
  blank left of it, until the strip fills the screen again. A float stays one
  above the strip, is told it is tiled, and keeps that part on whatever monitor
  it goes to; pulled off again it has its own size, under the pointer. A tile
  kept at a side still scrolls the strip there every half second.
- An app's own title bar and borders (`xdg_toplevel.move` and `.resize`) do
  the same while the button they were pressed with is down: a move carries a
  tile or moves a float, a border resizes by that edge. The app loses the
  pointer for as long, and does not hear the release.
  What a floating window draws around itself and takes input on (GTK's
  borders lie on its shadow) is the window's too; around a tile it is not.
- A double Mod+right click gives the default size back: the default width and
  even rows for a tile, a float's first size about its middle.
- A click without a drag only focuses. Nothing else scrolls the strip.
- The client sees neither the press nor the motion, and is asked for one size
  at a time. Esc, the window closing or going fullscreen, and locking end a
  drag; a carried window goes back where it was, and the strip is scrolled as
  it was. It works through a game's pointer lock.

## Overview

Mod+Tab (and four fingers up) draws the focused monitor's workspaces small,
one above another: those with windows, the focused one and, if that has
windows, one empty one to drop on (the next under the last, or else over the
first). The rows keep to what xiq's bar and dock leave, centred in it, as
they showed when it opened; a hidden one takes no room, and one that shows or
hides meanwhile moves nothing. Each is drawn with its strip as it is, over
the dimmed wallpaper; windows stay live and keep their sizes. How small
depends on what there is to show: with one workspace in use and a narrow
strip they are drawn large (a row at most 0.7 of the height the bar and dock
leave), with more workspaces or wider strips smaller (at least 0.3 of it),
and past that the rows scroll. Each lies on its own soft panel with a line
around it, the current one's wider and in the focus ring's colour. As windows
come and go a row and its panel glide to their new middle, and they stay
where they are while one is carried. Desktop applets,
what the bottom and background layers hold short of the whole monitor, fade
out as it opens and get no pointer while it shows; the wallpaper stays,
dimmed. Tiles stay visibly apart, and a window being carried is lifted a
little with a shadow, its landing place marked. The same keys, Esc or a
click on empty space leave. So does Esc with a button held on a window that
has not moved: nothing is carried yet. A click on a window focuses it and
leaves. H/L and ←/→ focus columns, J/K and ↓/↑ go up and down a column and
on to the next workspace, Enter leaves where the focus is, and the wheel
brings another workspace to the middle. Left drag (with or without Mod)
carries a window, small, under the pointer to another place, strip or
workspace; a float stays one. Dropped on no workspace it goes back, as it
does if the overview closes first. Meanwhile no app on that monitor gets
keys, clicks or the pointer; bars and other layers work as ever, and on
another monitor, once the pointer or the focus is there, so do apps and
keys. Four fingers up while it closes turn it round where it is, and closing
it some other way ends their say. Print picks a region or the monitor over
it, no window. Opening a terminal, the launcher or a picker, Alt+Tab and
locking close it first; the overview never opens on a locked screen. A
fullscreen window is drawn small like any other, with the bar shown; on
leaving it covers the monitor as before. Once it
rests, the focused monitor's windows carry their app's icon and title on a dark
strip inside their lower edge, drawn by xiq (`xic_shell_v1` 7; an older shell
draws none); no strip on a window under 68 px wide or one a float above it
covers there, and none while anything moves. They lie under the bar, the other
layers and what is carried. Shares and screenshots leave them out while a window
hidden from them has one, as with Alt+Tab's cards.

## Pinned preview

Mod+P pins a small live picture of the focused window in a corner of the
monitor, on every workspace; pressed again on that window, it lets it go. One
at a time: on another window it takes that one instead. It stays with its
window in the scratchpad, where a click on it brings the window.

- It is the window's shape, in a box a fifth of the monitor's width and
  height, 16 px in from a corner of what bar and dock leave; bottom right at
  first. Over windows and the top layer, under the overlay layer (launcher,
  notifications) and popups. Its title lies on it, as on the overview's rows,
  where it is 60 px wide or more.
- A click goes to the window. A drag takes it to the nearest corner of the
  monitor it is let go on, and it keeps to that corner. No client hears its
  buttons, and it takes no keyboard focus.
- It hides, and the window stops drawing for it, while any of the window is
  in sight on that monitor, while the monitor has a fullscreen window over
  everything (so direct scanout and a game's frames are as without it), while
  its overview is open, and while the session is locked.
- While it shows, a window out of sight is told to draw at most 10 times a
  second, and what it draws has its monitor shown again no more often, also
  when it draws without waiting to be told. Timed by xic, not by a monitor's
  refresh. A picture made for something else holds what the window drew last.
  One that draws nothing wakes nothing.
- A window kept from shares is black in it in every share and screenshot, and
  its title is left out of them.

## Previews beside the dock

A pointer that rests on a dock icon whose app has windows, for 0.35 s, brings
up a panel beside the dock with a small live picture of each of them, also of a
single one, and its title over it. A minimized window's own icon has that one.

- xiq draws the panel, the titles and the empty places, and says with the same
  commit which window goes in which place (`xic_shell_v1` 15; under another
  compositor there is no panel). xic draws the pictures right over that surface,
  as faint as it is while it comes and goes: each window in its own shape, with
  round corners, no larger than it is.
- The panel stays while the pointer is on the icon or on it, and 0.35 s longer,
  for the way between them. On another icon for 0.12 s, that one's windows take
  their place. A press on the dock, its menu, a dock that goes away and the last
  of the windows closing end it. A dock that hides stays while it is there.
- A click on a window's place goes to it, and brings a minimized one back. The
  one under the pointer has a button that closes it.
- The windows are in the order they were opened, along the dock. The more there
  are, the smaller they get, down to half; of more than fit then, those used
  last are there, and how many are not.
- While it shows, its windows draw as if they were in sight, also those of other
  workspaces and minimized ones. Without it nothing is drawn or kept for it.
- A window kept from shares has neither its picture nor its title in them: a
  share or screenshot is without the whole panel while it has such a window, and
  until xiq has drawn it anew once it has none.

## Keybindings (Mod = Super)

As xic comes: `binds` changes them (Keys of the user's own). `shortcuts.txt`
has them in a few plain words, each with the name of what it does, and
`actions.txt` has all those names in words, for the page in xiq's settings where
they are changed; tests hold both against what the keys do.

| Keys | Action |
|---|---|
| Mod+Return | terminal (the one chosen in xiq's settings; hyq, ghostty, then foot, where it does not start) |
| Mod+BackSpace | `xiq launcher toggle` |
| Mod alone (`super-launcher`, on as shipped) | the same, once it is let go of within half a second with nothing else pressed |
| Mod+Shift+Escape | `xiq terminal pulse`: pulse in the terminal chosen in xiq's settings |
| Mod+C | what was copied (`copies`), in that terminal; again closes it, or goes to it where another window has the focus |
| Mod+W / Mod+Shift+W | `xiq wallpaper next` / `picker` |
| Mod+Space | next keyboard layout |
| Alt+Tab / Alt+Shift+Tab | to the window used last; with Alt held, further along all windows of every workspace and monitor, most recently used first / back |
| Alt+` | the same among the focused app's windows |
| while choosing: ←/→, H/L; Q; Esc | step; close the chosen window; stay |
| Mod+Tab | the overview |
| Mod+Shift+P (`clip-key`) | save a clip of the game's last seconds |
| Mod+Shift+R (`record-key`) | record a window, an area, a monitor or only sound; again ends it |
| Mod+Shift+A (`sound-key`) | save the last seconds of all sound, with `sound-clips` on |
| `shell-keys` (none) | what the shell has them for: xiq's soundboard |
| Mod+P | pin a live preview of the focused window, or let it go |
| Mod+Q | close window |
| Mod+V | float the focused window, or put it back |
| Mod+Shift+V | focus from the strip to the floating windows, or back |
| Mod+Shift+S | send the focused window to the scratchpad |
| Mod+S | bring a scratchpad window, or send it off again |
| Mod+Ctrl+L | `xiq lock` |
| Mod+Escape | `xiq launcher power` |
| Mod+H/L, Mod+←/→ | focus column left/right, crossing to the next monitor at the strip's end |
| Mod+J/K, Mod+↓/↑ | focus window down/up in the column, then the next/previous workspace, past the last/first one the monitor below/above |
| Mod+↑/↓, Mod+←/→ where windows float | maximize the focused float / its own size again, put it on the left/right half |
| Mod+Shift+H/L, Mod+Shift+←/→ | move the focused window left/right: out of a stack into a column of its own, else past the next column, crossing monitors at the edge |
| Mod+Alt+H/L | consume into / expel from the neighbouring column |
| Mod+Shift+J/K, Mod+Shift+↓/↑ | move window down/up in its column, then alone to the next/previous workspace or monitor, the focus with it |
| Mod+Shift+, / . | move column left/right, a stack as a whole (no monitor crossing) |
| Mod+R | cycle width preset |
| Mod+- / Mod+= | width −10% / +10% |
| Mod+F | pin full width, or a float to fill the screen (toggle) |
| Mod+Shift+F | fullscreen |
| Mod+Shift+D | direct scanout of fullscreen apps off/on (on from the start) |
| Mod+1..9, Mod+0 | focus workspace 1..10 |
| Mod+Shift+1..0 | move column to workspace 1..10 |
| Mod+wheel down/up | next/previous workspace on this monitor (150 ms cooldown) |
| Mod+left drag | move a float, or a tile to another place |
| Mod+right drag | resize; double click: the default size |
| left drag beside a window | resize by that border |
| Print / Shift+Print | screenshot: picked on a frozen picture / the focused monitor at once (see Screenshots) |
| Volume, mute, brightness, media keys | `xiq volume/brightness/media …` (also work while locked) |
| Mic mute | `wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle` (also while locked) |

## Input

- No client keeps a `Mod` combination or a media key from xic, whatever it
  inhibits, and running a `Mod` bind frees a locked or confined pointer.
  Alt+Tab is kept from them too. While it chooses no client has the keyboard,
  so the app being left never sees Alt let go alone (and a locked pointer is
  given back on return); the order of use changes only at the switch.
- Held for 120 ms, the choice fades in on the focused monitor as a row of
  cards: the windows' live pictures in their own proportions, most recently
  used first, each with the faint line the overview's rows have, the chosen
  one larger with the focus ring. More windows make
  smaller cards; past the smallest, only those around the chosen one show,
  with three dots on each side where there are more.
  Under each are its icon and title, drawn by the shell into a surface xic
  shows with the cards and at no other time (`titles_surface`); without the
  shell, or while it is late, the cards show without them.
  The panel behind them is thin over a blur of what it covers; where nothing
  blurs (the setting off, or the CPU renderer) it is nearly opaque, so the
  titles read over a white window.
  Shares and screenshots see a window hidden from them as a black card, and
  no icons or titles at all while it has a card, and after that until the
  shell has unmapped its surface or drawn it anew, which may have its title
  still: xic configures the surface again after the new cards, and only a
  commit made after that configure's acknowledgement counts. It may cross an
  unmap: a configure sent before one may be acknowledged after it, and lets
  the surface map again.
  A quick tap draws nothing. A click on a card goes there; a click beside
  one does nothing, and no client hears either. A window whose card shows
  draws on as if it were on the monitor, and is told of nothing.
- Keyboard layouts `us,se`, Caps Lock is Escape, `Mod+Space` switches, which
  is a group change. The user chooses others (xiq's Keyboard page, or `xic set
  keyboard-layouts us(dvorak),de`): one to four, each once, the first the one a
  session starts with. What Caps Lock is they choose too (`xic set caps-lock`):
  `escape`, `caps` (what the layout has there), `ctrl`, `super`, `backspace` or
  `none`. The usual choice is a keymap compiled ahead; any other the system's
  `xkbcli` compiles when it is set, while everything goes on. If that fails or
  takes over 5 s, the keyboard stays as it was and a notification says so. The
  layout in use stays in use if it is still among them, else the first is; what
  is held stays held, and a lock whose key is gone goes off. Chosen to be
  another key, Caps Lock is that key from the moment it is read: xic itself,
  its shortcuts and every app are told of an Escape, by its key code too, and
  with both held down it goes up with the last. The keyboards' own lights show
  whether Caps Lock and Num Lock are on, on every one of them. Both settings hold behind
  the lock too, where the password is typed. Nested, clients have the host's
  keymap, and neither changes anything.
- Mice are raw: flat, a device count is a logical pixel (`config::Profile`,
  per class), and every report of the device reaches the client. The
  touchpad is accelerated, tap to click.
- Touchpad gestures follow the fingers. Three fingers sideways slide the strip
  and settle on a column, up and down slide the workspaces, both 1:1 and by
  where and how fast they let go (`xic set swipe-speed`, `swipe-throw`), with
  a rubber band at the ends. Four fingers up open the
  overview as far as they go (40 mm all the way), and let go it opens or shuts
  by where and how fast they were. Pinches, and
  swipes xic has no use for, go to the app under the pointer
  (`zwp_pointer_gestures_v1`); two fingers moving together scroll.
- A mouse drag goes before the fingers: starting one ends the gesture under
  way (what was held settles, an app is told its gesture was cancelled), and
  fingers put down during it do nothing until they are lifted.
- Cursor size 24, hidden while typing and after 3 s idle. Typing is a key that
  goes to an app or the shell (modifiers alone and xic's own shortcuts are
  none); any motion, button or scroll shows it at once. Only the picture goes:
  focus and hover stay, apps hear of no leaving, and screenshots and shares
  show what is seen. It stays while a button is held, something is dragged or a
  screenshot is picked. Over a fullscreen window and with the pointer locked or
  confined nothing is hidden: games keep their own cursor.
  As a program lets the pointer go
  again, unlocking it or leaving fullscreen, it shows at once and for 3 s.
  A key that moves the focus brings no pointer into sight: where none was
  before it, because of typing or rest, a game's or video player's own, or a
  lock, none shows after it, over whatever window, until the mouse itself
  moves, presses a button or scrolls (letting one go is not enough), nor over
  the next window after a key closed one; a host naming the place the pointer
  is at, as it does when nested xic lets a lock go, is no motion, and neither
  is a relative motion of nothing. One in sight stays so.
  A program asks for no cursor with none or with an empty surface, as GTK does.
- When a key moves the focus (columns, stacked windows, floats, workspaces,
  monitors, the scratchpad, a window picked in the overview, Alt+Tab once the
  choice is made) or moves the focused window (not one with nowhere to go),
  the pointer goes to the middle
  of what will be on screen of that window, or of another monitor that has
  none. So it does when a window is clicked where it is only pictured or named:
  in the overview, Alt+Tab, the pinned preview, and in xiq the dock (an icon, a
  window's picture over it, its menu) and the launcher; also if it has the focus
  already. Else not after the mouse, the wheel over a dock's icon and a click
  beside the windows of the overview among it, nor when a window opens or closes
  by itself. The
  jump gives no focus, scrolls nothing and shows no hidden pointer; no
  relative motion is sent. A lock in the window left is let go first, one in
  the window reached holds as ever, also where this same key had taken the
  pointer back. While windows slide, moving the mouse gives no focus to one
  only passing under it. Nested, the host's own pointer stays where it is.

## Screenshots

- Print freezes what every monitor shows at that moment, open menus too, and
  dims it. A drag takes a region of one monitor, with its size beside it; a
  click takes the window under the pointer, highlighted while hovered: its own
  content, whole, whatever lies over it, clear outside its corners. The line
  around either is in the focus ring's colours (its gradient too) with one of
  the opposite lightness outside it, so one of them is seen on any background.
  Enter takes the monitor. Esc, a right click or Print again leaves with
  nothing.
- Shift+Print takes the focused monitor at once, with a short soft flash.
- The picture goes on the clipboard as `image/png`, where it stays until
  something else is copied, and into `~/Pictures/Screenshots`.
- A notification says so, and its Edit button opens the picture in `shots`, a
  floating window to cut, turn and light it, point at things in it, blur what is
  nobody's business, and work on it in layers. What comes of it is copied
  (Enter) or saved beside it (Ctrl+S); the picture itself stays as it is.
- Clients get neither keys nor pointer meanwhile, and what they had held down
  is released first. Never while locked; locking, a monitor coming or going, or
  losing the keyboard ends the picking.

## Copies

- What is copied is kept, the newest first: texts, files and pictures, up to
  500 of them and 160 MiB, the oldest going first. One over 48 MiB is not kept.
  They are in memory alone, and gone as the session ends.
- What its program marks as a secret (`x-kde-passwordManagerHint`), as password
  managers do, is never read, nor is what is only selected (the primary
  selection).
- The same thing copied again is one copy, which comes first again.
- Once the program it was copied in closes, the newest copy can still be pasted:
  xic offers it then. Where a program empties the clipboard, as some do to have
  a password gone, it stays empty.
- What is kept is the user's to say (xiq's Clipboard page, or `xic set`), and
  goes at once for what is kept already:
  - `copies` off keeps nothing, and forgets all there was.
  - `copies-last` is how long: 10 minutes, an hour, 8 hours, a day, or until the
    session ends, as from the start. After that a copy is gone, from the
    clipboard too if it is still there. Using it again starts its time anew.
  - `copies-most` is how many, 10 to 500.
  - `copies-except` names programs of which no copy is ever kept, by app id or
    the last part of one. What is copied in them is marked as a secret before
    the keeper hears of it. Of X11's programs, that is the one in use.
- `copies` shows them (Mod+C) in a floating window: typed words find, Enter
  copies one again, Ctrl+E opens a picture in `shots`, Delete forgets one,
  Shift+Delete all.
- Programs cannot get at them: only `copies` and `shots` beside the installed
  xic are answered, and no other client is offered the protocol that reads the
  clipboard without having the focus.

## Outputs (this laptop)

- AU Optronics panel (eDP): 2560×1600 @ 165.040 Hz pinned (the EDID's
  preferred mode is 60 Hz), scale 1, at (1706, −1100).
- ASUS VG278HV (HDMI): 1920×1080 @ 60, at (−214, −1100).
- Scale 1 is deliberate: fractional 1.5 made XWayland pointer confinement
  snap and gamescope flicker.

### Arranging them

- Those are what xic starts with; a display not listed here gets the mode it
  prefers, and stands right of the others. Four settings change all that, each
  `auto` for it; xiq has a page for them and keeps them, as xic does not.
- `screens` puts each monitor somewhere at a scale, as `eDP-2@0,0*1;
  HDMI-A-1@2560,0*1`, in logical pixels. None ever lies over another: one that
  would, or that is not named, goes right of the others. The pointer stays
  where it is on its monitor.
- `modes` gives a monitor a size and rate, as `HDMI-A-1@1920x1080:143.981`;
  without a rate it is the fastest of that size. One the display does not
  offer, or refuses, leaves it at its usual one. Windows and workspaces stay
  on it, and the monitors beside it follow its edge. xiq offers what the
  display does and only tries one: unless that is confirmed within 15 s, the
  one before is back, also with the panel closed or the session locked.
- `primary` names the primary monitor: it takes in the workspaces of one that
  is missing if no unknown one does, and a session in which nothing was opened
  yet starts there, the pointer in its middle. If it is not there, the config's
  or the first is it.
- `workspaces` gives workspaces to monitors, as `HDMI-A-1@1,2,3`; the others
  stay where the config has them. One that a key moves stays where it went
  until the setting or its monitor changes. It counts for nothing while
  `free-workspaces` is on, and again as soon as that is off.
- A monitor is named by its connector, or by its make, model and serial, which
  are the same on any port. Clients get those as the output's description.

### Night light

- Off until switched on. On, white is that of `night-temperature` (2500 to
  6500 K, where 6500 is neutral), always or between two local times
  (`night-hours`, as 21:00-07:00, over midnight too). No location is looked up.
- Per monitor: `night-except` names the connectors left neutral. A fullscreen
  window keeps it, unless `night-fullscreen` is off.
- A change glides over about 3 s. A display that comes back (plugged in, the
  terminal, sleep) has the right colours at once.
- Screenshots, recordings and shares stay neutral; so does a display without
  the hardware for it, and every display once xic ends.
- xiq sets it, on its Display page and in the system panel, and keeps it: xic
  forgets it as it ends. xiq starts `wlsunset` only on other compositors.

## Look (effects: the user's daily setup, so M8 is required before switching)

- Rounded corners 20 on every window, content clipped to them. Layer surfaces
  (the wallpaper, xiq's bar and panels) keep the corners they draw;
  `layer-corner-radius` rounds them all, the wallpaper too, and starts at 0.
- Nothing seen through: opacity 1.0 focused and unfocused. Where set below
  that (`xic set`), ghostty, hyq, flow, Edge and Brave stay opaque.
- Blur behind the surfaces that ask for it, as xiq's frosted bar and panel: 3 passes, offset 4,
  noise 0.03, saturation 1.2; xiq layers blur the wallpaper (`xray-panels`).
  The blurred picture is no brighter than 42% of white (`blur-ceiling`, a
  setting; 100 lifts it): darker than 31% it is as it was, above that the
  way to white is pressed into what's left, so light text on a panel tinted
  dark reads over any window. xiq counts on the setting it is told and
  covers more where the panel would not read without it.
- A window that is seen through shows the wallpaper, blurred where it asks for
  blur, whatever other windows lie behind it (`xray`, on). It shows all there
  is with that off, and while the pointer carries it, to see where it lands.
  One the opacity settings or a rule make faint never asked to be seen
  through: with blur on, all that shows through it is blurred, the wallpaper
  or what is there. One the pointer carries is left sharp. One that lets
  through by itself alone has blurred only what it asks for.
  Layer surfaces, so the bar, the dock and panels, blur the wallpaper alone as
  well (`xray-panels`, on), and what's really behind them with that off; popups
  always do the latter: they lie on what they belong to. The
  blurred wallpaper is one picture for the monitor, made again only when the
  wallpaper changes. A fullscreen window has black behind it, and what lies
  on the bottom layer (applets) is not wallpaper.
- Focus ring: a gradient of two colours along an angle, through a third half way
  if the monitor's `ring-colours` say one, rounded with the window, which moves to the newly focused window over 150 ms. A soft shadow
  around windows, stronger under the focused one, and stronger again under a
  floating one, whose shadow falls on the windows beneath it (a tile's falls on
  no window). Both are settings, both can be off, and at rest neither wakes xic.
  A fullscreen window has neither.
- What a surface asked to have blurred behind it comes and goes with it, as
  faint as the surface is made (`wp_alpha_modifier_v1`) or its window fades.
- Popups (an app's menus and dropdowns) grow out of the point they were
  opened from, from 0.92 of their size, in 0.7 of the time windows take, and
  go back into it. A closed one is a picture only: clicks go to what is under
  it, and the app is not kept waiting.
- A lock fades in over the desktop in 1.5 times the time windows take, and out
  from over it. The desktop stays on the screen, out of reach, until the locker
  has drawn for every monitor, for 1 s at most; keys and the pointer are the
  locker's at once. It is told that the screen is locked, and a suspend that
  waits for that goes on, only once each monitor showed the lock with nothing
  else in sight. Should it die on the way, the screen is blank at once.
  Unlocked, the desktop is in use while a picture of the lock goes.
- No border but the ring, which is xiq's one border setting: the bar, its
  panels and the windows have the same line, as wide and in the same colours
  (niri's through `xiq.kdl`). xiq's theme sets `client-ring-width`,
  `focus-ring`, `focus-ring-end`, `focus-ring-opacity` and `shadow-colour`
  from the accent, which may be the wallpaper's, and the background. An accent
  that is not frosted is seen on light and on dark wallpapers. A change of
  colours fades over in `colour-fade-ms`, which xiq sets to the time its own
  colours take, along the same curve: with a new wallpaper the bar, the
  applets and the windows' borders turn as one.
- Each monitor may have ring colours of its own, two or three (`ring-colours`), as each may
  have a wallpaper of its own: xiq sends every monitor's at once, so that a
  window's ring has the colours of the monitor it is on from the first moment
  the focus is there. A monitor's colours turn by themselves, when its own
  change; the focus going to another monitor changes none.
- `accents` has three colours for each monitor: the accent in use there, and
  two that go with it, as the bar shows them. Where the user wants fewer, the
  first is said again in their place. xiq sends them, xic draws nothing in them, and programs read
  them on the control socket, as the terminal programs do.
- `client-ring` gives clients' rings one colour of their own, for a border as
  faint as a line of the text's colour: the focus ring's colours also mark the
  chosen card, workspace and tile, which stay clear to see.
- No client-side decorations (`prefer-no-csd`).

## Session

- Environment for children: `XDG_CURRENT_DESKTOP=xic:GNOME` (keyring for
  Electron apps), `QT_QPA_PLATFORMTHEME=kde`, `TERMINAL=hyq`
  (xiq gives what it starts the terminal that was chosen),
  `QT_WAYLAND_DISABLE_WINDOWDECORATION=1`. `~/.local/bin` is on the `PATH`, last,
  which systemd and D-Bus are told too: programs there find each other by name.
- From a login screen (`install.sh` puts xic there) or by hand the session
  starts unlocked, the password being given already, and leads back there when
  xic ends, failed or not. The login screen's PAM opens gnome-keyring or KDE's
  wallet; the wallet still waits to be told of the session, which Plasma does
  for its own only, so xic's session does it (`/usr/lib/pam_kwallet_init`).
- Autostart: `xiq lock --boot` when tty1 autologin is set up (the lock is
  the login screen), then `xiq` (the bar). xic starts it again when it ends,
  with a new connection, 0.1 s later the first time.
- No hotkey overlay.

### Opening the windows of before a restart again

- Only where the setting `reopen` asks for it (on xiq's Windows page). It is off
  unless chosen: a session starts with no windows, and nothing is noted.
- With it on, which windows are open, and where, is noted down a while after it changes
  and at a quit in order. The next session starts their apps again once it is
  unlocked (at once, if it starts with no lock), each window at its place and
  size on its workspace and monitor. A monitor that is gone is as in a session
  that loses it.
- An app is started by its desktop entry, or by its program if that ran
  without arguments; a window that has neither stays closed. Nothing is noted
  of titles, contents, arguments or folders.
- A terminal emulator (by its entry's categories) is started once for each
  window, any other app once for each process: browsers bring their other
  windows back themselves, and those find their places too.
- Left out: games, modal windows, windows whose parent is still open, xic's
  own helpers, and what a rule leaves out.
- At most four starts are waited for at a time, the workspace in front first.
  The focus is as it was, but once a key or button was pressed no returning
  window takes it. Places nobody came for lapse after a minute.
- A window the user opens themself meanwhile comes up in front of them, not in
  a place kept for another. Where that cannot be told, once a key or button was
  pressed, it counts as theirs.
- Should xic fail within a minute of beginning this, the next start opens
  nothing, and the one after is as any; later than that a failure is as a
  restart. `xic reopen` opens what such a start left closed.
- The shell says that it is on later than windows begin to come, so a note that
  is there speaks for it: only a session that had it on leaves one. The first
  start after it was switched on is thus the next one. Switched off, what was
  noted is removed. A note from when it was on without being chosen counts for
  nothing. For one start without: Mod held while the screen is unlocked
  (`xic reopen` still opens them), or `xic reopen skip` before the end, which
  forgets this session.
- A nested xic remembers nothing unless `XIC_REOPEN_FILE` names a file.
