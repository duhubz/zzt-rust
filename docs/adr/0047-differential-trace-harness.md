# 0047 — Differential trace harness and test-support replay hooks

## Status

Accepted and implemented. The instrumented Reconstruction oracle is an optional
local tool; all 25 committed traces have been compared against it. Committed
hashes and expected state dumps are port-side test fixtures, not independent
oracle snapshots.

## Context

The local-only differential harness compares the port's 80x25
`(character, attribute)` screen with an instrumented
Reconstruction-of-ZZT oracle. The trace replay must use the same key-to-action
mapping as the terminal frontend, or the harness can silently drift from the
shipped TUI.

The integration tests in `tests/harness/` compile against the library as an
external crate, so they cannot call private TUI helpers.

## Decision

- Add `tui::apply_play_key`, a terminal-free helper that owns the shared
  `GameFlow`/`Engine` key mapping (`FlowAction` -> movement, shooting, torch,
  save, debug, sound toggle, pause/unpause, re-entered/passage signals). The
  real TUI calls it and then handles the menu/screen and UI-drain side effects.
- Expose `GameFlow::load_linked_file` and `Engine::take_reentered` /
  `Engine::take_passage_paused` for the replay harness. They are marked
  `#[doc(hidden)]`; they are test-support entry points, not new gameplay APIs.
- Keep the trace schema and region hashes in `tests/harness/trace.rs`, the
  cell-grid composition in `tests/harness/snapshot.rs`, and the oracle driver
  in `extras/differential/`. `reference/` remains untouched; the build script
  copies it and applies instrumentation to the generated copy.
- Compare DOS attribute bytes, not RGB. Normalize the documented divergences
  DIV-104/105/106/109/102/117/030/044 before hashing.

## Consequences

- The frontend and replay share one key mapping, so a TUI input change also
  updates trace replay.
- The public surface gains three hidden test-support entry points. They carry no
  runtime behavior of their own.
- Oracle binaries, generated sources, and full screen dumps stay untracked under
  `extras/differential/build/` and `extras/differential/dumps/`.
