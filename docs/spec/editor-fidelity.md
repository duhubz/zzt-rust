# Editor fidelity - screen matrix

## Goal

Add a DOS-oracle-backed screen matrix for the reference world editor, plus
CI-safe editor rendering tests. The matrix covers the main editor screen, the
sidebar and marker strips, element menus, board list/info, stat/text editors,
help, prompts, transfer, debug, and `E_LINE` board edges. Any divergence found is
recorded in `docs/divergences.md`, fixed under a `DIV-*` row, and pinned by a
reference-cited test.

## Boundaries

- The `.ZZT` format and ZZT-OOP semantics are unchanged.
- The editor is still launched with `--edit`; the DOS oracle enters the
  reference editor from the monitor with `E`.
- DOS ZZT, worlds, run directories, and dumps stay untracked under
  `test-worlds/dos/`, `extras/differential/build/dos-run/`, and
  `extras/differential/dumps/dos/`.
- The editor screen harness is doc-hidden test infrastructure (ADR 0051), not a
  supported public API.

## Checkpoints

| Group | DOS route | Port state | Regions | Status |
|---|---|---|---|---|
| `editor-main` | Monitor -> `W` load -> `E` | Editor on the monitor's title board (board 0), cursor `(30,12)`, DrawingOff, pattern 1, color `$0E` | Board, Sidebar | `[x]` |
| `editor-strips` | `P` x2, `C` x3 | Marker row and color name updated | Sidebar | `[x]` |
| `editor-elements` | `F1`, wait for `Items:`, capture, Esc | Category menu open | Sidebar | `[x]` |
| `editor-board-list` | `B`, wait for `Menu`, capture, Esc | Board list window | TextWindow | `[x]` |
| `editor-board-info` | `I`, wait for `Board Information`, capture, Esc | Board info window | TextWindow | `[x]` |
| `editor-stat` | `DEMO` board 1: `B`, Down, Enter; move to `(39,10)`; Enter; capture `Room thru passage?`, Esc | Passage stat board list | TextWindow, Sidebar | `[x]` |
| `editor-text` | `F4`, type `HELLO`, capture, Esc | Text-entry mode | Board, Sidebar | `[x]` |
| `editor-help` | `H`, wait for `World editor help`, capture, Esc | Editor help window | TextWindow | `[x]` |
| `editor-prompt-clear` | `Z`, wait for `Clear board?`, capture, Esc | Yes/no prompt | Sidebar | `[x]` |
| `editor-prompt-new` | `N`, wait for `Make new world?`, capture, Esc | Yes/no prompt | Sidebar | `[x]` |
| `editor-prompt-save` | `S`, wait for `Save world:`, capture, Esc | Sidebar save prompt | Sidebar | `[x]` |
| `editor-prompt-quit` | `Space`, `Q`, wait for `Save first?`, capture, `N` | Save-first prompt | Sidebar | `[x]` |
| `editor-transfer` | `T`, wait for `Transfer board:`, capture, Esc | Transfer prompt | Sidebar | `[x]` |
| `editor-debug` | `?`, type `HEALTH`, capture, Esc | Debug prompt | Sidebar | `[x]` |
| `editor-edge` | `1ENCY3C`: enter editor, `B`, Down, Down, Enter to board 2, capture the board edge | `E_LINE` edge glyphs (top/left/right/bottom) | Board | `[x]` |

The DOS editor route loads the world through the `W` picker first. The startup
world is loaded with `titleOnly = true`, which sets `IsSave` and
`BoardCount = 0` (`SRC/GAME.PAS:737-741`); `EditorLoop` refuses that state and
creates a new world (`SRC/EDITOR.PAS:621-624`). `GameWorldLoad` uses
`titleOnly = false` (`SRC/GAME.PAS:829-866`), so the editor can edit the world.

The `editor` checkpoint group is a standalone run. The driver rejects combining
`editor` with any play or picker group, skips the play capture when no play group
is requested, and re-raises an editor capture failure so a partial run cannot
report `"status": "ok"`. `tests/dos_oracle.rs` treats the board capture as
optional, requires every expected editor group recorded in `meta.json`, and
counts a missing group as P2.

## Workstreams

### A - Port-side headless harness

- [x] Add `editor::ui::HeadlessEditor` (ADR 0051) with `handle_key`, `editor`,
  `has_modal`, `quit`, and `render`.
- [x] Add `tests/harness/snapshot.rs::snapshot_editor`.
- [x] Add `tests/editor_screens.rs` CI-safe rendering tests.

### B - DOS oracle driver

- [x] Add the `editor` checkpoint group with the `editor-main` pilot.
- [x] Add the remaining editor sub-checkpoints.
- [ ] Add repeatability checks for the static groups.

### C - Rust comparisons and guards

- [x] Compare `editor-main` board and sidebar in `tests/dos_oracle.rs`.
- [x] Compare the remaining editor groups.
- [x] Add the `editor_screen_matrix_covers_the_spec_groups` coverage guard.

### D - Fixes and docs

- [x] DIV-164: editor `E_LINE` edge glyph.
- [x] DIV-165: editor marker-row background.
- [x] DIV-166: editor help content through `ZZT.DAT`.
- [x] DIV-167: editor save prompt layout.
- [x] DIV-168: editor debug prompt background.
- [ ] Record/fix any further `DIV-*` rows found by the expanded matrix.
- [x] ADR 0051 and this spec.
- [x] DIV-044: editor cursor blink now uses the reference 15-hundredths
  `TickTimeCounter` with `(cursorBlinker + 1) mod 3` and a separate 16 ms input
  poll (ADR 0054). The DOS editor checkpoints capture the cursor at a fixed tick
  count, so the cursor phase remains normalized; the cadence now matches.

## Verification

```text
powershell -ExecutionPolicy Bypass -File extras/differential/run-dos-oracle.ps1 -Worlds DEMO,1ENCY3C -Checkpoints editor
cargo test --test editor_screens
cargo test --test dos_oracle -- --ignored --nocapture
powershell -ExecutionPolicy Bypass -File scripts/check.ps1
```

The editor-only DOS run writes `editor-*-a/b`, `meta.json` with
`"status": "ok"`, and the expected/completed group lists; the Rust comparison
reports `P1 0, P2 0` for every group and fails if a recorded group is missing.

## References

- `SRC/EDITOR.PAS` - editor loop, sidebar, prompts, stat/text editors, board
  list/info, help, transfer, and `E_LINE` drawing.
- `SRC/GAME.PAS` - `SidebarClear`, `BoardDrawTile`, `BoardEnter`, `WorldLoad`,
  `GameWorldLoad`, and the monitor `E` entry.
- `SRC/ELEMENTS.PAS` - `ElementLineDraw`.
- `docs/adr/0048-dos-oracle-automation.md` - DOS oracle policy.
- `docs/adr/0051-headless-editor-screen-harness.md` - headless editor harness.
- `1ENCY3C.ZZT` board 2 - official corpus board with `E_LINE` tiles on all four
  board edges, used by the `editor-edge` checkpoint.
