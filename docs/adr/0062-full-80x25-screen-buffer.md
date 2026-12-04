# 0062 - Full 80x25 screen buffer

## Status

Accepted and finalized 2026-11-19 under the full-screen buffer plan's
2026-11-19 approval. Phases 1-4 landed the buffer, recording, renderer switch,
and overlay/special-case work; Phase 5 finalized this record and the docs; Phase
6 completed verification and removed the test-only comparison. This
ADR **amends** ADR 0061 (which deferred the full 80x25 buffer) and ADR 0011
(render-time darkness); it does not supersede either. ADR 0061 remains the
board-only milestone record. Amended 2026-11-30 by P4.9: text-window line
overflow beyond the restored columns is recorded into the buffer so the DOS
close residue survives (DIV-215).

Phase 1 landed 2026-11-19: `BoardScreen` became an 80x25 `ScreenBuffer`, the
engine draw log became ordered 0-based `ScreenEvent`s (board draws are mapped
from 1-based board coordinates at record time), and `ScreenBuffer::rebuild`
initializes every cell from live state, including the 20-column sidebar and the
message row. The play renderer still uses the live sidebar/message paths, so
there is no visible change; the text-window snapshot is a `BoardSnapshot`
(narrowed to the reference region in Phase 4).

Phase 2 landed 2026-11-19: the engine records base-screen writes at the
`GameUpdateSidebar`, `ElementMessageTimerTick`, and monitor row-5 sites.
`engine::screen::play_sidebar_cells` is the single `GameDrawSidebar` +
`GameUpdateSidebar` layout shared by the live renderer and the buffer, so the
snapshot and the live screen cannot drift; Phase 3 narrowed the per-call
recording to the reference `GameUpdateSidebar` segment writes
(`game_update_sidebar_cells`). `EngineState` mirrors the reference
process globals `SoundEnabled` and `DebugEnabled`, which the sidebar snapshot
needs; the TUI keeps `GameFlow` as the source and mirrors it into the engine.
`EngineState::record_transition_fill` records `TransitionDrawToFill`
(`SRC/GAME.PAS:358-364`); `EngineState::draw_board_change` records the
`#219`/`$05` board-change fill before the border/board redraw (`1301-1305`),
while a debug `DARK` toggle calls only `draw_board_transition` (`1396`), and
`Engine::record_world_load_fill` records the `#219`/`$44` `GameWorldLoad` fill
(`867`) for the picker/restore paths. `Engine::close_sidebar_yes_no_prompt`
and `close_sidebar_string_prompt` record the post-key row clears for
`SidebarPromptYesNo` (`611-629`, `627`) and `SidebarPromptString` (`631-644`,
`641-643`); `apply_play_key` and `handle_menu_key` call them when the
end-game/save/quit prompts close. `render::monitor_static_sidebar_cells` is the
monitor base-screen snapshot (`GameDrawSidebar` monitor branch, `1456-1482`,
plus the monitor-entry `Pick a command:` row, `1503-1506`), and
`ScreenBuffer::rebuild_monitor_with_sound` stores it so `PlayUi` uses the
monitor layout on `Screen::Menu`; the quit prompt and port-only notice remain
overlays. The play renderer is still live, so there is no visible change.

Phase 3 landed 2026-11-19: the play and title/monitor renderer draws the base
screen from `ScreenBuffer` (`render::sidebar_lines_from_screen`; the board
renderer already carries the message row), and the live sidebar/message
fallbacks are gone from `tui::draw`. Phase 4 landed 2026-11-19: the text-window
snapshot is narrowed to the reference rows 3-21 x columns 5-54
(`TXTWIND.PAS:114`, `139-142`), the prompt open clears are recorded
(`SidebarPromptYesNo` rows 3-5, `SidebarPromptString` rows 3-5,
`GameDebugPrompt` rows 4-5), and `GameDebugPrompt`'s post-close row clears
precede its `GameUpdateSidebar` refresh. The DIV-158/DIV-160 special cases are
removed: `sidebar_health_frozen`/`displayed_health` are gone (the rebuild uses
live health, and stale cells come only from the buffer), and the monitor
static-sidebar mode check is gone (the monitor-exit clear stays in the buffer
while a modal is open, and the TUI rebuilds the monitor sidebar only on a
`GamePlayLoop` re-entry or a screen change). `engine::screen::game_update_sidebar_cells`
records only the cells `GameUpdateSidebar` writes (`SRC/GAME.PAS:1091-1147`)
instead of rewriting the full 20x25 sidebar, so a shorter value's trailing cell
keeps its previous attribute; `record_sidebar` uses it and
`play_sidebar_cells` remains the `GameDrawSidebar` + `GameUpdateSidebar` rebuild
layout. `ScreenBuffer::from_draw_log` seeds that layout before applying the
recorded segment writes. The game-over message is no longer a renderer overlay;
`ElementPlayerTick`'s `DisplayMessage`/timer writes it into the buffer
(`SRC/ELEMENTS.PAS:1340-1347`, `67`). Overlays stay above the buffer (text
windows, prompts, `Pausing...`/`Saved`, the port-only monitor notice,
configuration, too-small, paused blink, SGR blink, and the cursor). DIV-158/
DIV-160 are buffer consequences in the renderer; the rebuild-path special cases
were removed in Phase 4. The DOS oracle now compares the pause sidebar and the dark/torch
sidebar health cells exactly; the full run reports `P1 0, P2 0, P3 6659` with
the four documented DOS-only failures unchanged, the differential reports 25/25,
and the editor screens are unchanged.

Phase 4's full oracle run reports `P1 0, P2 0, P3 7240` over 46 worlds with the
same four documented DOS-only failures; the targeted `pickers` rerun compares
`world-picker`, `saved-picker`, and `highscores` at `static 1431/1431`
(`P1 0, P2 0, P3 0`), and the differential reports 25/25. Phase 5 finalized this
ADR and the docs with no production code change, so those results stand.

Phase 6 landed 2026-11-19: the test-only live-vs-buffer comparison
(`tests/full_screen.rs`) was removed at closeout; the committed `CLONE.ZZT`
residue test remains, and the focused sidebar/message/prompt tests, the
differential, and the DOS oracle are the standing evidence. Verification
reports `scripts/check.ps1` "All checks passed" (1079 library tests, 2 ignored;
reference-coverage guard 284/284), the guard 8/8, `cargo test --test handoff`
2/2, the full Reconstruction differential 25/25, the full DOS oracle 50 worlds
captured and 46 compared at `P1 0, P2 0, P3 6712` with the same four documented
DOS-only failures (`2ENCY3C`, `OnAMoon`, `panning`, `FORELISE`), and
`cargo test --test editor_screens` 44/44. The registry is unchanged.

## Final behavior

- The base game screen is one persistent 80x25 `ScreenBuffer`: board columns
  0..60, sidebar columns 60..80, and message row 24 (board row 25). The buffer
  stores draw-time appearances from ordered 0-based `ScreenEvent`s; a later
  undrawn mutation does not change an earlier cell.
- `ScreenBuffer::rebuild`/`rebuild_monitor_with_sound` initialize every cell from
  live state on load, board change, play start, and monitor enter/re-entry.
  `engine::screen::game_update_sidebar_cells` records only the cells
  `GameUpdateSidebar` writes (`SRC/GAME.PAS:1091-1147`), so a shorter value's
  trailing cell keeps its prior attribute; `play_sidebar_cells` is the shared
  `GameDrawSidebar` + `GameUpdateSidebar` rebuild layout. `GameUpdateSidebar`
  is a no-op unless `GameStateElement = E_PLAYER` (`SRC/GAME.PAS:1096`), so
  `EngineState::sidebar_active` suppresses sidebar recording on the title/
  monitor screen (`1622`), where monitor/title counter ticks must not overwrite
  the monitor sidebar; `leave_monitor`/`begin_play` restore `E_PLAYER`
  (`1679`). Prompt and clear-line writes stay unguarded, as in the reference.
- The play and title/monitor renderer draw the base screen from the buffer
  (`board_lines_from_screen` and `sidebar_lines_from_screen`).
- Overlays stay above the buffer: text windows, sidebar prompts, `Pausing...`/
  `Saved`, the port-only monitor notice, configuration, too-small, paused blink,
  SGR blink, and the cursor. A text window saves the reference region (rows
  3-21 x columns 5-54, `TXTWIND.PAS:114`, `139-142`) at open and restores it at
  close; prompt overlays record the reference open clears, and the post-close
  clears/sidebar refresh are recorded before the next write.
- `TextWindowDrawLine` writes up to 50 characters from screen column 9
  (`TXTWIND.PAS:160`, `185-187`), reaching column 58 for a plain line (and
  further for `!` text). `TextWindowDrawClose` restores only columns 5-54
  (`129-145`), so columns 55 and later keep the last drawn line as residue. The
  overlay renderer records those overflow cells into the buffer; column 54 is
  restored normally. The fixed-content menu DOS checkpoints skip only the
  residue columns 55-58 (P4.9, DIV-215).
- DIV-158/DIV-160 are buffer consequences. `#ENDGAME` records no sidebar write
  (`SRC/OOP.PAS:695-697`), so the pre-death health stays until the next
  `GameUpdateSidebar`; the monitor exit records `SidebarClearLine(5)`
  (`SRC/GAME.PAS:1600-1601`) and the TUI keeps it while a modal blocks the loop.
  The `sidebar_health_frozen`/`displayed_health` model and the monitor
  static-sidebar mode check were removed in Phase 4.
- The speed screen is not an overlay: its editable `SidebarPromptSlider` rows
  21-23 and marker are recorded on every key (`Engine::record_speed_slider`,
  `SRC/GAME.PAS:458-499`).
- The DOS oracle compares static sidebar/message cells exactly (the pause
  sidebar and dark/torch health are included); the dynamic-cell classification,
  the DOS blink-bit mask, and the four documented DOS-only failures remain.

### Deferred: modal and text-window chrome in the buffer

Text-window chrome/content and sidebar-prompt chrome remain overlays. The Phase
0 inventory and the Phase 3/4 tests and DOS checkpoints found no mismatch that
requires buffering them, so that extension stays deferred (as in the
alternatives). The one exception is the line overflow beyond the restored
region: P4.9 records those cells into the buffer so the DOS close residue
survives (DIV-215). Revisit only if a specific oracle mismatch shows the overlay
path cannot reproduce a reference write ordering.

## Context

ADR 0061 added a persistent 60x25 board-only `BoardScreen`. The board reproduces
the reference's incremental `BoardDrawTile`/`DrawPlayerSurroundings` behavior,
including the torch residue (DIV-174) and the undrawn `$7F` damage flash
(DIV-152). The sidebar and message row were left on live-state renderers.

That leaves a fidelity gap. The reference writes the sidebar incrementally
(`GameUpdateSidebar`, `GAME.PAS:1091-1147`; `SidebarPrompt*`,
`GAME.PAS:611-644`; `GameDebugPrompt`, `GAME.PAS:1354-1409`; `#GIVE`/`#TAKE`,
`OOP.PAS:655-691`) and the message row incrementally (`DisplayMessage`,
`GAME.PAS:1149-1161`; `ElementMessageTimerTick`, `ELEMENTS.PAS:62-78`;
`BoardDrawBorder`, `GAME.PAS:401-414`; `GamePromptEndPlay`,
`ELEMENTS.PAS:1302-1313`). A value that changes without a write stays stale on
the DOS screen; the port currently shows the live value.

DIV-160 (stale pre-death health) and DIV-158 (monitor sidebar row 5 while a
modal is open) are special-case fixes for this class. A full-screen buffer
generalizes them.

## Decision

- Extend the persistent buffer to a **full 80x25** `ScreenBuffer` for the
  **base game screen**: 60x25 board, 20-column sidebar, message row (row 25),
  title/monitor sidebar, game-over border/message, and transition fill.
- Keep blocking/modal UI and port-only UI as **overlays**, not buffer writes:
  text windows (OOP/scroll/help/About/high scores/pickers), sidebar prompts
  (yes/no, string, debug), the port-only configuration screen and too-small
  overlay, paused blink, SGR blink, and cursor. When an overlay closes, record
  the reference's post-close base-screen refresh/restore (board restore for text
  windows; sidebar refresh for prompts) so the buffer matches.
- Store the **appearance at draw time**. A screen event carries the glyph and
  DOS attribute at the reference call; a later undrawn mutation must not change
  an earlier event. The TUI drains events after each engine entry point that can
  record writes, not once per cycle.
- Record base-screen writes at the reference sites in
  `docs/adr/0062-full-80x25-screen-buffer.md`:
  - sidebar: the reference `GameUpdateSidebar` segment writes at its call
    sites, including `#GIVE`/`#TAKE`, monitor sidebar writes/clears, and the
    prompt open/close clears. A full 20x25 snapshot is the rebuild layout
    (`play_sidebar_cells`), not the per-call recording. The reference
    `Saving...` transient, the `WorldLoad` version-warning rows, and the
    startup-filename row have no distinct port write; they remain documented
    gaps (Phase 0 flags 5 and 9), not buffer writes;
  - message row: `DisplayMessage` add/remove, `ElementMessageTimerTick`
    draw/clear, `BoardDrawBorder`, and `GamePromptEndPlay`;
  - transition fill/border;
  - prompt post-close sidebar refresh.
- Rebuild the full screen from live state on load, board change, play start, and
  monitor enter/exit. The live board remains the gameplay and `.SAV` source of
  truth; `ScreenBuffer` and screen events are runtime-only and are not saved.
- Keep the text-window board-only snapshot/restore. The reference saves rows
  3-21 × cols 5-54 (`TXTWIND.PAS:108-127`, save at `114`; restore at `139-142`),
  which does not cover the sidebar or message row. Phase 4 narrowed
  `BoardSnapshot` to that exact region.
- Keep the editor renderer untouched.
- Tighten the DOS oracle selectively: compare static sidebar/message cells
  exactly; keep the dynamic-cell classification, the DOS blink-bit mask, and the
  four documented DOS-only failure handling. Remove normalizations only when the
  buffer proves them redundant and the oracle rerun confirms it.
- Remove the DIV-158/DIV-160 special-case code when the buffer reproduces the
  behavior. Keep the tests that pin the stale-health and monitor-sidebar-row
  behavior, keep the DIV rows `CLOSED`, and update their notes to say the buffer
  generalizes the fix. If the buffer does not cover a specific state, implement
  the behavior through buffer writes instead of deleting it. Phase 4 removed
  `sidebar_health_frozen`/`displayed_health` and the monitor static-sidebar mode
  check after the buffer tests and the DOS oracle confirmed the behavior.
- The full-screen buffer does not include port-only UI, the exit banner
  (`GamePrintRegisterMessage` is stdout), the name-entry `PopupPromptString`
  board overlay, or the editor.

## Amendment to ADR 0061

ADR 0061's board-only scope is extended, not superseded. Its draw-time
appearance rule, `draw_events` log, board residue/`$7F` behavior, and text-window
board restore remain in force. What changes is that the persistent buffer now
also covers the 20-column sidebar and message row, and the renderer draws those
from the buffer instead of live state. ADR 0061's deferred full 80x25 buffer is
now this decision.

## Amendment to ADR 0011

ADR 0011's render-time darkness predicate still runs at draw time for board
cells and still governs the editor and initial rebuild. The board and sidebar
now show the appearance last drawn between draws, not a per-frame recomputation.

## Consequences

- Stale sidebar and message-row cells become observable and intentional, matching
  the reference's incremental writes. DIV-158/DIV-160 become buffer consequences
  instead of renderer special cases.
- The base screen is one persistent surface; text windows and prompts remain
  overlays with recorded post-close refreshes.
- A missed base-screen write leaves a stale/wrong cell. The Phase 0 inventory,
  focused tests, the differential, and the DOS oracle are the mitigations; the
  test-only comparison harness was removed at closeout.
- The DOS oracle can compare static sidebar/message cells more strictly; dynamic
  cells and the four documented DOS-only failures remain normalized.
- No `.ZZT`/`.SAV` format change and no gameplay, ZZT-OOP, input, timing, sound,
  or stat-semantics change. The buffer is display-only.
- Port-only UI stays outside the buffer; the buffer remains a DOS-faithful model
  of the base game screen.

## Alternatives considered

- **Sidebar/message-only extension.** Smaller, but keeps a hybrid model with more
  special cases and a less faithful single-screen model. Rejected in favor of the
  full 80x25 base screen.
- **Buffer text-window chrome/content and prompts too.** More faithful for
  transient write ordering, but a much larger draw-site inventory and a second
  implementation of already-checkpointed modal renderers; it also collides with
  port-only overlays. Deferred unless the Phase 0 inventory or oracle finds a
  specific mismatch that requires it.
- **Keep the live sidebar/message renderer.** Rejected: it cannot reproduce
  stale cells and keeps DIV-158/DIV-160 as special cases.
- **Recompute appearances at drain time.** Rejected: a later undrawn mutation
  would change an earlier write, breaking the stale-cell behavior.
- **Ship a second rendering mode.** Rejected: only a test-only comparison path is
  allowed.
