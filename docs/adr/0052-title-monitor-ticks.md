# 0052 - Title/monitor stat ticks and audio

## Status

Accepted 2026-11-16. Closes DIV-066, partially closes DIV-032, and supersedes
ADR 0015's "menu ticks are frozen" consequence. Its menu-tick-rate audio
consequence is superseded by ADR 0053 and its monitor cadence by ADR 0054.
Amended 2026-11-17 (pre-approved) to close DIV-104: the monitor/play tick phase
is `CurrentTick := Random(100)` like DOS, with a forced-seed test/trace hook.
Amended 2026-11-17 (pre-approved) by P4.5/P4.6 for DIV-097 monitor key/input
ownership and the modal freeze semantics. Amended 2026-11-30 for I9-1
Shift+movement accepting/closing `TextWindowSelect` windows.

## Context

`GameTitleLoop` calls `GamePlayLoop(boardChanged)` with `GamePaused = false` and
`GameStateElement = E_MONITOR` (`SRC/GAME.PAS:1619-1626`, `1500-1502`), so
board-0 stats tick at `TickSpeed * 2` hundredths (`SRC/GAME.PAS:1511`,
`1518-1591`) while the monitor is shown. Town's board 0 has a cycle-3 centipede
and bombs, so its title screen animates in DOS. The port froze the menu
(`src/tui/mod.rs`) and recorded that as accepted divergence DIV-066, partly to
keep menu timing deterministic (ADR 0015). That freeze also left the monitor
entry without the reference `TransitionDrawBoardChange` draw (`DIV-162`) and
dropped title-board sound cues under DIV-032.

## Decision

- Add `Engine::tick_monitor`, which runs one monitor stat cycle:
  - takes and ignores tick input;
  - resumes a text-window-interrupted cycle;
  - increments/wraps `EngineState::tick` (1..=420);
  - runs the stat loop from stat 1 because stat 0 is the `E_MONITOR` tile driven
    by the TUI key handler (ADR 0036);
  - finishes the `(0, 0)` message timer and applies stat shifts.
- Do not run stat-0 player work on the monitor: `update_player_color`,
  `tick_torch`, `tick_energizer`, `advance_board_time`, or the health-zero
  game-over line (`SRC/ELEMENTS.PAS:1459-1493`).
- Run the monitor tick at `TitleMenu::tick_rate()` (`TickSpeed * 2`
  hundredths) only while `Screen::Menu`, `MenuMode::Monitor`, and
  `Engine::is_monitor_mode()` all hold. Pickers, About, high scores, speed,
  configure, quit, and the debug prompt freeze (`SRC/GAME.PAS:1628-1676`).
- Play cues queued by title stats through the shared `PlayUi` sound queue at
  the menu tick rate. The audio device opens lazily on the first monitor cue.
  Non-monitor menu modals, paused/modal play, text windows, and the too-small
  overlay keep the DIV-032 freeze.
- Reset `EngineState::tick` to `0` on monitor entry and play start. This is the
  deterministic stand-in for `CurrentTick := Random(100)` (`SRC/GAME.PAS:1515`)
  under DIV-104 and keeps a title-board phase from leaking into play.
- Run `draw_board_transition` on monitor entry, matching the `boardChanged`
  path (`SRC/GAME.PAS:1508-1509`) and advancing loaded stars (DIV-162).
- Render the two OOP text paths on the title board: one line becomes
  `DisplayMessage(200, line)` (`SRC/OOP.PAS:850-853`) and is drawn on the
  bottom board row; multiple lines open the engine `TextWindow` and block the
  menu (`SRC/OOP.PAS:831-845`). The menu draws the window through the same
  reference renderer and resumes the interrupted monitor cycle after it closes
  (`SRC/GAME.PAS:1570-1591`).
- Clear the message line and reassert the monitor tile under stat 0 whenever a
  title modal returns to `GamePlayLoop` (`SRC/GAME.PAS:1500-1506`), and restore
  stat 0's player tile on every monitor-loop exit (`1604-1605`) through
  `Engine::suspend_monitor`. Every reference monitor command key
  (`ElementMonitorTick`, `SRC/ELEMENTS.PAS:1497-1501`, including `N`) clears the
  queued title cue (`SoundClearQueue`, `SRC/GAME.PAS:1594`).
- Set `TickTimeDuration` from the speed slider before each monitor tick, since
  `GamePlayLoop` sets it at entry (`SRC/GAME.PAS:1511`) and
  `DisplayMessage` divides by it (`SRC/GAME.PAS:1158`).
- Show the reference startup About screen on the first menu frame
  (`JustStarted`, `SRC/GAME.PAS:1616`, `1488-1489`). `SessionOptions` carries a
  `startup_about` flag that the binary sets only for the process's first TUI
  session; `--configure` waits until the configuration screen closes, matching
  `GameConfigure` before `GameTitleLoop` (`SRC/ZZT.PAS:154-155`). The startup
  screen is skipped when `ABOUT.HLP` has no lines, matching
  `TextWindowDisplayFile`'s guard (`SRC/TXTWIND.PAS:626`); the `A` command keeps
  the port's attribution fallback (DIV-063).
- Mirror `TextWindowSelect`'s accept keys for engine OOP windows, About, high
  scores, pickers, and help windows: Enter or Shift+Left/Right (and keypad
  `4`/`6`) accepts (`SRC/TXTWIND.PAS:291`, `362`; `SRC/INPUT.PAS:239-242`).
  Shift+Up/Down (and keypad `8`/`2`) applies the vertical delta first and then
  exits on `InputShiftPressed` (`SRC/TXTWIND.PAS:288-290`, `362`), so it moves
  the selection and closes/accepts the new row; Shift+PageUp/PageDown pages and
  Shift+letters are no-ops. A plain letter never closes a `TextWindowSelect`
  list, including the post-game high-score table. In a file viewer, accept on a
  `!label` jumps to the first matching `:label`, and `!-file` opens the linked
  resource inside the asset directory (`SRC/TXTWIND.PAS:293-334`, `530-542`).

## Consequences

- Town and other title boards animate like the reference, and title cues are
  audible. Title-board messages and OOP text windows now render and block like
  DOS (CODE RED's banner and credits window).
- DIV-066 is closed. DIV-032 remains accepted for paused/modal/too-small play
  but no longer covers the monitor screen. DIV-095 still discards the title
  debug-prompt cue because that prompt is a modal.
- The DOS oracle title-board comparison still skips dynamic board 0: the
  harness renders the title immediately after `enter_monitor` without replaying
  the DOS monitor tick cadence.
- The startup About screen now opens automatically on the first menu frame when
  `ABOUT.HLP` has lines. Because the port loads the startup world before the TUI
  (DIV-065), About draws over the loaded title board and the monitor transition
  has already run; DOS shows it over the blank `WorldCreate` board and
  transitions afterward.
- Text-window Shift accept follows the reference: Shift+Left/Right accepts,
  Shift+Up/Down moves and then closes/accepts, and Shift+letters do not close
  the window (I9-1, 2026-11-30 amendment).
- The remaining title-screen gap is `Alt-P` printing for engine OOP text windows
  and the About/high-score file viewers, recorded in
  `docs/spec/title-screen-fidelity.md`.

## Alternatives considered

- Keep the menu frozen (DIV-066) for deterministic timing. Rejected: the
  reference visibly animates board 0 and DIV-066 was an accepted port-only
  convenience, not a platform limitation.
- Tick board 0 in every menu mode. Rejected: the reference blocks in each modal,
  so pickers, About, high scores, speed, configure, quit, and the debug prompt
  must stay frozen.
- Keep title audio frozen (DIV-032). Rejected: the reference title loop plays
  cues queued by board-0 stats, and the user asked for reference behavior.
- Randomize the monitor tick phase like DOS. Rejected: DIV-104 keeps a
  deterministic phase for reproducible tests.

## Amendment - DIV-104 RNG/tick policy (2026-11-17, pre-approved)

Accepted under the human's 2026-11-17 pre-approval
(`docs/divergences.md`). This supersedes the decision above to reset
`EngineState::tick` to `0` on monitor entry and play start, and the
"Randomize the monitor tick phase like DOS" alternative.

The reference `Randomize`s `RandSeed` from the DOS timer once at startup
(`SRC/ZZT.PAS:146`), sets `CurrentTick := Random(100)` on every `GamePlayLoop`
entry (`SRC/GAME.PAS:1515`), and again on unpause (`1564`); the completed cycle
increments and wraps above 420 (`1584-1586`).

- `Rng::from_clock` seeds the generator from the system clock. The binary uses
  it once per session unless `--seed <n>` overrides it; tests and traces force a
  seed with `Engine::seed_rng` (or `State.rng`) so they stay reproducible.
- `Engine::randomize_tick` runs `CurrentTick := Random(100)` at `begin_play`,
  monitor entry, modal return (`refresh_monitor`), and direct-play setup.
  `Engine::unpause` also clears the tick input and sets `World.Info.IsSave`
  (`SRC/GAME.PAS:1562-1567`).
- The non-positive range guard remains a port-only safety choice that does not
  advance the LCG; no reference call site passes a non-positive range.
- `RandSeed` is a process-global carried across menu world/saved-game loads in
  `apply_loaded_engine`, like `DebugEnabled` and the player glyph.
- The live seed is recorded in the trace (`seed`) and in the debug/state dump
  (`seed <n>`, dropped by `normalize_state`), so a reported run can be replayed
  with `--seed`.

The differential replay still forces the trace's seed/start tick on both sides
(`DIV-104` is listed as a replay parameter, not an open divergence). `DIV-104`
is `CLOSED` under P2.4.

## Amendment - DIV-097 monitor key/input ownership (2026-11-17 pre-approval, P4.5)

Accepted under the human's 2026-11-17 pre-approval
(`docs/divergences.md`). This supersedes the decision above to run the
monitor stat loop from stat 1 because "stat 0 is the `E_MONITOR` tile driven by
the TUI key handler". It also supersedes ADR 0036's DIV-097 consequence that
modal keys may never reach the monitor stat.

The reference `GamePlayLoop` calls `InputUpdate` at the cycle boundary and runs
the stat loop from stat 0 (`SRC/GAME.PAS:1580-1591`). In monitor mode stat 0's
tile is `E_MONITOR` (`1500-1502`), so `ElementMonitorTick` sees the pressed key
and sets `GamePlayExitRequested` for `#27, A, E, H, N, P, Q, R, S, W, |`
(`SRC/ELEMENTS.PAS:1497-1501`). The loop exits immediately
(`SRC/GAME.PAS:1580-1592`), so later stats in that cycle do not tick, and only
then does `GameTitleLoop` handle the key (`1628-1676`).

- `Engine::tick_monitor` now starts at stat 0 and passes the cycle's
  `InputKeyPressed`. A stat-0 `E_MONITOR` tick sets the one-shot
  `monitor_exit_requested`; the stat loop aborts, matching the reference's
  immediate exit.
- `Engine::set_monitor_input(Option<u8>)` stores the one-shot monitor key. It
  does not seed the shared `PlayerDirX/Y` like `Engine::set_tick_input`: the
  monitor tile is not a player stat and `GamePlayLoop` runs no stat-0 movement
  on the title screen. Movement deltas remain outside this packet; the monitor
  stat only reads the key byte.
- The TUI buffers monitor keys in `input::InputBuffer` and consumes one per
  monitor cycle boundary (`InputUpdate`, `SRC/GAME.PAS:1589`). Only after
  `take_monitor_exit_requested()` does it call `handle_monitor_command`, which
  runs `GameTitleLoop`'s key handling and the existing
  `monitor_transition`/`suspend_monitor`/`refresh_monitor`/cue-clear ordering
  (`1594-1605`, `1628-1676`). Non-command keys still reach the monitor stat and
  are ignored by the title loop.
- `tui::is_monitor_command_key` is now test-only and delegates to the engine's
  `monitor_exit_key`; the production path trusts the stat-0 signal instead of a
  duplicate key set.
- `?` is not a monitor exit key in the reference set. It reaches the monitor
  stat but does not exit; the play debug prompt is `?`
  (`SRC/ELEMENTS.PAS:1453-1456`) while the title debug prompt is `|`.
- DIV-097(a) is closed. DIV-097 stays `ACCEPTED`/open for P4.6, the modal
  freeze semantics after the monitor stat runs.

Pinned by
`engine::tests::time_clones::monitor_tick_stat_zero_sees_the_key_and_stops_the_cycle`,
`monitor_tick_stat_zero_sees_every_key_without_exiting_for_others`,
`tui::tests::monitor_command_is_handled_after_the_monitor_stat_requests_exit`,
and the existing `monitor_command_keys_match_the_reference_exit_set`.

## Amendment - DIV-097 modal freeze semantics (2026-11-17 pre-approval, P4.6)

Accepted under the human's 2026-11-17 pre-approval
(`docs/divergences.md`). This completes the monitor-loop exit ordering
started by P4.5 and closes DIV-097.

The reference exits `GamePlayLoop` before `GameTitleLoop` handles the key: the
loop returns, runs `SoundClearQueue` (`SRC/GAME.PAS:1594`), clears sidebar row 5
for the monitor (`1600-1601`), restores stat 0's `E_PLAYER` tile (`1604-1605`),
and resets `SoundBlockQueueing` (`1607`). Only then does the title loop's `case`
handle the command key (`1628-1676`), which may queue its own cue (the
`GameDebugPrompt` completion cue, `1405`). Every modal branch blocks, so
`GamePlayLoop` is not running and board-0 stats do not tick until the inner loop
re-enters it (`1621-1626`), where the monitor tile, message clear, and
`CurrentTick := Random(100)` are reasserted (`1500-1506`, `1515`).

- `Engine::suspend_monitor` now performs the full exit: it clears the staged
  sound queue, resets `sound_block_queueing`, and restores stat 0's player tile
  while keeping monitor mode set for the re-entry.
- `tui::handle_monitor_command` runs that exit **before** `handle_menu_key`, so
  the old title cue is dropped before the modal's own cue is queued. The
  port-only `sounds.clear()` in the title debug branch is removed; the exit
  clear now owns that ordering.
- The existing `monitor_ticks`/`ticks_frozen` gates already freeze the title
  tick in every non-monitor menu mode; the P4.6 tests pin the modal-open freeze,
  the player-tile restore, and the re-entry refresh (`refresh_monitor`).
- DIV-097 is `CLOSED`.

Pinned by
`engine::tests::state::suspend_monitor_restores_the_player_tile_without_leaving_monitor_mode`,
`tui::tests::monitor_exit_clears_the_title_cue_before_the_modal_key`,
`tui::tests::title_modal_freezes_the_monitor_tick_until_the_loop_reenters`,
`tui::tests::monitor_command_is_handled_after_the_monitor_stat_requests_exit`,
and `tui::tests::monitor_transition_handles_modal_and_immediate_reentry`.

## Amendment - I9-1 Shift+movement closes list windows (2026-11-30)

`TextWindowSelect` reads the vertical delta first (`SRC/TXTWIND.PAS:288-290`)
and then exits on `InputShiftPressed` (`362`). `InputUpdate` sets that flag for
any movement key that produced a delta (`SRC/INPUT.PAS:239-242`), so
Shift+Up/Down moves the selection and closes in the same pass; Shift+Left/Right
accepts without moving. A plain letter does not set the flag and keeps the
window open, including the post-game high-score table.

- `tui::input::is_text_window_shift_move` identifies Shift+Up/Down and keypad
  `8`/`2`.
- Game text windows move then close; the menu About viewer moves then closes
  without following a `!` link (the reference skips the accept branch when the
  delta is nonzero); the W/R pickers move then accept the new row; the
  post-game and menu high-score tables move then close. Plain letters are
  no-ops in the post-game table.
- Shift+PageUp/PageDown still pages and stays open, matching the reference's
  `InputDeltaY = 0` / no-Shift path.

Pinned by `tui::tests::shift_up_in_a_text_window_moves_and_closes_in_dos`,
`tui::menu::tests::shift_down_in_the_world_picker_loads_the_second_entry_in_dos`,
`tui::game_flow::tests::a_letter_keeps_the_post_game_high_score_display_open_in_dos`,
and `tui::input::tests::text_window_accept_matches_enter_and_horizontal_shift`.
