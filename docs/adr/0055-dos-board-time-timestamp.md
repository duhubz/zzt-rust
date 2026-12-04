# 0055 - DOS `BoardTimeHsec` timestamp semantics

## Status

Accepted 2026-11-17 under the DIV parity plan's 2026-11-17 pre-approval.
Closes DIV-093 and supersedes ADR 0027's `BoardTimeHsec` representation only.
DIV-092's real-elapsed-time model is unchanged; the injectable clock lands in
P2.2/P2.3.

## Context

`World.Info.BoardTimeHsec` (`SRC/GAMEVARS.PAS:121-122`) is stored in `.ZZT` and
`.SAV` as a two-byte integer. In DOS it is not a sub-second remainder:
`SoundHasTimeElapsed(BoardTimeHsec, 100)` (`SRC/ELEMENTS.PAS:1481-1483`,
`SRC/SOUNDS.PAS:156-182`) treats the variable as the wall-clock timestamp of the
last fire. It computes `hSecsTotal := sec * 100 + hSec` (`0..=5999`), then
`hSecsDiff := Word((hSecsTotal - counter) + 6000) mod 6000`; when
`hSecsDiff >= duration` it sets `counter := hSecsTotal` and returns true. The
board-time block then increments `BoardTimeSec` by one and warns or damages
(`SRC/ELEMENTS.PAS:1483-1493`), so a long stall drops the excess elapsed time
instead of counting several seconds at once.

ADR 0027 made the port store a `0..=99` remainder instead, because
`advance_board_time` accumulated elapsed hundredths itself. That kept the `.SAV`
layout but changed the value semantics: a reference-written save's timestamp was
normalized to a remainder, shifting the first-second phase, and a port-written
`.SAV` was not DOS-timestamp compatible (DIV-093).

## Decision

- Add a runtime-only `EngineState::board_clock_hsec: i32`, the port's stand-in
  for `hSecsTotal`: elapsed play-time hundredths accumulated modulo 6000. It is
  not part of `.SAV`.
- `EngineState::new` seeds it from `WorldInfo::board_time_hsec`, clamped to
  `0..=5999` (a corrupt value is a port-only safety guard), so a loaded `.SAV`
  resumes the saved phase instead of firing a spurious second.
- `Engine::advance_board_time(hsecs)` advances the clock by `hsecs` (mod 6000),
  then fires when `(now - BoardTimeHsec) mod 6000 >= 100`. On a fire it stores
  `now` in `BoardTimeHsec` and increments `BoardTimeSec` by at most one; the
  warning/damage path is unchanged.
- `.SAV`/`.ZZT` writers and readers are unchanged: the field remains the same
  two-byte integer. Reference-written timestamps now survive verbatim, and
  port-written saves carry a DOS-compatible `0..=5999` timestamp.
- Paused/modal/menu/dead time still contributes zero and death time is still
  discarded (DIV-092): the clock only advances where the reference calls
  `SoundHasTimeElapsed`, and the TUI anchor resets while ticks are frozen. The
  reference's wall clock usually advances a second on resume; the port's
  play-time model deliberately does not, so DIV-092 stays `ACCEPTED`. P2.2/P2.3
  add the injectable clock that closes it.

## Consequences

- `BoardTimeHsec` is now the DOS timestamp of the last fire; the `.SAV` byte
  layout and value range match DOS.
- A reference-written save keeps its first-second phase. The first second after
  resume is 100 play-hundredths after the saved timestamp rather than
  immediately; that resume behavior remains DIV-092's documented model.
- The timestamp wraps at 6000. A long stall fires at most one second and drops
  the excess, matching `SoundHasTimeElapsed`.
- No `.ZZT` format, ZZT-OOP, CLI, or rendering change; no new dependency.
- DIV-093 is `CLOSED`, pinned by
  `engine::tests::time_clones::advance_board_time_stores_the_dos_timestamp_of_the_last_fire`,
  `advance_board_time_keeps_a_reference_written_save_timestamp_phase`, and
  `tests/save_game.rs::saved_game_round_trips_runtime_state`.

## Alternatives considered

- **Keep the remainder and normalize loaded timestamps.** Rejected: it shifts
  the first-second phase and writes values that DOS does not produce.
- **Treat the saved timestamp as "now" and fire immediately on load.**
  Rejected: it counts time the port's DIV-092 model excludes and is not
  reproducible from the save.
- **Store the wall clock in `.SAV`.** Rejected: the byte layout is frozen, and
  the reference stores only the last-fire timestamp.

## Note 2026-11-27 (audit T9-3)

Round 9's T9-3 observed that DOS's wall-clock comparison usually fires the first
board second immediately after a load, while the port waits 100 play-hundredths.
That is the resume behavior already recorded in Consequences: the port's
play-time clock excludes paused/modal/menu/dead time (DIV-092), so the saved
timestamp is the seed and the first second waits a full play-second. DIV-093's
timestamp semantics are unchanged and correct; T9-3 is an accepted model
divergence, not a `BoardTimeHsec` representation error. No code change was made.
