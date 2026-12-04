# 0024 — Debug sidebar capacity readout

- Status: accepted
- Date: 2026-11-05
- Updated: 2026-11-05 (corrected sidebar column mapping; monitor/editor absence pinned)
- Owners: zzt-port contributors

## Context
The reference play sidebar has one branch the port did not draw: when the
`DebugEnabled` global is true, `GameUpdateSidebar` prints `m<MemAvail> ` at row 4,
column 69 (`SRC/GAME.PAS:1142-1144`). `MemAvail` is Turbo Pascal's free-heap
figure. The port has no portable way to report heap or process memory, and a
faithful number would require OS-specific APIs or a new dependency.

The engine does have a hard runtime capacity: `add_stat` refuses new stats once
`StatCount` reaches `MAX_STAT = 150` (`SRC/GAMEVARS.PAS:30`,
`SRC/GAME.PAS:898-900`). That capacity is what a world author can exhaust with
objects, projectiles, slimes, and duplicators.

## Decision
- Add `Engine::free_stat_slots()` returning
  `MAX_STAT + 1 - board.stats.len()` with saturating subtraction. Because
  `add_stat` accepts a stat while `stats.len() <= MAX_STAT`, this is the number
  of appends that can still succeed.
- In the play sidebar, when `engine.debug_enabled()` is true, write
  `m<free_stat_slots> ` at row 4, local column 9. The sidebar border is at
  absolute column 60, so local column 9 is absolute column 69, matching the
  reference `VideoWriteText(69, 4, ...)` (`GAME.PAS:1142-1144`); see ADR 0007.
- Keep the monitor menu and editor sidebars unchanged: the reference draws this
  readout only while `GameStateElement = E_PLAYER`.
- Leave the row blank when `DebugEnabled` is false. The sidebar is rebuilt every
  frame, so toggling `DEBUG` through the `?` prompt updates it on the next redraw;
  a world's pre-set `DEBUG` flag alone does not show the readout until the prompt
  refreshes `DebugEnabled` (`SRC/GAME.PAS:1380`).

## Consequences
- Debug worlds show a live capacity figure in the reference row position and
  format. The value is stat slots rather than heap bytes; the ADR and spec
  document the substitution.
- A board at the cap shows `m0 `, which is actionable: the world cannot add
  another stat until slots free up.
- Dead stat slots still count until a board close/change compacts them, so the
  readout can lag actual free capacity during play. `Engine::snapshot` compacts
  only the saved copy, so saving does not change the live figure.
- The row uses the port's uniform white sidebar style instead of the
  reference's yellow-on-blue `$1E` attribute.
- The monitor and editor sidebars keep their existing layouts; tests pin that
  they do not draw the readout (`GameStateElement = E_PLAYER`, `GAME.PAS:1096`).
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Report process resident memory — rejected; it needs platform-specific APIs
  and would be misleading about ZZT's own heap.
- Add a memory-reporting dependency — rejected; the benefit does not justify a
  new core dependency and ADR for a debug-only readout.
- Show the live stat count instead of free slots — rejected; free capacity is
  the closer analogue to `MemAvail` and tells authors when the engine is full.
- Draw the readout in the monitor sidebar — rejected; the reference guards it
  with `GameStateElement = E_PLAYER`.
- Implement PC-speaker audio or differential testing in this milestone —
  rejected; audio needs platform output the terminal cannot reproduce, and
  differential testing needs Epic's licensed DOS binary.
