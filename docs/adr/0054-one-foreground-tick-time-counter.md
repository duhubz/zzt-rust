# 0054 - One foreground `TickTimeCounter`

## Status

Accepted 2026-11-17. Implements the timing items ADR 0053 deferred, closes
DIV-044 and DIV-117, adds DIV-172, and supersedes ADR 0052's
`TitleMenu::tick_rate()` monitor cadence. Amended 2026-11-17 under the DIV
parity plan pre-approval: the process main loop owns the one foreground
counter across the editor handoff, closing DIV-172 (see the amendment below).
Amended 2026-12-01 (Phase 7 P7.2): the editor keeps the blink phase across
keys and draws the reference solid/hidden cursor per key and modal (DIV-224,
Round 8 E8-4).

## Context

ADR 0053 pinned the play cycle to `TickTimeDuration := TickSpeed * 2` hundredths
quantized to PIT ticks (`SRC/GAME.PAS:1511`, `SRC/SOUNDS.PAS:156-182`), but left
three timers on port-only anchors:

- **Title/monitor tick.** `TitleMenu::tick_rate()` mapped `TickSpeed` to
  `20 ms * speed` (80 ms at default). The reference runs the monitor through the
  same `GamePlayLoop` boundary check (`SRC/GAME.PAS:1619-1626`, `1582-1590`), so
  it should tick at `TickSpeed * 2` hundredths (~109.9 ms at default). Title
  animations and title message durations were ~27% fast.
- **Paused blink.** The port toggled the player cell every 250 ms. The paused
  branch calls `SoundHasTimeElapsed(TickTimeCounter, 25)`
  (`SRC/GAME.PAS:1519-1533`), i.e. 25 hundredths = five PIT ticks (~274.6 ms).
  DIV-117 recorded the gap.
- **Editor cursor blink.** The port advanced the cursor every 50 ms and reused
  the same `BLINK_RATE` as its key-poll timeout. The reference advances
  `cursorBlinker` with `SoundHasTimeElapsed(TickTimeCounter, 15)`
  (`SRC/EDITOR.PAS:651-652`), i.e. 15 hundredths = three PIT ticks (~164.8 ms).
  DIV-044 recorded the approximation.

The reference keeps **one** global integer, `TickTimeCounter`
(`SRC/GAMEVARS.PAS:194`), and one helper, `SoundHasTimeElapsed`
(`SRC/SOUNDS.PAS:156-182`): when the elapsed DOS hundredths reach the duration,
the helper returns true and resets the counter. Because the counter is shared,
the timers affect each other's phase: a pause toggle shifts the play cycle, and
a blocked modal leaves the counter stale, so the next cycle fires immediately.

## Decision

### `timing::TickTimeCounter`

- Add a `TickTimeCounter` with an `Instant` anchor and reference semantics:
  `new`, `stale`, `reset`, `is_due` (non-mutating check), `fire` (reset),
  `has_elapsed` (check + reset on fire), and `remaining` (time to the next fire).
- Periods use `tick_period`, so durations quantize to PIT ticks exactly like
  ADR 0053. A duration of `0` is the uncapped reference loop: always due, with a
  zero remaining time.
- `stale` starts the anchor in the past, standing in for the zero-initialized
  global.
- Add `PAUSE_BLINK_HUNDREDTHS = 25` and `EDITOR_BLINK_HUNDREDTHS = 15` with
  reference citations.

### One counter in `run_loop`

- Replace `last_tick`, `last_menu_tick`, and `pause_blink_anchor` with one
  `TickTimeCounter`, initialized stale so the first cycle fires immediately.
- Fire at the cycle boundary **before handling input**, matching
  `SoundHasTimeElapsed` in `GamePlayLoop` (`SRC/GAME.PAS:1582-1590`). A blocked
  cycle does not fire: a modal, text window, or too-small overlay leaves the
  counter stale, while pause keeps firing it for the blink (below).
- Do not reset the counter on play start, monitor re-entry, monitor exit, modal
  close, text-window close, or mode changes. The counter carries across exactly
  like the global, so the first cycle after one of those transitions may fire
  immediately.
- The paused blink uses `has_elapsed(PAUSE_BLINK_HUNDREDTHS)`. There is no
  reset on pause entry, so the first toggle is measured from the last cycle
  fire, and a pause toggle shifts the next cycle boundary.
- The board renderer's paused overlay now matches the reference branch: the on
  phase writes the player glyph in `$1F` at stat 0's cell; the off phase blanks
  an `E_PLAYER` tile and redraws any other tile from live state
  (`SRC/GAME.PAS:1523-1531`). Phase 3 renamed the function to
  `board_lines_from_screen`.
- Keep `board_time_anchor`/`reset_board_clock` separate: board time excludes
  paused/modal time (DIV-092), and only `ElementPlayerTick` advances it.

### Monitor cadence

- Replace `TitleMenu::tick_rate()` and `SPEED_STEP_MS` with
  `cycle_hundredths() -> i16` returning `speed * 2` (`SRC/GAME.PAS:1511`).
- The monitor block checks `is_due(cycle_hundredths())`, fires, then runs
  `tick_monitor`, so title stats and title message timers follow the play
  cadence.

### Editor cursor blink

- Replace `last_blink`/`BLINK_RATE` with a fresh `TickTimeCounter` at editor
  entry and a 16 ms `INPUT_POLL`.
- Split input polling from the blink: the poll timeout is
  `INPUT_POLL.min(remaining(EDITOR_BLINK_HUNDREDTHS))`; the blink advances only
  when no key was read, matching the reference's
  `InputKeyPressed = #0` guard (`SRC/EDITOR.PAS:650`).
- Advance the phase as `(cursorBlinker + 1) mod 3` (`SRC/EDITOR.PAS:652`) and
  keep `cursor_blink = 1` on input so the cursor is visible. The counter is not
  reset on input.
- The editor starts its own fresh counter instead of sharing the run-loop one.
  The reference shares the global, so the time to the first editor blink advance
  can differ by up to 15 hundredths (~164.8 ms), and the first monitor cycle
  after the editor exits fires immediately instead of waiting for the editor's
  last fire. Recorded as DIV-172: a one-cycle phase offset that is not
  observable.

### Timeouts

- Monitor: `remaining(cycle_hundredths())`.
- Paused play: `remaining(25).min(100 ms)` so input is still polled every
  iteration (`SRC/GAME.PAS:1534`).
- Frozen modal/too-small/text-window: 100 ms (text-window animation keeps its
  16 ms poll).
- Play: `remaining(tick_time_duration)`. Game over (`tick_time_duration = 0`)
  stays uncapped.

## API changes

- New: `timing::TickTimeCounter`, `timing::PAUSE_BLINK_HUNDREDTHS`,
  `timing::EDITOR_BLINK_HUNDREDTHS`.
- New: `TitleMenu::cycle_hundredths`.
- Removed: `TitleMenu::tick_rate`, `TitleMenu::SPEED_STEP_MS`.

## Consequences

- Title-board animations and title message timers run at ~109.9 ms at default
  speed, matching play. Title messages last the reference duration.
- The paused player blink toggles every ~274.6 ms; DIV-117 is closed.
- The editor cursor advances every ~164.8 ms (three PIT ticks) and the input
  poll is decoupled at 16 ms; DIV-044 is closed.
- The first cycle after play start, monitor re-entry, modal close, or
  text-window close can fire immediately because the counter is stale. After
  unpause the cycle is measured from the pause blink's last fire, so it can be
  shorter than a full period. Both are reference-faithful.
- The editor wakes at most every 16 ms instead of every 50 ms, which also
  changes the drawing-on repeat rate.
- The port keeps `pause_blink = true` at pause entry; the reference's
  `pauseBlink` is an uninitialized local (`SRC/GAME.PAS:1419`), so the first
  phase is not deterministic in DOS either.
- `Instant` anchors reproduce the periods and the shared-counter coupling, not
  DOS's 5/6-hundredth phase jitter.
- DIV-172 records the timer phase at the editor handoff.
- DIV-169 (pause-cycle stat-0 top work) and the existing modal cycle-resume
  divergences are unchanged.

## Supersedes

- ADR 0053's deferred title/monitor tick and paused-blink consequences.
- ADR 0052's `TitleMenu::tick_rate()` monitor cadence.
- The timing parts of DIV-044 and DIV-117.

## Alternatives considered

- **Period-only fix (A).** Quantize the monitor tick and set the pause blink to
  25 hundredths while keeping per-timer anchors. Rejected: it leaves the shared
  phase and the editor cursor divergent, and keeps two timing models in the
  loop.
- **Pause-only shared counter (B).** Share the counter for pause/unpause only.
  Rejected: it is partial by construction (modals, text windows, and the editor
  still use separate anchors), it adds pause-entry wiring in six places, and it
  buys no observable fidelity beyond A.
- **Keep the 50 ms editor blink.** Rejected: it is 3.3x too fast and the most
  visible remaining timing error.
- **Plumb the run-loop counter into the editor.** Rejected: it would require
  carrying an `Instant` anchor through `TuiOutcome::Edit` for a phase offset
  that is not observable; DIV-172 records the residual.
- **Reset the counter on mode changes to avoid immediate cycles.** Rejected:
  the reference does not reset `TickTimeCounter`; immediate cycles after a
  blocked state are the faithful behavior.

## Amendment - 2026-11-17 (pre-approved under the DIV parity plan)

The original text recorded DIV-172: the editor started its own fresh counter at
entry and `main` started a new stale run-loop counter after the editor exited,
so the handoff did not share the reference's phase. The human pre-approved the
plan's `DIV-172` decision on 2026-11-17, so this amendment supersedes that
residual.

The reference enters `EditorLoop` from the monitor command handler
(`SRC/GAME.PAS:1650-1651`) and resets only `cursorBlinker := 0` at entry
(`SRC/EDITOR.PAS:633`); it never touches the global `TickTimeCounter`
(`SRC/GAMEVARS.PAS:194`). The editor cursor blink (`SRC/EDITOR.PAS:651`) and the
play/monitor cycle (`SRC/GAME.PAS:1582`) therefore share one phase in both
directions: the first editor blink is measured from the last play-cycle fire,
and the first cycle after the editor exits is measured from the last blink fire.

The port now owns one `TickTimeCounter` in the process main loop
(`src/main.rs`) and passes it through the whole handoff:

- `tui::run_world_with_options_and_counter` and
  `tui::run_world_playing_with_options_and_counter` take `&mut
  TickTimeCounter`; `run_inner`/`run_loop` borrow it instead of constructing a
  stale counter. The existing `tui::run*` convenience entry points still create
  a stale counter for a fresh process session, matching the zero-initialized
  global at process start.
- `editor::ui::run_with_options_and_counter` takes `&mut Editor` and `&mut
  TickTimeCounter`; `run_loop` borrows the counter instead of creating a fresh
  one. `editor::ui::run`/`run_with_options` keep the fresh-session behavior for
  the direct `--edit` entry point.
- `main.rs` creates the stale counter once before the session loop and reuses it
  across TUI sessions and editor handoffs.

This reverses the "Plumb the run-loop counter into the editor" alternative
above: carrying the counter is now the faithful behavior and the phase offset
is observable in the first editor blink and the first post-editor cycle.

- DIV-172 is `CLOSED`, pinned by
  `editor::ui::tests::editor_handoff_shares_the_foreground_tick_counter_phase`,
  which drives the production `advance_cursor_blink` helper with a counter
  fired by a play cycle and then checks the next cycle's phase.

## Amendment - 2026-12-01 (Phase 7 P7.2, Round 8 E8-4)

The original decision said "keep `cursor_blink = 1` on input so the cursor is
visible". The reference does not change `cursorBlinker` on input: when a key or
delta is present it runs `BoardDrawTile(cursorX, cursorY)` (`SRC/EDITOR.PAS:658-660`),
and only the movement block writes `#197` at the new cell (`710`). The F1-F3
menus write `#197` before blocking in `InputReadWaitKey` (`808-809`), and prompts
keep the tile that the opening key already redrew.

The port now keeps the phase across keys and renders a one-frame
`cursor_override`:

- `None` follows the blink phase; `Some(true)` writes the solid `#197`;
  `Some(false)` leaves the tile.
- A key with a movement delta, or F1/F2/F3, sets `Some(true)`; every other key
  sets `Some(false)`. The movement check is the `InputDeltaX/Y` delta, not
  whether the cursor actually moved, so a clamped edge press still shows the
  solid cursor (`SRC/EDITOR.PAS:697-710`).
- An idle pass clears the override and advances the phase as before.
- `draw` forces `Some(true)` while the category menu is open and `Some(false)`
  while any other modal is open, so a prompt or window blocks with the tile
  showing even if the phase is visible.

The phase is still advanced only when no key was read, and the shared
`TickTimeCounter` phase is unchanged. DIV-224 records the old per-key reset.
Pinned by `editor::ui::tests::category_menu_shows_a_solid_cursor_regardless_of_blink_phase`
and `editor::ui::tests::prompt_keeps_the_board_cursor_hidden`.
