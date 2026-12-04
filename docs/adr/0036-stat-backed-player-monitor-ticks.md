# 0036 — Stat-backed player/monitor ticks and black-hole movement

- Status: Accepted (Milestone 32 Phase B; accepted 2026-11-10; implemented 2026-11-08, fidelity follow-up 2026-11-09; amended 2026-11-17 for DIV-096 P4.2/P4.3; amended 2026-11-18 for DIV-096 P4.4 and DIV-097 P4.5; amended 2026-11-30 for T9-1 stat-0 Cycle)
- Date: 2026-11-08
- Owners: zzt-port contributors

## Context

The reference tick loop starts at stat 0 and dispatches by the tile element
(`SRC/GAME.PAS:1570-1577`, `1587`). ZZT-OOP can place `E_PLAYER` and `E_MONITOR`
tiles through `#PUT`/`#CHANGE`/`#BECOME`, so a later stat whose tile is
`E_PLAYER` runs `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1315-1496`) and a later
`E_MONITOR` stat runs `ElementMonitorTick` (`SRC/ELEMENTS.PAS:1497-1501`).

The port starts its stat loop at stat 1 and drives stat 0 through
`Engine::move_player` and the TUI. Before this milestone `tick_stat` had no
`E_PLAYER`/`E_MONITOR` arms, so OOP-created player/monitor tiles were inert.
This is recorded as DIV-005 in `docs/divergences.md`.

## Decisions

### 1. Terminal-neutral tick input

`EngineState` gains a `TickInput` value containing the reference input fields the
stat loop needs: the movement delta, a shoot flag, the last movement/shoot
direction, and the pressed CP437 key byte. The TUI builds it from the `KeyEvent`
and the `FlowAction` it already computes; the engine never imports `crossterm`
types. The input is one-shot: `Engine::tick_with_board_time` takes it before the
stat loop and clears it, so a later tick cannot replay an old movement. The TUI
also clears it whenever ticks are frozen (paused/modal/menu/text window), so a
stale key cannot reach a clone after unpausing.

`Engine::set_tick_input`/`clear_tick_input` and `TickInput` are public so
integration tests can drive clone ticks; `tick_stat` reads the stored input.

### 2. Stat 0 ownership stays with `move_player`

The stat loop still starts at 1. `Engine::move_player` remains the stat-0 input
path, and `tick_stat(0)` returns `Ok(None)` so a caller cannot double-tick stat 0
or create a self-relative black hole. Non-zero `E_PLAYER` stats are ticked by the
loop. Stat 0 still obeys the reference `Cycle` gate (`SRC/GAME.PAS:1570-1573`);
see the 2026-11-30 amendment.

### 3. Tile-local clone behavior

A non-zero `E_PLAYER` tick runs the branches that are observable on its own
tile:

- energizer tile color (`$0F` / `((CurrentTick mod 7) + 1) * 16 + $0F`) and the
  global `ElementDefs[E_PLAYER].Character` toggle. The port stores that global
  in `EngineState::player_character` and the renderer uses it for every player
  tile, so N player stats flip it N times per cycle like the reference;
- health-zero handling (clear the shared input delta and shoot flag, game-over
  message when no `(0, 0)` stat exists, and `TickTimeDuration := 0`);
- shooting from the clone's own `X`/`Y` with the player's direction and ammo;
- touch processing at `X + delta`/`Y + delta`, then `MoveStat(0, ...)` when the
  target is walkable. Moving stat 0 relative to the clone is the observable
  "black hole";
- outer board-edge crossing. The reference board includes the border row/column
  (`Tiles[0..61][0..26]`, `SRC/GAMEVARS.PAS:132`), so a clone at `x = 60` moving
  right targets the valid border tile at `x = 61` and runs
  `ElementBoardEdgeTouch` (`SRC/ELEMENTS.PAS:1214-1256`). The port now calls
  `cross_board` for that case instead of treating it as out of grid.

Global per-tick work initially stayed on the stat-0 path: the torch/energizer
countdowns, the board-time block, and the `T`/`Q`/`S`/`P`/`B`/`H`/`F`/`?` key
actions ran once per engine tick through the TUI and `tick_with_board_time`, not
once per player stat. The reference runs them in every `ElementPlayerTick`. This
was recorded as a bounded divergence (DIV-096). The torch/energizer countdowns
were moved to every player stat by the 2026-11-17 amendment below; the key
actions and the board-time block remain on the stat-0 path until P4.3/P4.4.

The clone tick also consumes the same one-shot `TickInput` as the rest of the
cycle. A touch that zeroes the reference's global `InputDeltaX/Y` (transporter,
passage, board edge) now zeroes the shared input, so later player clones in the
cycle do not move. A clone passage teleport sets `passage_paused`; the stat loop
breaks and the TUI pauses, matching `GamePaused := true` (`SRC/GAME.PAS:1348`).
A clone `E_MONITOR` exit signal now breaks the stat loop immediately, so later
stats in the cycle do not tick (`SRC/GAME.PAS:1580-1592`).

### 4. Stat-backed monitor exit signal

A non-zero `E_MONITOR` tick sets a one-shot
`EngineState::monitor_exit_requested` when the pressed key is one of
`#27, A, E, H, N, P, Q, R, S, W, |` (`SRC/ELEMENTS.PAS:1497-1501`). The stat
loop breaks immediately, so later stats in the cycle do not tick, matching
`GamePlayExitRequested` (`SRC/GAME.PAS:1580-1592`). The TUI consumes the signal
after the tick and returns to the title/monitor menu. The monitor's stat 0 is
now ticked from the same key path as the reference (P4.5, ADR 0052 amendment);
the earlier port-only consequence that modal keys could freeze ticks before the
monitor stat ran is superseded. The P4.6 amendment completes the monitor-loop
exit ordering (cue clear, player-tile restore, block reset) before the title
loop handles the key, so DIV-097 is `CLOSED`.

### 5. Board edges and out-of-bounds clone movement

`ElementBoardEdgeTouch` uses stat 0's `X`/`Y` for the entry coordinate, not the
touching stat's position (`SRC/ELEMENTS.PAS:1211-1218`). The port factors the
existing edge transition into `cross_board(base_x, base_y, delta)`; a clone tick
passes stat 0's position. The reference border row/column is valid, so the port
now crosses it for clones. A clone target beyond the border is not reachable in
the reference; the port's bounds check treats any remaining out-of-grid target
as blocked rather than indexing out of bounds like the reference's unchecked
Pascal arrays. This is a safety divergence recorded as DIV-101.

### 6. Shared movement helpers

`shoot_player` becomes `shoot_from(stat_id, dx, dy)` so clone ticks can shoot
from their own position with the same `MaxShots`/ammo/message rules. Push
handling is shared through `push_before_touch`, and the non-passage touch effects
(scroll/object/removed/energize/sync) are shared through
`apply_touch_effects` by `move_player`, `tick_player_clone`, and `cross_board`.
The passage/transporter/board-edge transition, re-enter continuation, and
walkability/step logic stay context-specific. `TickInput` carries the direction
separately from the delta so Shift+arrow shots update the direction without also
moving the clone.

## Consequences

- Public API: `TickInput`, `Engine::set_tick_input`, `Engine::clear_tick_input`,
  `Engine::cancel_tick_delta`, `Engine::take_monitor_exit_requested`,
  `EngineState::take_monitor_exit_requested`, and `Engine::player_character`
  are new. `tick_stat(0)` is now a no-op; `tick_stat` reads the stored input
  without consuming it, while `tick_with_board_time` is the one-shot cycle API.
- OOP-created `E_PLAYER` tiles can move the real player (black hole), shoot,
  cross outer board edges, and toggle the global player glyph. OOP-created
  `E_MONITOR` tiles can end play and stop the rest of the cycle.
- A touch that zeroes the input delta is propagated to later clones; a clone
  passage teleport pauses the game; a clone monitor exit stops the stat loop.
- `.ZZT`/`.SAV`/`.HI` formats are unchanged. Snapshots already preserve the
  stat-backed tile and stat record.
- Per-clone board-time multiplicity and the no-early-return body shape remain a
  documented divergence (DIV-096) until P4.4; the key actions are per-stat as of
  P4.3. Modal-intercepted monitor keys are DIV-097. The reference border is now
  handled; truly out-of-grid clone steps remain a safety divergence (DIV-101).

## Amendment — 2026-11-17 (DIV-096 P4.2, pre-approved)

The human pre-approved the DIV parity plan's ADR decisions on 2026-11-17
(`docs/divergences.md`). This amendment moves the end-of-tick
`TorchTicks`/`EnergizerTicks` countdowns to every `E_PLAYER` stat, matching
`ElementPlayerTick` (`SRC/ELEMENTS.PAS:1315`, `1459-1479`).

`Engine::tick_player_clone` now runs the tile-local body and then the shared
countdowns for every path (including the health-zero, shoot, and movement
branches, which still return early inside the body). The torch expiry queues
priority 3 and refreshes the sidebar at each 40-tick boundary
(`1461-1467`); the port's renderer derives torch light from the player position,
so no per-stat redraw is needed. `EngineState::tick_energizer_at(x, y)` resets
the ticking stat's own tile on expiry (`1476-1477`), while stat 0 keeps calling
`tick_energizer()` for the real player's tile. `SoundBlockQueueing` still drops
the cues on a death tick (`SRC/SOUNDS.PAS:62`).

The key `case` (`1407-1457`) and the time block (`1481-1493`) remain on the
stat-0 path until P4.3/P4.4; DIV-096 stays `ACCEPTED`/open until P4.4
reconciles the split model. Pinned by
`engine::tests::time_clones::player_clone_drains_the_shared_torch_and_energizer_countdowns`,
`player_clone_queues_the_reference_torch_and_energizer_cues`,
`player_clone_energizer_expiry_resets_its_own_tile`,
`player_clone_drains_the_countdowns_on_a_health_zero_tick`, and
`player_clone_torch_boundary_refreshes_the_sidebar`.
- The official-world sweep must show no new P1/P2 findings and no panics.

## Amendment — 2026-11-17 (DIV-096 P4.3, pre-approved)

The human pre-approved the DIV parity plan's ADR decisions on 2026-11-17
(`docs/divergences.md`). This amendment runs the `ElementPlayerTick`
key `case` (`SRC/ELEMENTS.PAS:1407-1456`) for every player stat. The reference
does not return after the health-zero, shoot, or movement branches, so the key
case runs on every path.

`Engine::tick_player_clone` now calls `Engine::tick_player_key` after the
tile-local body and before the countdowns. The `T` branch calls
`Engine::use_torch`; the reference `T` branch has no health guard, so the port's
port-only `health <= 0` guard was removed. `Q`/`Esc`, `S`, `P`, `B`, `H`/`F`,
and `?` become one-shot `PlayerKeyRequest`s (`EndPlay`, `Save`, `Pause`,
`ToggleSound`, `Help(PlayerHelpFile)`, `DebugPrompt`) drained by the play loop
after the cycle, because the engine cannot block on a modal. This mirrors the
TUI's one-shot stat-0 keys. The shared `InputKeyPressed` is rewritten exactly as
the reference does: `B`→Space (`1441-1446`), `?`→`#0` (`1453-1456`), and the
modal branches clear it (`GamePromptEndPlay` sets `#0`, `1302-1313`;
`reference_key_after_player_case`). Stat 0 keeps its TUI key path, and
`tui::apply_play_key` applies the same rewrite so clones later in the cycle see
it. A clone that sees Space (the `B` rewrite) takes the shoot branch
(`1351-1385`). The `B` sound toggle and queue clear are applied by the play
loop; the renderer derives the sidebar sound row.

The reference draws torch light around the ticking stat
(`DrawPlayerSurroundings(X, Y, 0)`); the port derives light at render time
around the player, so a clone's torch light is not per-stat. The time block and
the no-early-return body shape remain P4.4; DIV-096 stays `ACCEPTED`/open until
P4.4 reconciles the split model.

Pinned by
`engine::tests::time_clones::player_clone_key_t_uses_one_torch_for_the_cycle`,
`player_clone_key_t_lights_a_torch_while_dead`,
`player_clone_key_b_rewrites_to_space_and_the_next_clone_shoots`,
`player_clone_key_q_requests_end_play_once`,
`player_clone_key_escape_requests_end_play`,
`player_clone_key_s_requests_the_save_prompt_once`,
`player_clone_key_p_requests_pause_only_while_healthy`,
`player_clone_keys_h_and_f_request_the_reference_help_files`,
`player_clone_key_question_requests_the_debug_prompt_once`,
`player_clone_key_case_ignores_other_keys`,
`tui::tests::play_keys_apply_the_reference_input_key_rewrites`,
`tui::tests::player_clone_shoots_after_the_b_key_rewrite`,
`tui::tests::clone_key_requests_open_the_tui_modals`, and
`tui::tests::clone_help_request_opens_the_reference_help_window`.

## Amendment — 2026-11-18 (DIV-096 P4.4, pre-approved)

The human pre-approved the DIV parity plan's ADR decisions on 2026-11-17
(`docs/divergences.md`). This amendment supersedes the split stat-0
model for the remaining per-player-stat global work and closes DIV-096.

`ElementPlayerTick` does not return after its health-zero branch or its shoot
branch (`SRC/ELEMENTS.PAS:1340-1386`): the same tick still runs the key `case`
(`1407-1456`), the countdowns (`1459-1479`), and the time block (`1481-1493`).
The clone body now has that shape. The health-zero branch clears
`InputDeltaX/Y` and `InputShiftPressed` but does not return, so a Space key
still takes the shoot branch with the stored `PlayerDirX/Y`; `shoot_from` lost
its port-only `health <= 0` guard because the reference shoot branch has none.
The shoot branch and the movement branch are `if`/`else if`, matching the
reference's `else if` for movement. The wrapper (`Engine::tick_player_clone`)
still runs the key `case`, the countdowns, and the time block after the body, so
a body-level early return only skips the rest of that branch, not the remaining
`ElementPlayerTick` blocks.

Every player stat now ends with the time block. Stat 0's TUI path consumes the
cycle's elapsed hundredths in `tick_with_board_time`; a later player stat calls
`advance_board_time(0)`, which re-checks the same `BoardTimeHsec` timestamp and
fires at most once per hundredth (`SRC/SOUNDS.PAS:156-182`). The reference's
`SoundHasTimeElapsed` is called from every player tick; the port's deterministic
stand-in keeps the one-fire-per-hundredth behavior.

`PlayerDirX/Y` (`SRC/GAMEVARS.PAS:151`) is now `EngineState::player_dir_x/y`, a
process global rather than a TUI-only local. Every player stat writes it in its
shoot branch (shift+arrow, `1353-1354`) and movement branch (`1388-1389`), even
when the move is blocked or the touch cancels it. The TUI mirrors it for stat 0
and Space shots, and `apply_loaded_engine` carries it across menu
world/saved-game loads, matching `WorldLoad` (`SRC/GAME.PAS:691-761`); only
`WorldCreate`/editor exit reset it to `(0, 0)`
(`InitEditorStatSettings`, `SRC/ELEMENTS.PAS:1966-1970`, `SRC/GAME.PAS:334`).
The paused unpause branch does not run `ElementPlayerTick`'s movement branch, so
it does not update the direction (`SRC/GAME.PAS:1544-1567`).

A clone movement branch requests the direct `Sound(110)` blip when the touch
leaves the delta intact, before the walkability check, so a walkable and a
blocked move both click (`SRC/ELEMENTS.PAS:1393-1403`). The engine drops a
request when a queued sound was staged earlier in the cycle (`SoundIsPlaying`,
`SRC/SOUNDS.PAS:60-79`); the play loop applies `SoundEnabled` and the live
audio-idle gate, the same gate as stat 0. `SoundBlockQueueing` does not gate the
direct tone.

Stat 0 still owns the port's TUI input path: the TUI applies stat 0's movement,
shoot, and key actions and `tick_with_board_time` runs the stat-0 color,
countdown, and time blocks. That path is the port's stat-0 `ElementPlayerTick`
dispatch; later `E_PLAYER` stats run the clone wrapper. The renderer still
derives torch light around the player rather than per clone, and modal actions
remain one-shot `PlayerKeyRequest`s (P4.3).

Pinned by
`engine::tests::time_clones::player_clone_runs_the_time_block_when_the_clock_has_elapsed`,
`player_clone_time_block_damages_stat_zero_past_the_limit`,
`player_clone_movement_writes_the_shared_player_direction`,
`player_clone_space_shot_uses_the_shared_direction_from_an_earlier_clone`,
`dead_player_clone_still_takes_the_space_shoot_branch`,
`player_clone_requests_a_movement_blip_for_walkable_and_blocked_moves`,
`player_clone_movement_blip_is_suppressed_while_a_queued_sound_plays`,
`player_clone_movement_blip_is_skipped_for_a_cancelled_delta`,
`tui::tests::loading_a_second_world_preserves_the_player_direction`,
`tui::tests::clone_movement_blip_is_played_by_the_play_loop`, and
`tui::tests::clone_movement_blip_respects_the_sound_enabled_gate`. The full
Reconstruction oracle still reports 25/25 traces.

## Amendment — 2026-11-30 (T9-1, stat 0 obeys its Cycle)

The reference `GamePlayLoop` gates every stat, including stat 0, on
`Cycle <> 0` and `CurrentTick mod Cycle = StatId mod Cycle`
(`SRC/GAME.PAS:1570-1573`). For stat 0 that is `CurrentTick mod Cycle = 0`. The
port's stat-0 TUI dispatch ran every cycle and ignored `stats[0].cycle`.

- `Engine::player_cycle_ticks(tick)` is the shared gate; positive cycles only
  for now (the negative-Cycle `<> 0` case is P6.4).
- `Engine::player_ticks_next_cycle()` exposes the gate for the TUI, computed
  against the tick that the next `tick_with_board_time` will use.
- `tick_with_board_time` skips the stat-0 color/glyph, health-zero,
  torch/energizer, board-time, and game-over work on a non-matching cycle. Later
  stats still run their own gates and the `(0, 0)` message timer still ticks.
- `apply_play_key` skips stat 0's movement, shoot, torch, and key actions when
  the upcoming cycle is gated out. It still fills the one-shot `TickInput` from
  `InputUpdate` (delta, Shift, key byte) so later `E_PLAYER` clones see the
  cycle's input, and it does not apply the `B`/`?` key rewrites because the
  stat-0 key `case` did not run. The paused branch and modal prompts are
  outside the tick and keep their immediate keys.
- A Cycle 0 player is completely frozen (no movement, torch, save, pause, or
  help from stat 0); Cycle 2 halves movement and countdowns. The port's
  game-over/modal overlays remain immediate UI states.

Pinned by `engine::tests::round9::the_player_ticks_only_on_its_cycle_in_dos`,
`tui::tests::a_cycle_zero_player_ignores_a_move_key_in_dos`, and
`tui::tests::a_cycle_two_player_uses_a_torch_only_on_its_cycle_in_dos`.

## Acceptance

Pending human review. The milestone spec is `docs/adr/0036-stat-backed-player-monitor-ticks.md`; tests
cite the reference for every behavior. This ADR narrows DIV-005 to the remaining
per-clone side-effect differences.
