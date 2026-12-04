# 0056 - Injectable board clock

## Status

Accepted 2026-11-17 under the DIV parity plan's 2026-11-17 pre-approval.
Implements DIV-092(a) (P2.2) and DIV-092(b) (P2.3); DIV-092 is `CLOSED`. The
`.SAV` layout and ADR 0055's timestamp semantics are unchanged.

## Context

`ElementPlayerTick` runs the time-limit block only while `TimeLimitSec > 0` and
the player is alive (`SRC/ELEMENTS.PAS:1481-1483`), calling
`SoundHasTimeElapsed(World.Info.BoardTimeHsec, 100)`. `SoundHasTimeElapsed`
reads the DOS wall clock (`GetTime` -> `sec * 100 + hSec`,
`SRC/SOUNDS.PAS:156-182`), so the clock advances while the player is paused, in a
modal, on the title/menu screen, or dead; the block simply does not check it
during those states. On the first check after resume/revival the elapsed
difference is large, so it fires once, stores the current timestamp, and drops
the excess (`SRC/SOUNDS.PAS:168-178`). `DamageStat(0)` resets `BoardTimeSec`
(not `BoardTimeHsec`) after non-lethal damage (`SRC/GAME.PAS:1177-1178`), and
`BoardEnter` resets `BoardTimeSec` (`SRC/GAME.PAS:1317`).

The port currently keeps a TUI-only `Instant` anchor with helpers that reset on
every frozen/modal/menu state, so paused/modal/menu time contributes zero and
death time is discarded on revival (DIV-092). Those helpers are only testable
through wall-clock time in the TUI loop.

## Decision

- Add `timing::BoardClock`, a small injectable clock over the reference DOS
  wall clock. `new(now)` starts at an injected instant; `take_hsecs(now)`
  consumes the whole hundredths elapsed since the anchor, advances the anchor by
  those hundredths (preserving the sub-millisecond remainder), and returns the
  count for `Engine::tick_with_board_time`. `discard(now)` drops elapsed time.
- P2.2 replaces the TUI-only `Instant` anchor with `BoardClock` and keeps the
  current `discard` call sites, so the visible behavior is unchanged. Fake-clock
  unit tests pin the clock arithmetic and the reference pause/modal/menu/dead
  semantics: a long frozen interval yields exactly one board second with the
  current timestamp, and the death interval survives until revival.
- P2.3 removed the `discard` call sites except for the port-only too-small
  terminal overlay, and moved the engine's `board_clock_hsec` update before the
  time-limit guard, so paused/modal/menu/text-window time counts and death time
  is kept end-to-end. That packet closed DIV-092.
- No `.SAV`/`.ZZT`/`.HI` layout or CLI change; no new dependency.

## Consequences

- Pause/modal/menu/dead-time semantics are testable with injected instants and
  no wall-clock sleeps, satisfying the plan's timing-packet policy.
- The visible behavior in P2.2 was unchanged; P2.3 now counts the frozen
  interval once on the next live check and keeps the death interval until
  revival, so DIV-092 is `CLOSED`. The too-small overlay still discards time
  because it is a port-only state with no reference equivalent.
- The clock stays a port-side stand-in for `GetTime`; it advances by elapsed
  hundredths supplied by the foreground loop rather than reading the OS clock
  directly, so tests and traces stay deterministic.
- `BoardTimeHsec` keeps ADR 0055's last-fire timestamp semantics.

## Alternatives considered

- **Read `Instant::now()` inside `BoardClock`.** Rejected: it makes the
  paused/modal/menu/dead tests wall-clock dependent.
- **Add a `Clock` trait with real and fake implementations.** Rejected for this
  packet: passing the injected `Instant`, like `TickTimeCounter`, keeps the same
  testability with less machinery.
- **Move the clock into the engine now.** Rejected: P2.2 is the mechanism; the
  engine/TUI wiring is P2.3.
