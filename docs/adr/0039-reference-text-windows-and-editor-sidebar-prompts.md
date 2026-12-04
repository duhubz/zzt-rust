# 0039 — Reference text windows and editor sidebar prompts

- Status: Accepted (Milestone 34; accepted 2026-11-10; implemented 2026-11-09)
- Date: 2026-11-09
- Owners: zzt-port contributors

## Context

Milestone 28 and ADR 0031 aligned the play, monitor, and editor sidebars, but
two UI areas remained centered modals rather than the reference layout:

- Text windows used a centered ratatui `Block` sized to the content. The title
  was drawn in the top border, the frame used `┌─┐`/`└─┘`, and the content
  offsets were off by one. DIV-042 recorded this as an accepted cosmetic
  difference, but the acceptance did not reflect the actual visual gap.
- Editor selection dialogs (stat settings, category lists, yes/no and string
  prompts, board information) were centered modals. The reference draws
  `SidebarPrompt*` widgets in the editor's 20-column sidebar
  (`SRC/GAME.PAS:427-644`) and uses selectable text windows for board
  information and board lists (`SRC/EDITOR.PAS:262-350`, `1092-1105`).

The reference initializes every text window once with
`TextWindowInit(5, 3, 50, 18)` (`SRC/ZZT.PAS:160`). The frame occupies 19 rows
(top border at row 3 through the bottom border at row 21), with a title row, a
separator row, and 15 content rows. The inner area is 45 cells wide.

## Decisions

### 1. One reference text-window renderer

`src/tui/text_window.rs` builds the complete 50x19 cell grid from the reference
strings:

- top `╞╤` + 45 `═` + `╤╡`, bottom `╞╧` + 45 `═` + `╧╡`
  (`TextWindowStrTop`/`Bottom`, `SRC/TXTWIND.PAS:647-648`);
- separator ` ╞` + 45 `═` + `╡ ` at `Y + 2`
  (`TextWindowStrSep`, `SRC/TXTWIND.PAS:124`, `649`);
- side rows ` │` + 45 blanks + `│ ` with `$0F` borders
  (`TextWindowStrText`, `SRC/TXTWIND.PAS:650`);
- title centered on the row below the top border with `$1E`
  (`TextWindowDrawTitle`, `SRC/TXTWIND.PAS:102-106`);
- 15 content rows centered on `LinePos`, with the reference `$`/`!`/`:`
  formatting, `»`/`«` selection arrows in `$1C`, separator bullets, and the
  `viewingFile` hints (`SRC/TXTWIND.PAS:147-210`, `652-657`).

The same renderer is used for play OOP text windows, in-game `GAME.HLP`/
`ORDER.HLP`, the menu About/high-score/picker windows, and the editor help,
text editor, board information, and board-list windows. OOP link hints now
appear only after the selection moves onto a `!` line
(`SRC/TXTWIND.PAS:350-358`).

### 2. Editor sidebar prompts

`SidebarPromptYesNo`, `SidebarPromptString`, `SidebarPromptChoice`,
`SidebarPromptSlider`, `SidebarPromptDirection`, and `SidebarPromptCharacter`
are rendered in the editor sidebar at their reference rows. Category selection
(`F1`/`F2`/`F3`) clears sidebar rows 3..20 and lists the category with its
shortcuts (`SRC/EDITOR.PAS:808-842`). Stat settings render in the sidebar with
the category/name header and per-parameter prompts
(`SRC/EDITOR.PAS:405-494`). `PopupPromptString` (board title, new board title,
high-score name) remains a centered popup, matching the reference
(`SRC/GAME.PAS:1055-1096`).

### 3. Text editor cursor and insert indicator

The editor text window uses the reference 50x18 frame, the selected line's
`»`/`«` arrows, and the `$70` cursor at
`TextWindowX + 3 + charPos`, `TextWindowY + (TextWindowHeight div 2) + 1`
(`SRC/TXTWIND.PAS:410-419`). The insert-mode indicator is drawn in the sidebar
at column 77, row 14 (`SRC/TXTWIND.PAS:405-408`).

## Consequences

- DIV-042 is closed. The port now uses the reference text-window geometry and
  frame; the old centered modal geometry is removed.
- Editor selection dialogs are no longer centered modals. The port keeps the
  reference sidebar rows and colors; popups remain modals.
- The text-window open/close animation (`TEXT_WINDOW_ANIM_SPEED = 25`) is not
  implemented; the window appears instantly. Recorded as DIV-106.
- Board-change transition animations (`TransitionDrawBoardChange`,
  `TransitionDrawToFill`, `TransitionDrawToBoard`) are still not implemented.
  Recorded as DIV-107.
- The editor world-load picker still uses a string prompt instead of the
  reference `GameWorldLoad` text-window file list. Recorded as DIV-108.
- The reference `SidebarAnimateLoading` loading animation is not implemented;
  the terminal loads synchronously. Recorded as DIV-109.
- The renderer and sidebar prompt layout are covered by reference-cited unit
  tests, including the frame, title, content offsets, selection arrows,
  separator rows, viewing-file hints, and sidebar prompt rows.

## Follow-up (2026-11-10)

The remaining M34 P3 fidelity items were implemented without changing the
architecture:

- `TextWindowDrawLine` now writes the full 50-character `TTextWindowLine` at
  `X + 4`, matching the reference overflow over the right border and the cells
  beyond the 49-column frame (`SRC/TXTWIND.PAS:160`, `185-187`). The renderer
  writes those overflow cells directly into the frame buffer after drawing the
  window, so the underlying board/menu cells remain visible elsewhere.
- `ListState` carries the `EditorSelectBoard` titles (`Switch boards`,
  `       Board ↑`/`↓`/`←`/`→`, and the element `ParamBoardName`).
- `EditorOpenEditTextWindow`'s sidebar hints and insert indicator are drawn for
  the editor text window (`SRC/EDITOR.PAS:1003-1019`,
  `SRC/TXTWIND.PAS:405-408`).
- Stat settings now use the reference sequential prompts and reference
  bars/strips; the port-only `Text`/`Done` rows and persistent navigation were
  removed. The category menu is shortcut-only with no persistent highlight
  (`SRC/EDITOR.PAS:405-524`, `808-843`).
- The old modal-layout test helpers were replaced by renderer-level tests, and
  the reference-coverage ledger `Port` cells now name exact symbols.

No new divergences were added; these are reference-faithful refinements.

## References

- `SRC/ZZT.PAS:160` — `TextWindowInit(5, 3, 50, 18)`.
- `SRC/TXTWIND.PAS:102-210`, `634-660` — frame, title, content, formatting,
  selection arrows, and viewing-file hints.
- `SRC/TXTWIND.PAS:370-516` — `TextWindowEdit` cursor and insert indicator.
- `SRC/GAME.PAS:427-644` — `SidebarPrompt*` and `PromptString`.
- `SRC/GAME.PAS:1055-1096` — `PopupPromptString`.
- `SRC/EDITOR.PAS:262-350`, `405-494`, `808-842`, `1092-1105` — board
  information, stat settings, category selection, and board lists.
- `docs/divergences.md` — DIV-042, DIV-106, DIV-107, DIV-108, DIV-109.
- `docs/adr/0039-reference-text-windows-and-editor-sidebar-prompts.md` — scope and acceptance criteria.
