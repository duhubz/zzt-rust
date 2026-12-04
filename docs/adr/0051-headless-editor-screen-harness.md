# 0051 - Headless editor screen harness

## Status

Accepted 2026-11-16 as part of the editor fidelity work.

## Context

The editor screen matrix compares the reference editor's 80x25 text buffer with
the port. The existing differential snapshot harness (`tests/harness/snapshot.rs`)
only rebuilds play and title screens from public render helpers; the editor's
modal state (`Session`) and `draw` path are private to `src/editor/ui.rs`.

Rebuilding the editor screen from the public `editor::render` helpers would
duplicate the modal, prompt, stat-panel, category-menu, and text-window overlay
logic. That risks comparing a test-only reimplementation instead of the real
editor path.

## Decision

Add a doc-hidden `editor::ui::HeadlessEditor` boundary:

- `HeadlessEditor::new(editor)` owns the real `Editor` and `Session`.
- `handle_key` applies the same `Session::handle_key` mapping as the terminal
  loop.
- `render` runs the real `draw` path into an 80x25 `ratatui::backend::TestBackend`
  buffer.
- `draw` takes a `headless` flag so the harness renders completed text windows
  instead of starting the open/close animation.
- The harness exposes only the editor state and modal/quit flags needed by the
  tests. It consumes `Editor::notice` and sets `cursor_blink` for the snapshot;
  the terminal loop's `headless = false` path is unchanged.
- The marker-span fields (`marker_pattern_cleared`, `marker_color_cleared`) and
  `clear_marker_spans` are `pub(crate)` editor render state; they are not part of
  the public API.
- The harness does not run the terminal loop's `take_pending_load` /
  `take_pause_on_error` post-key actions. The screen matrix does not use `L`
  loads or the pause-on-error path.

The API is `#[doc(hidden)]` because it exists for the differential tests, not as
a supported library surface. `tests/harness/snapshot.rs::snapshot_editor`
converts the 80x25 `TestBackend` buffer to the existing `Screen` cell type.

## Consequences

- The editor matrix can compare the main screen, sidebar, menus, prompts, stat
  editor, text editor, help, and board-info windows through the real draw path.
- The terminal loop keeps `headless = false`, so animation and terminal
  behavior are unchanged.
- A future editor UI refactor must keep this boundary working; if the harness
  no longer matches the terminal path, the differential tests will fail.
