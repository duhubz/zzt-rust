# 0041 — Reference loading indicator

- Status: Accepted (implemented 2026-11-10); the startup Option A strategy is
  superseded by ADR 0065 (title-only startup, 2026-11-30)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

DIV-109 recorded that the port loaded worlds synchronously before the terminal
opened, while the reference `WorldLoad` shows a progress indicator during the
load (`SRC/GAME.PAS:691-761`). The approved parity plan chose the
progress-aware loader (Option B): a callback fires once per board read, and the
reference `Loading.....`/spinner is rendered while that callback runs.

Reference details:

- `WorldLoad` clears sidebar rows 4 and 5, writes `Loading.....` at
  `VideoWriteText(62, 5, $1F, ...)`, and calls the nested
  `SidebarAnimateLoading` before every board read (`SRC/GAME.PAS:706-709`,
  `743-748`).
- `SidebarAnimateLoading` writes the eight-frame spinner at
  `VideoWriteText(69, 5, ProgressAnimColors[i], ProgressAnimStrings[i])` and
  advances the frame modulo 8 (`SRC/GAME.PAS:697-701`).
- `ProgressAnimColors` is `$14,$1C,$15,$1D,$16,$1E,$17,$1F`; the frames are
  `....|`, `...*/`, `..*.-`, `.*..\`, `*...|`, `..../`, `....-`, `....\`
  (`SRC/GAME.PAS:89-91`).
- `VideoWriteText` coordinates are 0-based (the inline computes
  `y * 80 + x`), so column 62/row 5 and column 69/row 5 map directly to the
  port's 80-column screen; the sidebar starts at absolute column 60.

## Decisions

### 1. Progress-aware loaders

`world::parse_world_with_progress` invokes a callback once per board, in order,
before that board is parsed. `parse_world` delegates to it with a no-op
callback, so its output is unchanged. `Engine::load_game_with_progress` and
`Editor::load_with_progress` use the same callback for `.SAV` and editor `L`
loads.

### 2. Terminal-free loading renderer

`src/tui/loading.rs` owns the animation state and the reference cell layout:

- sidebar row 4 is blank (`SidebarClearLine(4)`);
- sidebar row 5 starts with `Loading.....` in `$1F` at local column 2
  (reference column 62), and the five-character spinner overwrites local
  columns 9-13 (reference columns 69-73) in the current frame color;
- both rows use the `$11` border/blank attribute elsewhere.

`run_loading` draws the rows before each board read and clears them after the
load, whether it succeeds or fails. A terminal smaller than 80x25 skips the
loading draw, so the existing too-small overlay path (ADR 0029) is unchanged.

### 3. Wiring

- Startup loads the title-only world through `tui::load_world_with_indicator`,
  which opens a temporary alternate-screen terminal for the indicator and
  restores it before the main TUI starts. ADR 0065 supersedes the earlier Option
  A full-load startup: the parser reads only board 0 and sets `IsSave`, matching
  the reference's one-frame title-only load; the first `P` reloads the full
  world through the same indicator.
- Menu Play, restore, the world picker, and the `PlayCurrent` reload use the
  same indicator.
- The editor defers an accepted `L` load to its terminal loop, draws the
  indicator while parsing, and then applies the reference messages and
  `PauseOnError` behavior.

## Consequences

- DIV-109 moves to `CLOSED`, pinned by the parser/engine callback tests, the
  loading row/frame tests, and the `.ZZT`/`.SAV` loader tests.
- Startup briefly shows a blank loading screen before the menu; the reference
  shows the title screen behind the indicator. The title-only load now advances
  the spinner once, like the reference.
- Loading is still synchronous; the indicator advances once per board, not on a
  timer, so very fast loads may show only one frame. That matches the reference
  callback placement.
- No public `.ZZT`/`.SAV` format or ZZT-OOP behavior changes.
