# 0031 — Reference sidebar palette and input fidelity

- Status: accepted
- Date: 2026-11-07
- Owners: zzt-port contributors

## Context
The play and monitor sidebars were drawn as a single white-on-black run, while
the reference fills blank cells and the border with `$11` and writes each
segment with `$1F`/`$1E`/`$70`/`$30`/`$1B`/`$16` attributes
(`SidebarClearLine`, `SRC/GAME.PAS:112-115`; `GameDrawSidebar`,
`SRC/GAME.PAS:1422-1482`). The editor already had per-segment attributes, but
its blank/border style was white-on-black instead of `$11`
(`EditorDrawSidebar`, `SRC/EDITOR.PAS:89-143`).

Movement also used arrows plus WASD, and only uppercase `S` opened the save
prompt. The reference maps arrows and keypad `8`/`4`/`6`/`2` to movement
(`InputUpdate`, `SRC/INPUT.PAS:217-234`) and uses `UpCase(InputKeyPressed)` in
the play loop (`SRC/ELEMENTS.PAS:1407`, `1435`), so both `s` and `S` save.

The editor rendered only in color, the debug readout had no explicit
attribute, and text-window content used `$0F` instead of the reference `$1E`
content color (`TextWindowDrawLine`, `SRC/TXTWIND.PAS:155-186`).

## Decision
- Add attribute-aware sidebar cell builders. Fill blank cells and the border
  with `$11`; apply the reference per-segment attributes for play, monitor,
  and editor. Keep `dos_style` as the single color/monochrome mapping point.
- Port the reference monitor layout: `Pick a command:` at local column 2 with
  `$1B`, the command rows at the reference columns, the speed slider prompt at
  column 6 and marker at column `7 + TickSpeed`, and the `Quit ZZT? ` prompt at
  column 3 with `$1F` and a `$1E` underscore.
- Map movement to arrows and keypad `8`/`4`/`6`/`2` only; remove WASD from play
  and editor. Both `s` and `S` open the save prompt.
- Add `RenderOptions` to the editor renderer and `editor::ui::run_with_options`;
  `main` carries the session video mode across the editor handoff. `--edit`
  still starts in color, and the existing `run` wrapper keeps color.
- Draw the debug readout with `$1E` and text-window content with `$1E`.
- Add tests for the sidebar attributes, input mapping, editor monochrome
  rendering, and text-window colors.

## Consequences
- The play, monitor, and editor sidebars now use the reference blue
  background/border and per-segment attributes in color mode. Monochrome uses
  the existing `VideoWriteTextBW80` mapping, so `$11` (dark foreground with a
  color) becomes light gray on black.
- WASD no longer moves the player or the editor cursor; keypad users can still
  use `8`/`4`/`6`/`2`. Lowercase `s` now saves instead of moving down.
- The editor follows the session color/monochrome choice across a menu editor
  handoff. A direct `--edit` launch starts in color.
- Text-window content changes from `$0F` to `$1E` for actual text windows
  (the help viewer, the `.HLP` text editor, and high-score/name-entry), and the
  paragraph base style fills the inner row so cells past a short line keep
  `$1E`. Editor prompt/list/stat/board-info modals keep the port's `$0F`
  content style; the reference `PopupPromptString` uses `$4F`/`$4E`
  (`SRC/GAME.PAS:1059-1067`), a pre-existing divergence. The frame remains
  `$0F` and the title remains `$1E`.
- Monochrome text tiles follow `BoardDrawTile`'s `background * 16` attribute
  (`SRC/GAME.PAS:387-392`), so a text glyph is black on its light-gray
  background instead of white on light gray; color mode keeps the white
  foreground.
- Sidebar counters include the reference trailing spaces, unheld key slots are
  `$1F` spaces, and the editor pattern/color marker strip is cleared to `$1F`
  (`SRC/GAME.PAS:1105-1134`; `SRC/EDITOR.PAS:718-727`).
- Public API: `src/editor/render.rs` gains `_with_options` variants while
  keeping the existing wrappers; `editor::ui::run_with_options` is the
  option-aware entry point. `TuiOutcome::Edit` is unchanged.
- Divergences: the terminal blue is an RGB approximation of CGA `$11`; the
  quit-prompt underscore uses the reference `$9E` attribute with a 267 ms
  software blink because `ratatui` has no blink; high-score windows keep
  scroll-only display instead of the reference selection cursor; shift+arrow
  shooting remains Space-only. The monitor `C` Configure row was a port addition
  and was removed on 2026-11-09.
- No `.ZZT`/`.SAV`/`.HI` format or ZZT-OOP change.

## Alternatives considered
- Keep the uniform white-on-black sidebar — rejected; the reference palette is
  a visible fidelity gap and the approved Milestone 28 scope includes it.
- Keep WASD as an alias — rejected; the reference only maps arrows/keypad, and
  lowercase `s` must save.
- Give the editor a separate palette instead of `RenderOptions` — rejected;
  one `dos_style` path keeps color and monochrome consistent.
- Change only high-score/name-entry text colors — rejected in favor of the
  shared reference `$1E` content color for every text window.
