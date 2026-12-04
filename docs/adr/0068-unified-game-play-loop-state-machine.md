# 0068 - Unified `GamePlayLoop` stat-0, pause, modal, and text-window state machine

- Status: accepted & implemented (approved 2026-12-02 in Round 10–14 Phase 0; implemented in Phase 11 `P11.1`–`P11.6` and `P12.3`)
- Date: 2026-12-02
- Owners: zzt-port contributors
- Amends: ADR 0027, ADR 0035, ADR 0036, ADR 0045, ADR 0052, ADR 0053

## Context

In the reference implementation (`SRC/GAME.PAS:1518-1608`,
`SRC/ELEMENTS.PAS:1315-1496`), `GamePlayLoop` runs a single unified state
machine:

1. When `GamePaused` is true, the paused branch blinks the player cell, runs
   one `InputUpdate` per loop iteration, handles directional unpause (including
   touching a scroll/object while paused), and exits on `Esc`; it runs the
   cycle-boundary `InputUpdate` only when `CurrentStatTicked > Board.StatCount`
   and `TickTimeDuration` has elapsed (`SRC/GAME.PAS:1519-1590`).
2. When `GamePaused` is false, `GamePlayLoop` ticks `CurrentStatTicked` from
   `0` through `Board.StatCount`, checking `not GamePaused` and
   `not GamePlayExitRequested` before every stat (`1570-1576`).
3. Stat 0 (`ElementPlayerTick`, `SRC/ELEMENTS.PAS:1315-1496`) executes in four
   strict stages:
   - **Stage A (`1322-1350`, top-of-tick):** player color/glyph update
     (energizer flash + `player_character` flip, or `$7F -> $1F` reset), then
     the `Health <= 0` check (clear delta/shift, show `Game over - Press ESCAPE`
     if no `(0, 0)` stat, set `TickTimeDuration := 0` and
     `SoundBlockQueueing := true`).
   - **Stage B (`1351-1405`, shoot/move/touch):** shoot branch (no health
     guard), `else if` move branch (`PlayerDirX/Y`, `TouchProc`, direct
     `Sound(110)` blip, `Walkable`, `MoveStat`). If `TouchProc` opens a
     blocking text window (scroll touch or board-edge entry scroll),
     `TextWindowSelect` blocks inside Stage B and returns with the closing
     key's `InputDeltaX/Y` and `InputShiftPressed` live in `InputUpdate`.
   - **Stage C (`1407-1457`, key `case`):** `T` (torch), `B` (toggle sound,
     clear `SoundQueue`, rewrite key to Space), `P` (if `Health > 0`, set
     `GamePaused := true`), or blocking modal (`S`/`?`/`H`/`F`/`Q`/`Esc`)
     blocking inside Stage C *before* Stage D and before stats `1..`.
   - **Stage D (`1459-1493`, end-of-stat-0):** torch countdown, energizer
     countdown, and board-time block (with wall-clock hundredths preserved
     across gated `Cycle > 1` ticks), followed by `CurrentStatTicked += 1`.
4. One process-global keyboard buffer (`InputKeyBuffer`, `SRC/INPUT.PAS:203-215`)
   feeds play, monitor, modals, and text windows, consuming at most one key per
   loop iteration.

Previously, the port split this state machine across `Engine`, `GameFlow`,
`src/tui/mod.rs`, and `tests/harness/trace.rs` using `apply_play_key`,
`cycle_blocks_tick_after_key`, `paused_cycle_boundary`, `pre_cycle_health`,
`sync_play_state`, `Mode::GameOver`, and three separate key buffers. Rounds
10, 12, and 13 found 17 distinct bugs caused by that split (`R12-H1..H3`,
`R12-M3`, `R12-L5..L6`, `R13-H1`, `R13-H4`, `R13-M1`, `R13-M4..M5`,
`R13-L4..L6`, `S10-1`, `S10-3`, `S10-5`, `S10-7`, `S10-8`, `R13-T1`): stats
`1..` overran `P`/passage/reenter pauses and executed before modals opened,
`sync_play_state` prematurely blocked sounds before stat 0 ran (silencing
`#ENDGAME` hyperlink revivals), zero-health `.SAV` files skipped `Paused`,
Shift+Right on an object window moved the player, and `tests/harness/trace.rs`
ran a separate mock play loop.

## Decision

Unify the play loop in `Engine` so `src/tui/` and `tests/harness/trace.rs`
drive the exact same state machine:

1. **`EngineState` owns `GamePlayLoop` state:** `paused: bool` (`GamePaused`),
   `current_stat_ticked: usize` (`0..=stats.len()`), and
   `play_exit_requested: bool` (`GamePlayExitRequested`), plus `Engine`'s
   `sound_block_queueing` as the sole source of truth for death sound blocking.
2. **Resumable `Engine::step_play_cycle` with `CycleYield`:**
   - Executes stat 0 in exact Pascal Stage A → B → C → D order, honoring
     `stats[0].cycle` (`CurrentTick mod Cycle = 0`) and accumulating elapsed
     `BoardClock` hundredths across gated cycles until Stage D runs.
   - Yields `CycleYield::TextWindow(WindowOrigin)` when a scroll touch,
     board-edge entry scroll, or OOP object/clone/monitor opens a blocking text
     window, and resumes in-place from the exact yield point when the window
     closes (distinguishing `StatZeroScrollTouch`, `PausedScrollTouch`,
     `ObjectOrClone`, `Monitor`, and `BoardEdgeScroll`).
   - Yields `CycleYield::Modal(PlayerModal)` when `S`/`?`/`H`/`F`/`Q`/`Esc`
     runs in Stage C (or from a player clone), freezing Stage D and stats `1..`
     until `resume_after_modal(exit)` either aborts immediately (`Q -> Y` or
     dead `Q`/`Esc`) or finishes Stage D and the remaining stats.
   - Stops the stat loop immediately after stat 0 (or any stat) whenever
     `paused` or `play_exit_requested` becomes true, preserving exact
     `current_stat_ticked` so the paused cycle-boundary `InputUpdate` fires iff
     `paused && current_stat_ticked >= stats.len()`.
   - `unpause` sets `current_stat_ticked = stats.len()` (abandoning any
     unrun remainder of the paused cycle), matching `SRC/GAME.PAS:1559-1567`.
3. **Remove `Mode::GameOver` input bypass and TUI split-loop flags:**
   - Zero-health play stays in the normal cycle/paused state machine (preserving
     `Paused` when restoring a zero-health `.SAV`, gating dead play on
     `stats[0].cycle`, clearing audio on entry to `Mode::NameEntry`, and
     routing zero-health `E_MONITOR` exits through `HighScoresAdd`).
   - Delete `cycle_blocks_tick_after_key`, `paused_cycle_boundary`,
     `pre_cycle_health`, and `sync_play_state`'s premature `set_block_queueing`.
4. **One global `InputBuffer`:**
   - Replace `input_buffer`, `monitor_buffer`, and `menu_key_buffer` with one
     persistent `InputBuffer` carried across play, monitor, modals, and text
     windows without clearing on screen/modal/window transitions, consuming at
     most one key per loop iteration in paused and dead play.
5. **Trace harness parity (`R13-T1`):**
   - Drive `tests/harness/trace.rs` through the same `Engine::step_play_cycle`
     / `CycleYield` / `InputBuffer` entry points used by `src/tui/mod.rs`.

## Consequences

- Closes the 17-item split-loop defect cluster across Rounds 10, 12, and 13
  with one reference-faithful state machine instead of additional TUI flags.
- Reopens and then closes `DIV-036`, `DIV-096`, `DIV-153`, `DIV-161`,
  `DIV-169`, and `DIV-218` as Phase 11 packages land.
- Changes internal crate APIs between `Engine`, `GameFlow`, `src/tui/mod.rs`,
  and `tests/harness/trace.rs`; `.ZZT`/`.SAV`/`.HI` file formats and ZZT-OOP
  language semantics are unchanged.
- All 25 differential traces now exercise the live play-loop stepper directly.

## Alternatives considered

- **Keep patching `src/tui/mod.rs` and `GameFlow` with more booleans.**
  Rejected: `cycle_blocks_tick_after_key`, `paused_cycle_boundary`, and
  `pre_cycle_health` already interacted badly and could not represent mid-tick
  modal yields (`R12-H3`), context-aware text-window resume (`R13-H1`), or
  exact `CurrentStatTicked` boundary checks (`R13-L6`) cleanly.
- **Keep `tests/harness/trace.rs` on a separate tick helper.** Rejected: it
  masked play-loop regressions from the 25 differential traces (`R13-T1`).
