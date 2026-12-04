# 0016 — Persist runtime ZZT-OOP state in saved games

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
Milestone 11 wrote `.SAV` files from an engine snapshot, and Milestone 12 added
the title/monitor menu. The snapshot serialized the live board's tiles, stat
positions, counters, and object `DataPos`, but runtime ZZT-OOP state stayed only
in `Engine::objects`. ZZT stores each object/scroll program in the stat's `Data`
bytes and its execution position in `DataPos`; `BoardClose` writes both
(`SRC/GAME.PAS:152-213`). `#ZAP`/`#RESTORE` flip a label marker in those bytes,
`#BIND` replaces the program, and `#SEND` writes the target's `DataPos`
(`OOP.PAS:489-513`, `517-800`). The port therefore lost zapped/restored labels,
bound programs, and program positions when a game was saved, and when a board
was left and re-entered.

## Decision
- Add an engine helper that copies each live `E_OBJECT`/`E_SCROLL` runtime
  object's `program` and `position` into the matching `Stat` before the board is
  serialized.
- Apply it in `Engine::snapshot` on the cloned live board (without mutating the
  running engine) and in `Engine::change_board` before the current board is
  stored in `Engine::boards`. This mirrors the reference `BoardClose` and the
  `BoardChange`/`BoardOpen` cycle (`GAME.PAS:152-276`).
- Reuse `detach_invalid_shared_stats`: a runtime program edit keeps a
  `shared_from` link only while the bytes still match the target; otherwise the
  stat is written with independent data.
- Keep the existing `.SAV` layout and writer. `DataPos` and the data bytes are
  ordinary stat fields already supported by the serializer.
- Do not persist intra-tick pending sends. The port's `pending_sends` queue holds
  only projectile `SHOT` sends drained within `tick_stat`, so no save can observe
  it; `#SEND` itself updates `DataPos` immediately and is persisted by the stat.
- Do not recreate pointer-identity sharing after `#BIND`. The reference shares
  the source's `Data` pointer and writes a negative `DataLen`; the port writes
  the bound program as independent data. Both forms load identically, so this is
  a documented layout-only divergence.
- No new dependency, no public API change, and no ZZT-OOP behavior change.

## Consequences
- A `.SAV` resumes with the same program bytes, label enable/disable state, bound
  programs, and execution positions as the running engine.
- Board changes preserve runtime program state instead of reloading stale stat
  data.
- Saved files remain valid `.ZZT`/`.SAV` files; only the stat data and `DataPos`
  values reflect runtime state.
- Zapped labels load as comments, restored labels load as `:` labels, and bound
  programs supply their object name from the first line.
- Deferred: the no-argument `TOWN` default, the `zzt.cfg` configuration screen,
  sound configuration, order form/registration message, `.BRD` transfer, `.HLP`
  editing, editor high-score editing, the debug prompt, and differential testing.

## Alternatives considered
- Mutate `Engine::state.board` during `snapshot` — rejected because snapshots are
  read-only and a save must not perturb the running engine.
- Store programs only in `Engine::objects` and reconstruct on load from a side
  file — rejected because it would change the `.SAV` format.
- Persist pending sends — rejected because they are intra-tick and the reference
  encodes sends directly in `DataPos`.
- Add a `data_from` field to `Object` to reproduce reference pointer sharing after
  `#BIND` — rejected for now because it changes the public object model for a
  layout-only optimization that loads identically either way.
