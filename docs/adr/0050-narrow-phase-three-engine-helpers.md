# 0050 - Phase 3 helper visibility and the OOP sidebar hook

## Status

Accepted 2026-11-16 as part of the VG-001 Phase 3 review follow-up.

## Context

VG-001 Phase 3 added two engine helpers as `pub` methods:

- `Engine::displayed_health`, which returns the sidebar health value while
  preserving the reference `#ENDGAME` freeze (DIV-160).
- `Engine::clear_message`, which clears the bottom-row message overlay when
  zero-health play ends (DIV-159).

Both are used only inside the crate: the TUI renderer
(`src/tui/render.rs`) calls `displayed_health`, the TUI game-over flow
(`src/tui/mod.rs`) calls `clear_message`, and the engine unit tests call
`displayed_health`. No integration test, example, or downstream crate uses
either method.

The same follow-up found two more public-API issues:

- `tui::menu::HIGH_SCORE_ROWS` and `tui::menu::high_score_display_lines` became
  dead after the DIV-157 file-viewer layout moved rendering to
  `high_score_lines()` plus `high_score_selected()` (`src/tui/mod.rs:1513-1520`).
- The DIV-160 fix needs `#GIVE`/`#TAKE` to mirror `GameUpdateSidebar` for a zero
  or invalid counter command (`SRC/OOP.PAS:677-691`), so `OopHost` needs a
  sidebar-refresh hook.

Leaving the engine helpers `pub` exposes internals that are not part of the
intended library surface, and the dead high-score API has no callers.
Public API changes are recorded in an ADR so the intended library surface stays explicit.

## Decision

- Make `Engine::displayed_health` and `Engine::clear_message` `pub(crate)`.
- Remove `tui::menu::HIGH_SCORE_ROWS` and `tui::menu::high_score_display_lines`.
- Add `OopHost::update_sidebar` with a no-op default; `EngineHost` overrides it
  to clear the frozen sidebar health and clamp negative health to zero.

## Consequences

- The public API no longer exposes the two Phase 3 engine helpers or the dead
  high-score helpers.
- `OopHost` gains one default method. Existing hosts (including the test
  `MockHost`) compile unchanged because the default is a no-op.
- A future integration test or example that needs a removed helper must
  re-export it (or add a purpose-built accessor) under a new ADR.
- The DIV-159/DIV-160 behavior and tests are unchanged; the engine-helper change
  is visibility only, and the OOP hook adds the missing reference refresh.
