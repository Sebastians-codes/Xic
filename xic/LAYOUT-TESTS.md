# M2 layout tests (written before the code)

The tests the `layout` crate must pass, derived from `SPEC.md`. Write each one
as a failing test first; M2 is done when all pass (plus the invariants and the
randomized run). Names are the test function names. Each behaviour that a
condition switches on has a pair: a case where it **must** apply and one where it
**must not**.

Conventions: monitor A = laptop (2560 wide), B = ASUS (1920 wide); gaps 4;
default width ½; "auto-full" = full only because it is alone; times come from
the passed-in clock, never real time.

## Invariants (checked after every action, in every test)

- `inv_focus_is_live`: keyboard focus is a live window, or none when its workspace is empty.
- `inv_no_empty_columns`: every column holds ≥ 1 window.
- `inv_window_in_exactly_one_place`: each window is in exactly one column, one workspace.
- `inv_workspace_on_one_monitor`: each workspace is on exactly one connected monitor.
- `inv_workspaces_fixed`: the set of workspaces equals the configured set: no extras, none missing.
- `inv_focused_column_visible`: when no animation is running, the focused column is fully on screen (or as much of it as fits).
- `inv_no_blank_when_fits`: when all columns fit on screen, all are visible and left-aligned.
- `inv_widths_positive`: every column width > 0 and ≤ the monitor's work-area width.

## Workspaces

- `ws_configured_set_exists_at_start`: 1–10 exist at start, even with no windows.
- `ws_assigned_by_identity`: 1–5 on A, 6–10 on B, matched by make/model/serial.
- `ws_identity_survives_connector_rename`: B reappearing as DP-3 instead of HDMI-A-1 still gets 6–10.
- `ws_any_count_per_monitor`: a config with 0 on B and 10 on A is valid; B shows nothing.
- `ws_no_spare_workspace` (must not): closing the last window leaves no new workspace behind.
- `ws_focus_by_number_crosses_monitor`: focus on A, `focus_workspace(7)` → B active with 7, keyboard focus on B.
- `ws_focus_empty_workspace_works`: focusing an empty workspace shows it, focus is none.
- `ws_unplug_moves_to_primary`: B unplugged → 6–10 move to A with their windows; focus stays valid.
- `ws_replug_returns_home`: B plugged back → 6–10 return to B with their windows and columns intact.
- `ws_unplug_keeps_active_on_primary` (must not): unplugging B doesn't change which workspace A shows.
- `ws_move_to_monitor_action`: moving workspace 3 to B puts it on B with its windows.
- `ws_move_column_to_workspace`: `Mod+Shift+7` from A moves the focused column into 7 on B; focus stays on A.
- `ws_wheel_steps_on_this_monitor`: Mod+wheel down on A goes 1→2; it never jumps to 6 on B.
- `ws_wheel_cooldown`: two wheel steps 100 ms apart move once; 200 ms apart move twice.

## Free workspaces

With `free_workspaces` an empty workspace that no monitor shows is free: it
opens on the monitor with the focus. In `layout/src/tests/free.rs`, with the
invariant `inv_free_go_along` (a free workspace's monitor is the focused one).

- `free_monitors_show_the_first_workspaces_nobody_has`: at the start A shows 1, B shows 2.
- `accepts_an_empty_workspace_on_the_monitor_with_the_focus`: 7 opens on A from A, and on B from B.
- `rejects_moving_a_workspace_that_is_open_elsewhere` (must not): going to one shown on B, or with windows there, goes to B.
- `free_a_column_opens_the_workspace_it_is_moved_to_here`: a column moved to a free workspace takes it to this monitor.
- `free_the_wheel_goes_past_what_is_open_on_the_other_monitor`: the wheel goes through this monitor's and the free ones.
- `free_a_minimized_window_keeps_its_workspace_on_its_monitor`: it is not free while a window comes back to it.
- `free_what_an_unplugged_monitor_had_comes_back_to_it`: those that are open go home when it is back.
- `free_a_monitor_keeps_showing_one_with_windows_when_another_leaves_it`: moved away, what it shows next is not another's.
- `free_alike_monitors_are_told_apart`: by their connectors, as ever.
- `turned_on_what_is_shown_or_has_windows_stays`: nothing that is open moves.
- `a_fresh_start_shows_the_first_ones_and_nothing_slides`: `StartFree` has B show 2 in place of its own first.
- `rejects_a_fresh_start_where_a_window_is_and_while_workspaces_belong_to_monitors` (must not).
- `turned_off_each_goes_home_and_the_one_in_use_stays_in_sight`: the declared homes hold again.
- `rejects_calling_any_workspace_free_while_they_belong_to_monitors` (must not).

## Auto-full

- `autofull_lone_window_is_full`: the first window on a workspace is full width.
- `autofull_second_window_shrinks_in_same_step`: opening a second window: the auto-full one becomes ½ and the new one ½ is placed beside it in **one** layout result (no intermediate state where the view scrolls).
- `autofull_no_view_jump`: during that step the view offset never moves away from the old window and back.
- `autofull_user_width_kept` (must not): a window set to ⅔ by the user stays ⅔ when a second opens.
- `autofull_back_to_full_when_alone`: closing the other window makes the remaining auto-full window full again.
- `autofull_user_width_not_grown_when_alone` (must not): a user-set ⅔ window left alone stays ⅔.
- `autofull_per_workspace`: a lone window on 2 stays full while 1 has three columns.
- `autofull_a_lone_stack_is_full`: windows stacked in the only column are full width; ½ once another column comes.
- `autofull_floating_ignored`: a floating window doesn't count as a second window.

## Pin full width (Mod+F)

- `pin_makes_full`: pinning a ½ window makes it full.
- `pin_stays_full_when_others_open`: a pinned window stays full as windows open beside it.
- `unpin_returns_to_half`: unpinning makes it ½.
- `unpin_shows_left_neighbour`: after unpinning, the column to its left is in view.
- `unpin_keeps_focus` (must not): unpinning never moves focus.
- `pin_survives_move_to_workspace`: a pinned column moved to another workspace stays pinned.

## View (scrolling)

- `view_follows_focus_right`: focusing past the right edge scrolls just enough to show the column.
- `view_follows_focus_left`: the same, to the left.
- `view_hover_never_scrolls` (must not): pointer focus moving onto a partly visible column doesn't scroll.
- `view_no_blank_after_close`: three ½ columns, close the right one → the two left are both visible, no blank half.
- `view_no_blank_after_width_change`: shrinking widths so everything fits → all visible, left-aligned.
- `view_spring_settles`: the view animation reaches its target and reports "settled" within N steps of the clock.
- `view_spring_no_overshoot`: with damping 1.0 the offset never passes the target.
- `view_settled_means_no_frames` (must not): once settled, the layout requests no further frames.

## Focus and movement

- `focus_left_right_in_strip`: H/L step through columns.
- `focus_crosses_monitor_at_end`: L on the last column of A focuses B's active workspace.
- `focus_no_cross_mid_strip` (must not): L in the middle of A's strip stays on A.
- `focus_up_down_in_column`: J/K step through windows in a column.
- `focus_up_down_crosses_monitor_at_edge`: K at the top crosses to the monitor above (none here: no-op).
- `move_column_left_right`: Shift+H/L swaps the column with its neighbour; focus follows.
- `move_column_crosses_monitor_at_end`: Shift+L on the last column moves it to B's active workspace.
- `move_column_no_cross_with_period` (must not): Shift+. on the last column does nothing.
- `move_window_in_column`: Shift+J/K reorders inside a column.
- `move_aside_takes_the_focused_window_out_of_its_stack`: Shift+H/L on a stacked window gives it a column of its own on that side, the others staying.
- `move_aside_moves_a_lone_window_past_a_stack_and_to_the_next_monitor`: alone in its column it goes as the column does.
- `consume_into_left`: Alt+H puts the focused window into the left column (stacked).
- `expel_from_column`: Alt+H/L on a window in a multi-window column pops it into its own column.
- `consume_last_window_removes_column`: consuming a lone window removes its old column (no empty column).

## Widths

- `width_preset_cycles`: R cycles ⅓ → ½ → ⅔ → full → ⅓.
- `width_step_plus_minus`: = and − change by 10% of the work area, clamped to (0, full].
- `width_set_by_user_marks_user` : any R / = / − marks the column "user width" (auto-full leaves it alone).
- `gaps_respected`: columns are separated by 4 px and inset 4 px from the edges.

## Open / close placement

- `open_places_right_of_focus`: a new window opens in a new column right of the focused one and takes focus.
- `open_on_empty_workspace`: opens as the only column, full (auto-full).
- `close_focus_goes_left_then_right`: closing the focused column focuses its left neighbour, or the right one if none.
- `close_last_window_focus_none`: closing the only window leaves focus none and the workspace still existing.

## Fullscreen

- `fullscreen_covers_monitor`: Shift+F makes the window cover the whole monitor (no gaps, no bar area).
- `fullscreen_restores_width`: toggling back restores its previous width and pin state.

## Randomized run

- `random_actions_keep_invariants`: 10 000 random actions (open, close, focus,
  move, consume, expel, width, pin, workspace focus/move, unplug/replug B,
  clock advance) per seed, over 20 fixed seeds plus one seeded from the time
  of day (printed). All invariants hold after every action. A failure prints
  the seed, the step and the `xic dump` of the bad state. Runtime budget:
  < 1 s total.

## Scratchpad (`tests/scratch.rs`)

- Sending takes the focused window off its workspace; the focus stays in the
  strip or among floats, whichever it left.
- Showing floats it centred on the current workspace; windows take turns; one in
  sight is turned to first; docking or closing ends its membership.
- Activation shows a hidden one; monitors coming and going leave it.

## Opening as a rule says (`tests/opening.rs`)

- A float goes where its share of the room says; a window opened elsewhere
  leaves the user; a monitor means what it shows; without focus, the focus
  stays; a late change moves and places an open window.

## Floating (`tests/floating.rs`)

- Toggling floats the focused window centred at a sensible size, and puts it back
  next to where it came from, into its stack if it had one; place and size are
  remembered.
- A float is kept in reach of its work area and within its client's limits; on a
  work area of another size it is brought wholly inside, and returns with it.
- A dialog opens centred on its parent, on the parent's workspace; closing it
  gives the parent the focus again.
- A dialog that grows, or whose parent or screen changes size, is centred anew
  and told a size that fits; one placed, sized or moved by hand stays there, as
  does one whose parent is gone.
- Keys on a float: focus by direction, move and cross monitors, width steps;
  floats on one spot are all reached, entered from their near end.
  fullscreen and back; a move to a workspace takes it along.
- Focus or a click raises; toggling glides, placing jumps.
