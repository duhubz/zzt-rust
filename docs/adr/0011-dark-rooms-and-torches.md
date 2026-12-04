# 0011 — Dark-room rendering and torch lighting

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
Milestones 4–7 built the terminal frontend, player movement, touch effects,
element AI, and projectiles. The engine already loaded `IsDark`, `Torches`, and
`TorchTicks`, and the sidebar drew a torch gauge, but nothing consumed a torch,
counted it down, or hid tiles in dark rooms. Milestone 8 completes the playable
dark-room experience from `SRC/GAME.PAS` and `SRC/ELEMENTS.PAS` without changing
the `.ZZT` format or the ZZT-OOP surface.

## Decision
- Keep darkness as a render-time predicate over engine state. No board tiles are
  mutated to fake darkness.
- Add `Engine::tile_visible(x, y)`, backed by `EngineState::tile_visible`,
  mirroring `BoardDrawTile` (`GAME.PAS:371-376`): visible when the board is not
  dark, the element is `VisibleInDark`, or `TorchTicks > 0` and
  `Sqr(px - x) + Sqr(py - y) * 2 < TORCH_DIST_SQR`.
- Add `Engine::use_torch()` mirroring the `T` branch of `ElementPlayerTick`
  (`ELEMENTS.PAS:1407-1430`): only acts when `TorchTicks <= 0`; consumes a torch
  and sets `TorchTicks := TORCH_DURATION` on a dark board; shows the
  room-not-dark or out-of-torches message once per game.
- Count `TorchTicks` down once per engine tick (`ELEMENTS.PAS:1459-1468`).
- Show the dark-room entry hint from `Engine::board_enter` on transitions
  (`GAME.PAS:1307-1319`) and from `Engine::from_board` for the initial board,
  guarded by `MessageHintTorchNotShown`.
- Render hidden tiles as CP437 `#176` in color `$07` on black, matching
  `BoardDrawTile` (`GAME.PAS:394-397`).
- Map `T`/`t` to the torch action in the TUI and reuse the engine
  `TORCH_DURATION` constant for the existing four-cell sidebar gauge.
- Expose `TORCH_DURATION` from the engine as public API; no new dependencies.

## Consequences
- Dark rooms now behave like the reference: always-visible elements and the
  torch ellipse remain drawn, while everything else is hidden until lit.
- Torch use, countdown, messages, and the entry hint are testable through the
  engine API rather than only through the TUI.
- The TUI keeps its existing rendering path; `tile_glyph`/`tile_style` consult
  `tile_visible` and substitute the darkness glyph and style.
- The sidebar gauge continues to compute its fill from `TorchTicks` and
  `TORCH_DURATION` and is pinned by a test.
- Deferred: editor `IsDark` toggling, torch-expiry audio, the debug
  `ForceDarknessOff` toggle, runtime-state save of torch counters, and
  differential testing.

## Alternatives considered
- Mutate board tiles into a darkness element — rejected because it destroys the
  underlying board state and breaks saving and touch behavior.
- Keep torch state only in the TUI — rejected because the engine tick owns
  `TorchTicks`, board transitions, and messages, and tests need the behavior
  without a terminal.
- Hide only tiles outside `TORCH_DX`/`TORCH_DY` bounds — rejected because the
  reference uses the squared-distance ellipse, not the rectangular scan bounds.

## Amendment — 2026-12-02 (editor draw-proc scope, DIV-181)

The play-side visibility predicate is unchanged: `BoardDrawTile` still runs at
draw time and the persistent buffer records the resulting appearance (ADR 0061).
The editor now runs the same star draw-proc side effect at its deterministic
redraw sites (entry/refresh, `L`/`N`/`B`/`T`, Board Info close,
`PrepareModifyTile`, place/text/`SetAndCopy`, and `AddStat`), while the
timing-dependent idle cursor redraw stays excluded (DIV-175/DIV-181). The
copied-slot sidebar preview runs the copied tile's draw procedure at
`copiedX/Y` (E8-2). This is reference editor behavior, not a new darkness rule.
