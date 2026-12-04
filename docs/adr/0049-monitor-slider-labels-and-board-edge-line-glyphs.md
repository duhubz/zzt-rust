# 0049 — Monitor slider labels and board-edge `E_LINE` glyphs

## Status

Accepted 2026-11-15. The fixes close DIV-154 and DIV-155, the two rendering
divergences found by the VG-001 Phase 2 DOS oracle (ADR 0048). The human
approved the `src/` fixes and accepted this ADR on 2026-11-15.

## Context

The original DOS `ZZT.EXE` oracle (ADR 0048) compared the B800 text buffer with
the port and found two static-cell differences. Both are rendering bugs in the
title/play renderer (`src/tui/render.rs`); neither changes the `.ZZT` format or
ZZT-OOP semantics.

1. **DIV-154 — game-speed slider labels.** The reference draws the monitor
   sidebar slider with
   `SidebarPromptSlider(false, 66, 21, 'Game speed:;FS', TickSpeed)`
   (`SRC/GAME.PAS:1457`). `SidebarPromptSlider` reads a `;XY` suffix as its
   start/end labels and otherwise falls back to `1`/`9`; with `;FS` it writes
   `F....:....S` (`SRC/GAME.PAS:458-476`). The port drew `1....:....9`.

2. **DIV-155 — board-edge `E_LINE` glyph.** `ElementLineDraw` sets
   `v := 1`, then for each neighbor in `NeighborDeltaX`/`NeighborDeltaY` order
   (`SRC/GAME.PAS:97-98`) adds the bit shift when the neighbor is `E_LINE` or
   `E_BOARD_EDGE`, and indexes `LineChars` (`SRC/GAME.PAS:107`,
   `SRC/ELEMENTS.PAS:398-411`). The reference board array spans
   `0..BOARD_WIDTH+1`/`0..BOARD_HEIGHT+1` (`SRC/GAMEVARS.PAS:132`), and
   `WorldLoad` fills the out-of-board border with `TileBoardEdge`
   (`SRC/GAME.PAS:292-297`). The port's `engine.tile` returns `None` outside the
   board, so an edge line ignored that neighbor and used the unconnected glyph.

## Decision

- Draw the monitor game-speed track as `F....:....S` at sidebar row 23, local
  column 6 (absolute column 66), matching the reference `;FS` labels.
- In `dynamic_character` for `E_LINE`, treat an out-of-board neighbor as
  `E_BOARD_EDGE`. Keep the existing neighbor order and `LINE_CHARS` bitmask.
- Add reference-cited unit tests for both behaviors and remove the DIV-154
  title-sidebar skips and the DIV-155 `line_edge_cells` skips from
  `tests/dos_oracle.rs`. The remaining DOS-oracle normalizations are unchanged:
  blank glyphs (`0x00`/`0xFF`), the blink bit (`0x80`), the paused player cell
  (DIV-117), the `Pausing...` row, and the title-board skip for moving board 0
  (DIV-065).
- Record both rows as `CLOSED` in `docs/divergences.md`.

## Evidence

- Reference: `SRC/GAME.PAS:1457`, `458-476`; `SRC/GAME.PAS:97-98`, `107`,
  `292-297`; `SRC/GAMEVARS.PAS:132`; `SRC/ELEMENTS.PAS:398-411`.
- DOS oracle: the title sidebar cells `(66,23)`/`(76,23)` show `F`/`S` in every
  captured world; `CODERED1`'s board edge showed port `D2` vs DOS `BA`; `CITY`'s
  title board had six edge-line cells.
- After the fix, the ignored comparison reports
  `DOS oracle: 46 world(s) compared; P1 0, P2 0, P3 8162` with the
  DIV-154/DIV-155 cells compared exactly (title sidebar `500/500`, no line-edge
  skips).

## Consequences

- The port matches the DOS title/monitor sidebar and board-edge line glyphs on
  the local 46-world corpus without those normalizations.
- The DOS-oracle test is stricter: any regression in either area becomes a P2.
- No `.ZZT` format, ZZT-OOP, or save-format behavior changes.
- The editor has a separate renderer (`src/editor/render.rs`) with the same
  pre-fix `None` handling for `E_LINE` neighbors. This ADR scopes the fix to the
  DOS-oracle-visible title/play path; mirror the change in the editor when that
  renderer is audited.

## Alternatives considered

- **Keep the normalizations and defer the fix.** Rejected: both behaviors are
  small, reference-cited rendering fixes, and the human approved them.
- **Treat `None` as "not a line neighbor" but special-case only the four edge
  rows/columns.** Rejected: it duplicates the reference board-border model; the
  `map_or(E_BOARD_EDGE, ...)` form directly mirrors `TileBoardEdge`.
- **Change `engine.tile` to return the board edge element.** Rejected: it would
  change engine semantics used by movement, touch, and OOP code, far beyond the
  two rendering fixes.
