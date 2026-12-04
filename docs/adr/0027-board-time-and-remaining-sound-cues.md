# 0027 — Board time countdown and the remaining sound cues

- Status: accepted
- Date: 2026-11-05
- Owners: zzt-port contributors

> Amended 2026-11-17 under the DIV parity plan pre-approval: ADR 0055
> supersedes the `BoardTimeHsec` `0..=99` remainder representation below with
> the DOS last-fire timestamp semantics. The countdown, warning, damage, and
> DIV-092 real-elapsed-time model described here are unchanged.
>
> Amended 2026-11-17 under the same pre-approval (P3.3): `PauseOnError` now
> queues `s004x114x9` with priority 1 through `SoundQueue`, blocks for the
> reference `Delay(2000)`, respects the process-global `SoundEnabled`, and the
> saved-game/`SECRET` refusal resets the editor to a blank world after the pause
> (`SRC/GAME.PAS:646-650`, `SRC/SOUNDS.PAS:60-79`, `192-195`,
> `SRC/EDITOR.PAS:736-749`). DIV-034 is `CLOSED`; the `PauseOnError` decision
> and consequence paragraphs below are superseded.
>
> Amended 2026-11-17 under the same pre-approval (P3.4): `SoundQueue` now models
> the reference `SoundBuffer` byte-for-byte. A replace keeps 127 tone/duration
> pairs plus the lone tone of the 128th pair; an append trims the played prefix
> and is accepted only when the byte length plus the new pattern is `< 255`, so
> the lone byte participates in the guard; an accepted append into an odd buffer
> shifts the appended pattern by one byte (`SRC/SOUNDS.PAS:65-75`, `199-212`).
> The output's `position_for` reports the absolute started count since the last
> replace (new `Sequencer::started` accessor) so the cap stays exact when
> `Sequencer` compacts its bounded buffer on append. DIV-035 is `CLOSED`; this
> adds no CLI/config, file-format, or engine-architecture change.
>
> Amended 2026-11-17 under the same pre-approval (P3.5): `SoundBlockQueueing`
> is now set at its reference call site. `EngineState` owns the flag; the
> stat-0 `ElementPlayerTick` health-zero branch sets it from the cycle-start
> health before the torch/energizer/time blocks, and every `E_PLAYER` clone
> sets it in its health-zero branch. `queue_sound`/`queue_play`/`queue_play_at`
> drop requests while it is set (`SRC/SOUNDS.PAS:62`), so a death tick's death
> cue and later-stat cues still play and the next stat-0 tick is silent
> (`SRC/ELEMENTS.PAS:1349`, `SRC/GAME.PAS:1594`, `1607`). The TUI's
> `SoundQueue` block remains for drained requests and the exit reset. DIV-036 is
> `CLOSED`; this adds no CLI/config, file-format, or public-API change.

## Context
Milestone 23 ported the reference element `SoundQueue` effects with priorities
(ADR 0026) but left four sound paths unported: the time-limit warning, the
direct `Sound(110)`/`NoSound` movement blip, the `PauseOnError` cue, and
`SoundBlockQueueing`. The first of these was not only a sound gap: the engine
stored `Board.Info.TimeLimitSec` and `World.Info.BoardTimeSec` and the sidebar
displayed the remaining time, but nothing advanced the clock, so a timed board
never expired (`SRC/ELEMENTS.PAS:1481-1493`).

The DOS PC speaker is still unavailable. The terminal bell remains the portable
substitute, with the reference priority rules already in `SoundPlayback`.

## Decision
- Add `Engine::advance_board_time(hsecs)`, mirroring the time-limit block of
  `ElementPlayerTick`:
  - return immediately when `TimeLimitSec <= 0` or health is `<= 0`
    (`SRC/ELEMENTS.PAS:1481-1482`);
  - accumulate elapsed hundredths in `World.Info.BoardTimeHsec` and increment
    `World.Info.BoardTimeSec` by at most one per call, carrying the sub-second
    remainder (whole seconds beyond the first are dropped after a long stall);
  - at `TimeLimitSec - 10 == BoardTimeSec`, display `Running out of time!` and
    queue priority-3 pattern `#64#6#69#6#64#6#53#6#64#6#69#6#64#10`
    (`SRC/ELEMENTS.PAS:1485-1487`);
  - past the limit, run the existing `DamageStat(0)` path
    (`SRC/ELEMENTS.PAS:1488-1489`), which queues the non-lethal/death cues and
    resets `BoardTimeSec` after non-lethal damage (`SRC/GAME.PAS:1176-1196`).
- The TUI play loop keeps an `Instant` anchor and calls
  `Engine::tick_with_board_time(hsecs)` from its tick block. The anchor advances
  by whole hundredths, preserving the sub-millisecond remainder so real tick
  durations do not make the clock run slow. `tick_with_board_time` runs the
  torch/energizer countdowns first and then `advance_board_time`, matching the
  order of `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1459-1493`). The anchor resets
  whenever ticks are frozen (pause, modals, the help/text windows, and the
  menu), so paused/modal/menu time contributes zero; the reference's stale
  timestamp usually advances exactly one second on resume, so this is a
  documented divergence. Game-over ticks pass health `0`, making the time block
  a no-op, but the anchor still advances, so death time is not counted on
  revival (also a divergence).
- `BoardEnter` continues to reset `BoardTimeSec` (`SRC/GAME.PAS:1317`);
  `BoardTimeHsec` stays the accumulator remainder.
- Movement blip: the TUI records a pending bell when a move is requested while
  playing, sound is enabled, playback is idle, and the move queued no
  touch/effect sound. The play loop rings it once and clears it. This mirrors
  `SoundEnabled and not SoundIsPlaying` around `Sound(110)`/`NoSound`
  (`SRC/ELEMENTS.PAS:1393-1403`); the blip is not a `SoundRequest` because the
  reference bypasses `SoundQueue`. Paused moves do not blip, matching the
  reference paused branch. `Engine::move_player` also records whether a touch
  zeroed the input delta (board edge, passage, transporter); the TUI suppresses
  the blip for those moves, matching `ElementBoardEdgeTouch`/
  `ElementTransporterTouch`/`ElementPassageTouch` (`SRC/ELEMENTS.PAS:649-650`,
  `1090-1095`, `1251-1252`). A paused game also stays paused for those
  delta-cancelled moves.
- `ReenterWhenZapped`: `EngineState` exposes a one-shot `take_reentered` signal
  when `DamageStat(0)` moves the player to the start; the TUI pauses the flow,
  matching `GamePaused := true` (`SRC/GAME.PAS:1192`). This also covers
  time-limit damage.
- `PauseOnError`: the editor queues `s004x114x9` with priority 1 through
  `SoundQueue` and blocks for `Delay(2000)` (`SRC/GAME.PAS:646-650`). While
  `SoundEnabled` is false the reference timer handler silences output
  (`SRC/SOUNDS.PAS:192-195`), so the port does not open the device or queue the
  cue but still runs the delay. When audio is unavailable or fails, one
  terminal bell substitutes (DIV-033). This matches the reference's only
  `PauseOnError` call site, the saved-game/`SECRET` refusal branch, which then
  runs `WorldUnload; WorldCreate` (`SRC/EDITOR.PAS:736-749`); the port resets
  the editor to a blank world after the pause. I/O failures and parse errors
  stay silent.
- `SoundBlockQueueing`: the engine owns the reference flag (`EngineState`,
  initialized false, `SRC/SOUNDS.PAS:36`, `349`). `ElementPlayerTick` checks
  health at the top of the stat-0 tick, before the movement and the
  torch/energizer/time blocks (`SRC/ELEMENTS.PAS:1340-1349`), so
  `tick_with_board_time` records the cycle-start health (before the TUI's
  movement) and sets the flag before those blocks and the later stats. Every
  `E_PLAYER` clone also sets it in its health-zero branch
  (`SRC/ELEMENTS.PAS:1315-1349`). `queue_sound`, `queue_play`, and
  `queue_play_at` drop requests while it is set (`SRC/SOUNDS.PAS:62`);
  already-staged requests keep playing. Leaving play clears the staged queue and
  resets the flag (`SRC/GAME.PAS:1594`, `1607`). The TUI `SoundPlayback` retains
  its own block for drained requests and resets it in `PlayUi::clear`; the
  engine flag is the call-site guard. Revival does not unblock.
- Tests cover the engine countdown, warning, damage, lethal damage, torch/time
  ordering, movement-delta cancellation, and the one-shot re-enter signal;
  `SoundPlayback` blocking and clear semantics; the TUI blip gate (including
  board-edge and invalid-transporter touches), game-over block, re-enter pause,
  and frozen clock; the editor `PauseOnError` cue/delay/`SoundEnabled` gate,
  refusal reset, and bell fallback; and the `s004x114x9` parse result in
  `tests/sound.rs`.

## Consequences
- Timed boards now expire and damage the player, and the warning appears ten
  seconds before the limit.
- The board clock advances from real elapsed hundredths supplied by the TUI,
  not the DOS timer interrupt; the game-speed slider does not change the
  wall-clock time limit. The anchor advances by whole hundredths, preserving
  the sub-millisecond remainder; the reference compares against a wall-clock
  timestamp and may lose excess time after a long stall. The port's paused/dead
  time is discarded entirely, while the reference's stale timestamp usually
  advances one second on resume/revival.
- `World.Info.BoardTimeHsec` now stores a `0..=99` remainder instead of the
  reference's DOS wall-clock timestamp (`sec * 100 + hsec`). The `.SAV` byte
  layout is unchanged, but the value semantics changed; loading a
  reference-written `.SAV` can shift the first-second phase, and port-written
  `.SAV` files are not DOS-timestamp compatible.
- The movement blip is one bell, not a brief 110 Hz tone followed by `NoSound`,
  and is suppressed when playback, a freshly queued effect, or a
  touch-cancelled move (board edge/passage/transporter) is present.
- `ReenterWhenZapped` now pauses the flow through a one-shot engine signal,
  matching `GamePaused := true` after the teleport. The port stops at the start
  position instead of continuing the input delta from the start like the
  reference's movement block; the TUI also treats the teleport as a successful
  move for `IsSave`. These are pre-existing divergences, not introduced here.
- `PauseOnError` plays the parsed `s004x114x9` pattern on the independent sound
  clock, then blocks for the reference two-second delay. It fires on the
  saved-game/`SECRET` refusal, matching the reference's only call site
  (`SRC/EDITOR.PAS:736-749`), and resets the editor to a blank world after the
  pause. The editor carries the process-global `SoundEnabled`, so the cue is
  silent when in-game sound was toggled off; the delay still runs. A missing or
  failed audio device falls back to one terminal bell (DIV-033).
- `SoundBlockQueueing` is a call-site guard in the engine queue, matching the
  reference `SoundQueue` check: the death tick's cue and later-stat sounds play,
  and the next stat-0 tick drops them. The TUI `SoundPlayback` block remains for
  requests drained after the engine stages them and is reset when leaving play.
  Playback already in progress continues.
- No new dependency, no `.ZZT`/`.HI` format change, no ZZT-OOP behavior change,
  and no `.SAV` layout change (only `BoardTimeHsec` value semantics).

## Alternatives considered
- Drive the board clock from a bare `Engine::tick` — rejected; the reference
  clock is part of `ElementPlayerTick` and must not count paused/modal/menu
  time. The TUI supplies real elapsed hundredths through
  `Engine::tick_with_board_time`, which keeps the torch/energizer-before-time
  order.
- Queue the movement blip as a `SoundRequest` — rejected; the reference
  `Sound`/`NoSound` path bypasses `SoundQueue` and its priority rules.
- Block queueing in `EngineState::queue_sound` — originally rejected because the
  reference global is checked by `SoundQueue` and the TUI was thought to be the
  only component that knows when the death cue has been drained. P3.5 reverses
  this: the stat-0 split means the TUI cannot observe the block before later
  stats run, so the engine drops requests at their call sites; the TUI block
  remains for drained requests and the exit reset.
- Synthesize PC-speaker pitch or add a platform audio dependency — rejected at
  the time for the same portability reasons as ADR 0025. ADR 0028 now accepts
  `cpal` for pitch synthesis with a terminal-bell fallback.
