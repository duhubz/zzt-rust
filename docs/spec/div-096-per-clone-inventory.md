# DIV-096 — per-clone global effects in `ElementPlayerTick`

## Purpose

ADR 0036 and the `DIV-096` entry in `docs/divergences.md` record every effect in
`ElementPlayerTick` (`SRC/ELEMENTS.PAS:1315-1496`) and whether the port runs it
for a stat-backed `E_PLAYER` clone or only through the stat-0 path. P4.2-P4.4
close the remaining gaps and supersede ADR 0036's split stat-0 model for
per-player-stat global work (pre-approved 2026-11-17). DIV-096 stays open
(`ACCEPTED` in `docs/divergences.md`) until P4.4 reconciles the model.

The pinning test is
`engine::tests::time_clones::player_clone_drains_the_shared_torch_and_energizer_countdowns`
(un-ignored by P4.2). P4.2 runs the end-of-tick countdowns for every
`E_PLAYER` stat; P4.3 runs the key `case` for every player stat with the
reference `InputKeyPressed` rewrites; P4.4 runs the time block and the
no-early-return body shape for every player stat, and reconciles the shared
`PlayerDirX/Y` and the per-clone movement blip. DIV-096 is `CLOSED`
(`docs/divergences.md`) as of P4.4.

## Reference shape

- `GamePlayLoop` dispatches `ElementDefs[...].TickProc` for every stat whose
  cycle matches, starting at stat 0 (`SRC/GAME.PAS:1570-1577`, `1587`), so a
  stat-backed `E_PLAYER` tile runs the same `ElementPlayerTick` body as stat 0.
- The body is inside `with Board.Stats[statId] do` (`SRC/ELEMENTS.PAS:1321`):
  `X`/`Y` are the ticking stat's position, while `World.Info`, the input globals,
  the sound queue, and the flow flags are shared process state.
- The health-zero branch (`1340-1350`) does **not** exit. The same tick still
  runs the shoot/move branch (`1351-1405`), the key `case` (`1407-1457`), and
  the torch/energizer/time blocks (`1459-1493`). The port's clone body has that
  shape since P4.4: the health-zero branch clears the deltas/shoot flag but does
  not return, so a Space key still takes the shoot branch with the stored
  `PlayerDirX/Y`; the wrapper runs the key `case`, countdowns, and time block on
  every path.

## Inventory

Legend: **clone** = the port's `Engine::tick_player_clone`
(`src/engine/mod.rs`); **stat 0** = `Engine::move_player`,
`Engine::tick_with_board_time`, and the TUI key handler.

| # | Reference | Effect | Port today | Packet |
| --- | --- | --- | --- | --- |
| 1 | `SRC/ELEMENTS.PAS:1322-1326` | Energized global glyph toggle of `ElementDefs[E_PLAYER].Character` (`#2`↔`#1`) | clone and stat 0 both toggle `EngineState::player_character`; the renderer uses it for every player tile | done |
| 2 | `1328-1333` | Energized color on the ticking stat's own tile: `$0F` on odd `CurrentTick`, else `((CurrentTick mod 7) + 1) * 16 + $0F` | clone and stat 0 set their own tile color | done |
| 3 | `1334-1338` | Non-energized reset: tile color `$1F` and global glyph `#2` when either differs | clone and stat 0 reset both; the port uses `element_def(E_PLAYER).color` (`$1F`) instead of the literal | done |
| 4 | `1340-1343` | Health zero: clear `InputDeltaX/Y` and `InputShiftPressed` | clone clears the shared `TickInput`; the TUI/`tick_with_board_time` clear it for stat 0 | done |
| 5 | `1345-1346` | Health zero: `DisplayMessage(32000, ' Game over  -  Press ESCAPE')` when no `(0,0)` stat exists | clone and stat 0 both check `stat_at(0, 0)` | done |
| 6 | `1348` | Health zero: `TickTimeDuration := 0` | clone and stat 0 both set it | done |
| 7 | `1349` | Health zero: `SoundBlockQueueing := true` (`SRC/SOUNDS.PAS:62`) | clone and stat 0 both set `EngineState::sound_block_queueing` (DIV-036) | done |
| 8 | `1340-1493` | No early return after the health-zero branch; the tick still runs keys/countdowns/time | the health-zero branch no longer returns; the wrapper runs the key `case`, countdowns, and time block on every path, and a Space key still shoots with the stored direction | done |
| 9 | `1351-1355`, `1387-1389` | Shooting/movement update the global `PlayerDirX/Y` (`SRC/GAMEVARS.PAS:151`) | every player stat writes `EngineState::player_dir_x/y` in its shoot/movement branch; the TUI mirrors it for stat 0/Space and carries it across menu loads (reset only by `WorldCreate`/editor exit) | done |
| 10 | `1358-1361` | `MaxShots = 0` message gated by `MessageNoShootingNotShown` | `Engine::shoot_from` handles the flag and message | done |
| 11 | `1362-1365` | `Ammo = 0` message gated by `MessageOutOfAmmoNotShown` | `Engine::shoot_from` handles the flag and message | done |
| 12 | `1367-1379` | Bullet count from `E_BULLET` stats with `P1 = SHOT_SOURCE_PLAYER`, then `BoardShoot` from the ticking stat's `X`/`Y` | `Engine::shoot_from` counts player bullets and shoots from `stat_id`'s position | done |
| 13 | `1376-1382` | Shot: decrement ammo, `GameUpdateSidebar`, priority-2 cue, clear `InputDeltaX/Y` | `Engine::shoot_from` decrements ammo, queues the cue, and clears the delta; the sidebar is derived | done |
| 14 | `1351-1386` | No early return after the shoot branch; the tick still runs keys/countdowns/time | the shoot branch is the `if` and movement the `else if`; the wrapper runs the key `case`, countdowns, and time block after it | done |
| 15 | `1391-1392` | Touch proc at `X + delta` with source stat 0 for every `E_PLAYER` tick | clone calls `touch_tile(..., 0)` and shares the touch effects | done |
| 16 | `1394-1402` | Direct `Sound(110)`/`NoSound` movement blip and blocked-move `NoSound` | every player stat's movement branch requests the direct 110 Hz blip when the delta survives the touch (walkable or blocked); the engine drops it while a queued sound is staged (`SoundIsPlaying`) and the play loop applies `SoundEnabled`/audio-idle | done |
| 17 | `1396-1400` | Walkable target: `MoveStat(0, X + delta, Y + delta)` (the observable black hole) | clone calls `move_stat(0, ...)` | done |
| 18 | `1407-1430` | `T`: torch use (`TorchTicks`/`Torches`, dark-room and out-of-torch message flags, `DrawPlayerSurroundings`, sidebar) | every `E_PLAYER` clone runs `Engine::use_torch` from `tick_player_key`; stat 0 keeps the TUI path. The reference `T` branch has no health guard, so the port-only `health <= 0` guard was removed; a dead player stat can light a torch. The renderer still derives light around the player, not the ticking clone | done |
| 19 | `1431-1433` | `Esc`/`Q`: `GamePromptEndPlay` | every clone queues `PlayerKeyRequest::EndPlay` and clears the key; the play loop opens the one-shot prompt after the cycle; stat 0 keeps the TUI path | done |
| 20 | `1434-1436` | `S`: `GameWorldSave` prompt | every clone queues `PlayerKeyRequest::Save` and clears the key; the play loop opens the save prompt after the cycle; stat 0 keeps the TUI path | done |
| 21 | `1437-1440` | `P`: `GamePaused := true` when healthy | every healthy clone queues `PlayerKeyRequest::Pause` (the key stays, so later player stats repeat the idempotent pause); the play loop pauses; stat 0 keeps the TUI path | done |
| 22 | `1441-1446` | `B`: toggle `SoundEnabled`, `SoundClearQueue`, `GameUpdateSidebar`, `InputKeyPressed := ' '` | every clone queues `PlayerKeyRequest::ToggleSound` and rewrites the shared key to Space, so the next player stat takes the shoot branch (`1351-1385`); the TUI applies the same rewrite to stat 0's key | done |
| 23 | `1447-1452` | `H`/`F`: `TextWindowDisplayFile('GAME.HLP'/'ORDER.HLP')` | every clone queues `PlayerKeyRequest::Help(Game/Order)` and clears the key; the play loop opens the help window after the cycle; stat 0 keeps the TUI path | done |
| 24 | `1453-1456` | `?`: `GameDebugPrompt`, then `InputKeyPressed := #0` | every clone queues `PlayerKeyRequest::DebugPrompt` and clears the key; the play loop opens the debug prompt after the cycle; stat 0 keeps the TUI path | done |
| 25 | `1459-1468` | Shared `World.Info.TorchTicks` countdown: decrement per player stat; expiry redraws the surroundings at the ticking stat's `X`/`Y` and queues priority-3; every 40 refreshes the sidebar | stat-0 `Engine::tick_torch` plus every clone tick through the `tick_player_clone` wrapper (P4.2); the port derives torch light at render time, so only the cue and sidebar refresh are observable | done |
| 26 | `1470-1479` | Shared `World.Info.EnergizerTicks` countdown: decrement per player stat; at 10 queues priority-9; at `<= 0` resets the **ticking stat's** tile color to `ElementDefs[E_PLAYER].Color` | stat-0 `Engine::tick_energizer` plus every clone tick through `tick_energizer_at(x, y)` (P4.2), which resets the clone's own tile | done |
| 27 | `1481-1493` | Time block: `TimeLimitSec > 0` and alive, `SoundHasTimeElapsed(BoardTimeHsec, 100)` fires once per hundredth-second globally, increments `BoardTimeSec`, warns at `limit - 10`, damages stat 0 past the limit, refreshes the sidebar | stat 0 consumes this cycle's elapsed hundredths in `tick_with_board_time`; every clone tick ends with `advance_board_time(0)`, which re-checks the same timestamp and fires at most once per hundredth (`SRC/SOUNDS.PAS:156-182`) | done |

## Notes for P4.3-P4.4

- Countdowns are shared counters: N player stats drain them N times per
  cycle (rows 25/26). P4.2 made every `E_PLAYER` stat drain them from the
  `tick_player_clone` wrapper, including death/shoot/move ticks; the energizer
  expiry resets the ticking stat's own tile, not stat 0's.
- The key actions are flow-level and modal. P4.3 runs the reference key `case`
  for every player stat from the wrapper, so it also runs on health-zero,
  shoot, and movement ticks. Modal actions become one-shot
  `PlayerKeyRequest`s drained by the play loop after the cycle; the engine
  cannot block inside a tick. The reference's shared `InputKeyPressed` rewrite
  is preserved: `B`→Space, `?`→`#0`, and the modal branches clear it, so a
  later player stat does not repeat the prompt. Stat 0 keeps its TUI key path,
  and `tui::apply_play_key` applies the same rewrite so clones see it.
- `T` has no health guard in the reference (`1407-1430`); the port removed its
  port-only guard. The reference draws torch light around the ticking stat
  (`DrawPlayerSurroundings(X, Y, 0)`), while the port derives light at render
  time around the player, so a clone's torch light is not per-stat. This remains
  a bounded rendering note; P4.4 closed the movement/time/shape gaps.
- The time block is guarded by a global timer, so the extra clone calls do not
  multiply the board second. P4.4 put the time block at the end of every clone
  tick (`advance_board_time(0)` re-checks the same timestamp) and gave the body
  the reference no-early-return shape: the health-zero branch no longer returns,
  so a Space key still shoots with the stored `PlayerDirX/Y`; `shoot_from` lost
  its port-only health guard.
- `PlayerDirX/Y` is now the shared `EngineState::player_dir_x/y` global written
  by every player stat's shoot/movement branch. The TUI mirrors it and carries
  it across menu world/saved-game loads; the paused unpause branch does not
  update it (the reference paused branch does not run `ElementPlayerTick`).
- The clone movement branch requests the direct `Sound(110)` blip when the
  touch leaves the delta intact, before the walkability check; the engine drops
  it while a queued sound is staged, and the play loop applies `SoundEnabled`
  and the audio-idle gate.
- The clone's top color/glyph branch already reads the current
  `EnergizerTicks` before the end-of-tick decrement, so a clone that ticks after
  stat 0 sees the decremented value, matching the reference order.
