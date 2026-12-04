# 0063 - Saved-game restore semantics

## Status

Accepted 2026-11-21. Amends ADR 0014's resume entry (the `.SAV` writer and
format are unchanged); no supersession.

## Context

The port's `Engine::load_game`/`load_game_with_progress` mirrored `WorldLoad` +
`BoardOpen` + `BoardEnter` (`SRC/GAME.PAS:691-761`, `1307-1319`). That is the
`P`-on-a-saved-game / board-entry path, not the `R` restore path.

The reference restore is:

1. `GameWorldLoad('.SAV')` (`SRC/GAME.PAS:829-871`): saved-game picker, then
   `WorldLoad` (`691-761`) reads the world header and boards and calls
   `BoardOpen`; `GameWorldLoad` then runs `TransitionDrawToFill(#219, $44)`
   (`867`).
2. `ReturnBoardId := World.Info.CurrentBoard; BoardChange(ReturnBoardId)`
   (R case `1659-1665`; title loop `1620-1687`): `BoardChange` (`270-276`) sets
   stat 0's tile to `E_PLAYER`, `BoardClose`, and `BoardOpen`.
3. `GameStateElement := E_PLAYER; GamePaused := true; GamePlayLoop(true)`
   (`1679-1682`, `1416-1509`): `GameDrawSidebar` + `GameUpdateSidebar`, stat 0's
   tile set to `E_PLAYER`, and `TransitionDrawBoardChange` (`1301-1305`).

**`BoardEnter` is not called.** Its call sites are the `P` path (`1644`),
passage/board entry (`1351`, `SRC/ELEMENTS.PAS:1253`), and its definition
(`1307-1319`). So restore preserves `World.Info.BoardTimeSec` and
`Board.Info.StartPlayerX/Y`, does not show the dark-room hint, and resets stat
0's tile through `BoardChange`/`GamePlayLoop`.

The port's `begin_play`/`board_enter` instead reset `BoardTimeSec` to 0,
overwrite `StartPlayerX/Y` with the current position, and can show the hint.
`tests/save_game.rs` pinned that behavior. The save-load differential loads the
CAVES board-14 scenario (time 0, player at start) through `Engine::load_game`,
and the DOS oracle has no restore-state checkpoint, so neither covered it.

Separately, the reference `Message*NotShown` globals (`SRC/GAMEVARS.PAS:163-172`)
are reset only by `WorldCreate` (`SRC/GAME.PAS:331-335`,
`SRC/ELEMENTS.PAS:1503-1516`); `WorldLoad` keeps them. The port reset them for
every new engine.

## Decision

- `Engine::load_game`/`load_game_with_progress` mirror the reference restore:
  build the engine without the initial dark-room hint, record the `$44` fill,
  run `BoardChange(current)` (reset stat 0, close/open), record the
  `GameUpdateSidebar` cells (the TUI rebuild draws the full `GameDrawSidebar`
  layout), randomize `CurrentTick`, and run `TransitionDrawBoardChange` (one
  star advance). They do **not** call `BoardEnter`.
- `begin_play` remains the `P`/direct-play entry with `BoardEnter`.
- Menu `.ZZT` loads build the replacement engine without the initial dark-room
  hint (`Engine::new_without_initial_hint`); `BoardEnter` shows it once for `P`
  when the session flag is set, and `W` enters the monitor without it.
- `apply_loaded_engine` carries the session `MessageFlags` across menu loads,
  like `DebugEnabled`, the player glyph/direction, and `RandSeed`.
- The `$44` and `$05` fills remain recorded writes superseded by the TUI
  rebuild; the visible result is the board after one star advance, matching the
  reference.
- `P` on a saved game still resolves `<World.Info.Name>.ZZT`, calls `WorldLoad`
  directly (no `$44`), then `BoardEnter` (`SRC/GAME.PAS:1636-1645`). The port's
  `PlayWorld` path uses `Engine::new` + `begin_play`; `BoardChange` is
  behaviorally a no-op for a `.ZZT` because stat 0 is already `E_PLAYER`.

## Consequences

- Restore keeps the saved board clock and start position, does not show a
  duplicate dark-room hint, and shows stat 0 as `E_PLAYER`.
- The public `Engine::load_game` behavior changes (it no longer runs
  `BoardEnter`). The new unit/integration/TUI tests are the primary evidence;
  the save-load differential (CAVES board 14, time 0, player at start) is
  regression evidence, not a restore-vs-`BoardEnter` discriminator.
- A direct `zzt-port <saved-game.sav>` launch (port-only convenience) uses the
  same restore semantics.
- No `.ZZT`/`.SAV` format change. The restore entry and the deliberate
  `Message*NotShown` carry are the behavior changes; gameplay, ZZT-OOP, input,
  timing, and sound are otherwise unchanged.
- The full DOS oracle must be rerun for regression; it does not replay restore,
  so the new tests are the primary check.

## Alternatives considered

- **Keep `BoardEnter` on load.** Rejected: it resets the saved clock and start
  position, changes `ReenterWhenZapped`, and adds an unwanted hint.
- **Implement the restore only in the TUI.** Rejected: `Engine::load_game` is
  the public/trace/test API, and the divergence is engine state, not display.
- **Fix only the screen buffer.** Rejected: the buffer already rebuilds from
  live state; the state itself was wrong.
- **Carry only the hint flag.** Rejected: the other `Message*NotShown` globals
  have the same `WorldLoad` lifetime; carrying the whole set keeps the session
  behavior consistent.

## Amendment — 2026-12-02 (`P` reload gate/path, S3-5c)

P3.4 corrected the `P` reload gate and path: `P` reloads only when
`World.Info.IsSave` is set and `DebugEnabled` is false, matching
`SRC/GAME.PAS:1636-1641`; a game over no longer forces a reload. The reload
resolves `World.Info.Name + '.ZZT'` beside the current/saved game and then in
the working directory, not the opened path (`SRC/GAME.PAS:1636-1637`). A failed
reload keeps the live world and opens `DisplayIOError` (DIV-204, closed
2026-12-02). This closes S3-5c and completes the
saved-game restore semantics above; NEW-F's `Message*NotShown` carry is already
recorded in the Decision.
