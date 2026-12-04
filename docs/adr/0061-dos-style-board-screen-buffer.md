# 0061 - DOS-style board screen buffer

## Status

Accepted 2026-11-18 under the screen-buffer plan's 2026-11-18 pre-approval.
Final 2026-11-18 after Phases 0-3a and the closeout. It **amends** ADR 0011
(render-time darkness and torch lighting); it does not supersede it. The
board-only 60x25 scope is final for this milestone; a full 80x25 screen buffer
remains deferred. The test-only live-vs-buffer comparison was removed at
closeout once the buffer became authoritative; the committed `CLONE.ZZT` residue
test remains. Phase 1 landed the additive infrastructure on 2026-11-18
(`src/engine/screen.rs`, `EngineState::draw_events`/`record_draw`,
`tui::render::BoardScreen`, `PlayUi` drain/rebuild) with no visible change.
`CellAppearance` also records whether a cell took the text branch and whether it
was `E_TEXT_WHITE`, so Phase 3 can reproduce the reference monochrome text
attribute (`background * 16` for colored text, `$0F` for white text) instead of
mapping the color attribute through `bw_attribute`.

Phase 2 landed the draw-site audit on 2026-11-18. Every play-mode
`BoardDrawTile`/`DrawPlayerSurroundings` site in the plan's inventory except the
torch-expiry rectangle (still Phase 3) now calls `EngineState::record_draw`
(directly or through `draw_board_tile`, `draw_board_border`,
`record_board_border`, `draw_player_surroundings`, and the `MoveStat` torch
boundary), including `AddStat`/`RemoveStat`/`MoveStat`, `BoardDamageTile`,
`TransitionDrawToBoard`, the transporter tick, the bomb phases, energizer expiry,
debug `DARK`/`ZAP`, torch use at the ticking stat's position, the re-enter and
paused raw-move rectangles, and `OopPlaceTile`. `#CHAR` draws through a new
additive `OopHost::object_char_changed(stat, ch)` callback that sets `P1` before
recording. The message border paths record their cells without the reference star
draw-proc side effect so Phase 2 stays additive; the transition path keeps the
existing star advance. A test-only live-renderer comparison with a per-fixture
expected-difference allowlist pins that the buffer matches the color renderer on
the committed fixtures; the one allowlisted case was the DIV-152 damage flash
(removed when Phase 3 made the buffer authoritative).
Phase 2 keeps the port's existing star draw-proc approximation (the odd-`P2`
tick, the `MoveStat` follow-up, and transitions advance; other recorded star
sites use the current color), so the buffer matches the live renderer. Folding
the star proc into the shared draw helper remains a future change; the closeout
records it as a documented approximation.
No draw site is rendered yet, so there is no visible change and the full
Reconstruction differential still reports 25/25 traces.

Phase 3 landed the renderer switch on 2026-11-18. The play board now draws from
`BoardScreen` through `tui::render::board_lines_from_screen`; monochrome colored
text keeps `background * 16` and `E_TEXT_WHITE` keeps `$0F` via the stored
`text`/`text_white` flags, and the paused off-phase redraws a non-player tile from
live state as `BoardDrawTile` does. The editor renderer is unchanged. `EngineState::tick_torch_at(x, y)` records the phase-0
`DrawPlayerSurroundings` rectangle around the ticking stat at expiry, so a clone's
expiry leaves stat 0's lit cells stale (DIV-174) and stat 0's expiry covers the
lit ellipse. The broad `$7F` override is removed; the buffer keeps the last drawn
`$1F` after `DamageStat(0)` until a later draw touches the cell (DIV-152), while a
statless dummy or clone authored with `$7F` renders `$7F`. Test-only harnesses
keep the same screen from the engine's ordered draw log: the trace replay rebuilds
the buffer at the pinned tick after its `PlacePlayer` setup (the oracle mutates
the board and its subsequent `TransitionDrawToBoard` redraws it), then applies
each entry point's draws. A committed synthetic `CLONE.ZZT` fixture pins the
clone-expiry residue. The full
Reconstruction differential reports 25/25 traces and the DOS oracle still reports
`P1 0, P2 0, P3 6810` with no port panics.

Phase 3a landed the text-window board restore on 2026-11-18. `PlayUi` saves the
board-only buffer when the window opens (after the draws that preceded it,
`TextWindowDrawOpen`, `SRC/TXTWIND.PAS:108-127`, save at `114`), discards draws
while the overlay owns the screen, and restores the saved buffer at close
(`TextWindowDrawClose`, `129-145`, restore at `139-142`) before the interrupted
cycle resumes. A send hyperlink restores the snapshot before
`send_text_window_link` runs, because the reference calls `TextWindowDrawClose`
before `OopSend`/`StartParsing` (`SRC/OOP.PAS:844-849`), so the label's draws land
on the restored board; a label that opens a new window saves it again. The
sidebar and message row are not snapshotted, matching the board-only scope. The
trace replay's `drain_draws`/`apply_text_window_key` helpers mirror the same
save/restore and send ordering for its persistent buffer. The full Reconstruction
differential reports 25/25 traces; the targeted `help` DOS checkpoint (`DEMO`,
`TOWN`) reports `P1 0, P2 0, P3 11` and the closed-window capture confirms the
title is absent. The oracle renders the closed screen from the engine draw log
(`snapshot_play`), so it does not exercise the TUI's restore; that restore is
pinned by `tui::tests::text_window_close_restores_the_board_saved_at_open`,
`text_window_restore_happens_before_the_resumed_cycle`, and
`send_link_draws_land_on_the_restored_board`. The oracle still does not compare
the restored board cell-for-cell because the DOS saved rows reflect the driver's
tick phase while the port replays its own tick count; that limitation is
documented in `tests/dos_oracle.rs`. The live-vs-buffer allowlist harness was
removed at closeout once the buffer became authoritative; the committed
`CLONE.ZZT` residue test remains.

## Context

ADR 0011 made darkness a render-time predicate: the port recomputes every board
cell from live state each frame, and `Engine::tile_visible` mirrors
`BoardDrawTile` (`SRC/GAME.PAS:371-376`). That is correct for a full-frame
renderer, but the reference draws incrementally and the screen keeps whatever
was last written:

- `BoardDrawTile` writes one cell using the live `TorchTicks` and stat 0's
  position (`SRC/GAME.PAS:366-399`).
- `MoveStat` redraws only the old/new cells and the torch surroundings
  (`SRC/GAME.PAS:1006-1053`).
- `DrawPlayerSurroundings` redraws only the rectangle around the requested stat
  (`SRC/ELEMENTS.PAS:1266-1300`).
- At torch expiry the ticking player stat calls
  `DrawPlayerSurroundings(X, Y, 0)` (`SRC/ELEMENTS.PAS:1459-1464`). If stat 0
  expires the torch, its rectangle covers the lit ellipse around stat 0 and
  nothing stale remains. If a clone expires it, the clone's rectangle may not
  cover stat 0's lit ellipse, so those cells keep their previous lit appearance
  until a later draw touches them. That is the torch-light residue documented by
  the Museum of ZZT "Player Clones" article.

A pure live-state renderer cannot reproduce that residue: once `TorchTicks` is
zero, every cell renders dark. The same mismatch affects two smaller cases:

- `DamageStat(0)` sets stat 0's tile to `$7F` without a draw
  (`SRC/GAME.PAS:1175`); the next `ElementPlayerTick` resets `$1F` and draws
  (`SRC/ELEMENTS.PAS:1334-1338`). The screen keeps `$1F`, but a statless
  `E_PLAYER` dummy or a clone authored with `$7F` is drawn as `$7F`.
- `TextWindowDrawOpen` saves the screen rows behind a window
  (`SRC/TXTWIND.PAS:108-127`, save at `114`) and `TextWindowDrawClose` restores
  them (`129-145`, restore at `139-142`).

## Decision

- Add a persistent **60x25 board-only** screen buffer (`tui::render::BoardScreen`)
  that stores the CP437 glyph and DOS attribute **as drawn**. The sidebar,
  message row, prompts, and text-window chrome keep their current renderers. A
  full 80x25 buffer is deferred; the first pass is board-only.
- Add a `draw_events` log and `record_draw` to `EngineState`. Each event carries
  the draw-time appearance (or a snapshot sufficient to compute it without later
  live-state reads), never just a coordinate to recompute later.
- Move the board cell appearance computation (`tile_glyph`/`tile_style`/
  `dynamic_character` inputs) into a shared helper that returns plain
  glyph/color data plus a text-branch flag. It must not depend on terminal or
  `ratatui` types. The flag lets the renderer reproduce the reference
  monochrome text attribute (`background * 16`) from the buffer.
- Record draws at every play-mode reference `BoardDrawTile` site in the plan's
  draw-site inventory. The TUI drains `draw_events` after each engine entry
  point that can record draws, not once per cycle. `#CHAR` reaches the draw log
  through the additive `OopHost::object_char_changed` callback; other OOP tile
  writes already flow through `place_tile`/`remove_stat`.
- Keep the live board authoritative for gameplay and `.SAV`; the buffer is a
  display layer only. A draw event stores the appearance at the reference call,
  so the DIV-152 move-then-damage case keeps `$1F` after `DamageStat(0)` writes
  `$7F` without a draw, until a later draw touches that cell. A later bomb,
  border, or player-tick draw of the cell records `$7F`, matching
  `BoardDrawTile`.
- Keep a test-only live-renderer comparison with an explicit per-fixture
  expected-difference allowlist during the rewrite, and remove it once the
  buffer is authoritative. The comparison was removed at closeout; the committed
  `CLONE.ZZT` residue test remains. Phase 2's harness was `tests/board_screen.rs`
  plus the unit allowlist case in `engine::tests::draw_sites`.
- Rebuild the buffer from live state on load, board change, play start, and
  monitor enter/exit. The live board remains the gameplay and `.SAV` source of
  truth; `BoardScreen` and `draw_events` are runtime-only and are not saved.
- At torch expiry call `tick_torch_at(x, y)` and record the phase-0
  `DrawPlayerSurroundings` rectangle around the ticking stat. Record no cells
  outside the rectangle, so a clone's expiry leaves stat 0's lit cells stale.
  Keep the existing priority-3 cue and 40-tick sidebar refresh.
- Remove the broad `$7F` override from `tile_style_with_options` once the buffer
  is authoritative; the buffer then keeps the last drawn color. The Phase 0
  stat-0-scoped override is superseded by the Phase 3 buffer: a statless or
  clone `$7F` tile renders its authored color, and an undrawn `DamageStat(0)`
  keeps the last drawn `$1F`.
- At text-window open snapshot `BoardScreen`; on close restore it before
  resuming the interrupted cycle (Phase 3a). Do not snapshot the sidebar or
  message row in this pass.
- Keep the paused-blink overlay, SGR blink, and CGA palette at render time. The
  buffer stores the DOS attribute; `dos_style`/`BlinkMode` still apply when the
  buffer is drawn.
- The editor renderer is untouched.

### Amendment to ADR 0011

ADR 0011's render-time darkness rule still supplies the visibility predicate
used when a draw is recorded, and it still governs the sidebar, message row,
editor, and the initial buffer rebuild. What changes is the board's source of
truth between draws: the board cell now shows the appearance last drawn rather
than a recomputation from current state. `Engine::tile_visible` remains the
reference `BoardDrawTile` predicate; it is applied at draw time, not at every
frame. No board tile is mutated to fake darkness.

## Consequences

- The torch-light residue becomes observable and intentional; DIV-174 was
  `SCHEDULED` for Phase 3 and is `CLOSED` by the renderer switch.
- The DIV-152 damage-flash behavior moves from a broad renderer substitution to
  the buffer's draw-time appearance, and a statless/clone `$7F` renders `$7F`.
- Text-window close restores the board saved at open (Phase 3a), and a send
  hyperlink's label draws land on the restored board before any new window saves
  it. The DOS oracle renders the closed screen from the engine draw log, so it
  still checks only that the window title is absent; the restore itself is pinned
  by the TUI tests and the trace replay. A cell-for-cell closed-board comparison
  is deferred because the DOS capture's saved rows and the port's replay use
  different tick phases.
- A missed draw site leaves a cell stale. The draw-site inventory, focused
  draw-site tests, the committed fixture residue test, the differential, and the
  DOS oracle are the mitigations. The test-only live-vs-buffer comparison was
  removed at closeout once the buffer became authoritative.
- Folding `cycle_star_color` into the shared draw helper remains a future change;
  the current star draw-proc approximation is documented in `docs/gotchas.md`.
- No `.ZZT`/`.SAV` format change and no gameplay, ZZT-OOP, input, timing, sound,
  or stat-semantics change. The buffer is display-only.
- ADR 0011 stays accepted with this amendment; this ADR is final after Phases
  0-5 and records the board-only scope, deferred full 80x25 buffer, and the
  text-window/send consequences above.

## Alternatives considered

- **Keep the pure full-frame renderer.** Rejected: it cannot reproduce the
  residue, and it hides authored `$7F` clone/dummy colors.
- **Start with a full 80x25 screen buffer.** Deferred by the approved scope:
  board-only covers residue, `$7F`, and text-window restore without modeling
  stale sidebar/message rows or direct `VideoWriteText` writes.
- **Recompute appearances at drain time from live state.** Rejected: a later
  undrawn mutation would change an earlier draw, breaking the DIV-152
  move-then-damage case and the residue.
- **Ship a second rendering mode.** Rejected: the plan allows only a test-only
  comparison path; production keeps one renderer.
- **Emulate DOS buffer writes byte-for-byte everywhere.** Rejected: the plan
  excludes DOS crashes and undefined behavior, and the editor already matches its
  checkpoints.

## Amendment — 2026-12-02 (editor draw-proc scope, DIV-181/DIV-175)

The persistent `ScreenBuffer` remains play/monitor-only. The editor's
deterministic redraw sites run the same `BoardDrawTile` draw-proc side effect
(star color advance) directly on the editor model, while the editor frame
renderer stays read-only and the timing-dependent idle cursor redraw stays
excluded (DIV-181/DIV-175). The text-window close residue beyond column 54 is
recorded in the 80x25 buffer by ADR 0062/P4.9 (DIV-215), not by the editor.
