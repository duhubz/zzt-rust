# 0066 - Editor draw-proc redraw sites and title refresh ordering

## Status

Accepted and signed off by the human on 2026-12-02. Records the editor behavior
implemented by `b54d8bc` (P1.1, E8-1), `eb11eac` (P7.1, E8-2/E8-3), and
`b672289` (P7 review fixes). Amends ADR 0011/0038 for the editor draw-proc scope
and ADR 0061/0062 for the screen-buffer boundary; no supersession.

## Context

ZZT's editor does not render from a separate model. `BoardDrawTile` runs the
element's `DrawProc` (`SRC/GAME.PAS:380-399`), and several draw procedures have
stored side effects: `ElementStarDraw` increments the tile's stored color and
wraps `$0F` to `$09` (`SRC/ELEMENTS.PAS:669-675`). The editor therefore changes
saved bytes as the author paints and switches boards.

Three audit findings covered this:

- **E8-1/Round 8:** the port's editor renderer only read tiles, so opening and
  saving `TIMER.ZZT` left a star at `$0F` where DOS writes `$09`.
- **E8-2/Round 8:** `EditorDrawSidebar` runs the copied tile's `DrawProc` at
  `copiedX/copiedY` on every sidebar draw (`SRC/EDITOR.PAS:136-140`), mutating
  whatever tile is there; a stat-less Enter copies the tile but not the
  position (`:913-916`). The port only picked a glyph.
- **E8-3/Round 8:** DOS draws the board title only in `EditorDrawRefresh`
  (`:172-185`); `EditorDrawTileAndNeighborsAt` (`:145-156`, called after a tile
  edit at `:187-198`) does not redraw it, so a tile placed on row 1 hides the
  title until the next refresh.

A naive "run every draw proc in the renderer" would also advance stars on the
idle cursor redraw, which DOS drives at CPU-loop speed (`EDITOR.PAS:650-660`);
the resulting stored color has no canonical value. That case is DIV-175
(`ACCEPTED`).

## Decision

1. **The editor frame renderer stays read-only.** `editor::render` never mutates
   tiles. The stored star-color side effect runs only at the explicit reference
   draw sites: editor entry, `L`/`N`/`B`/`T` refresh, Board Info close,
   `EditorPrepareModifyTile`, place/text/SetAndCopy, and `AddStat`. The idle
   cursor redraw is excluded (DIV-175; DIV-181 records the site matrix).
2. **The board title is refresh-only.** `EditorDrawRefresh` writes row 0; tile
   edits, cursor redraws, and `TransitionDrawToBoard` do not. A row-1 tile or
   cursor redraw overwrites the title until the next full refresh.
3. **The sidebar copied-tile preview runs the copied tile's draw procedure at
   `copiedX/copiedY`**, so a copied star advances that cell's stored color.
   Enter on a stat-less tile copies the tile but leaves `copiedX/copiedY`
   unchanged; a copied text tile previews as the element's blank character.

## Consequences

- Editor saves carry the reference star bytes; the port's editor is otherwise
  deterministic, because only the explicit sites run side effects.
- The idle-cursor star drift is not reproduced (DIV-175) and the renderer stays
  safe to call from tests and the headless harness.
- `tests/editor.rs::opening_and_saving_timer_bumps_the_star_color`,
  `editor::tests::editor_draw_sites_bump_star_colors_like_the_reference`,
  `editor::render::tests::sidebar_draw_runs_the_copied_tiles_draw_procedure_at_its_position`,
  and `placing_a_tile_under_the_title_overwrites_it_until_a_refresh` pin the
  behavior; the `editor-main` DOS capture compares the full screen.
- No `.ZZT`/`.SAV`/`.HI` format change beyond the stored star color DOS itself
  writes.

## Alternatives considered

- **Redraw the title every frame** (the old port behavior) — rejected: it hides
  row-1 tiles that DOS erases the title with.
- **Run draw procedures inside the renderer** — rejected: it makes rendering
  mutate state, replays star bumps on arbitrary redraws, and cannot match the
  CPU-speed-dependent idle drift.
- **Treat the star bump as a cosmetic divergence** — rejected: it changes saved
  bytes, which the audit observed directly.
