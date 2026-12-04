# 0029 — Terminal size guard, lifecycle restore, and Ctrl-C quit

- Status: accepted
- Date: 2026-11-06
- Owners: zzt-port contributors

## Context
The TUI renders a fixed 60x25 board beside a 20-column sidebar, so it needs an
80x25 terminal (`docs/architecture.md`, ADR 0007). Ratatui clips fixed layouts on
smaller terminals: the board or sidebar becomes unreachable, and modals can
overlap. The port also relies on `TerminalGuard` to restore raw mode and the
alternate screen, but it does not hide/show the cursor on every path and does not
treat `Ctrl-C` as a quit key (raw mode delivers it as a key event rather than a
signal).

The reference DOS program assumes an 80x25 text screen and has no small-screen
fallback. A terminal port needs a safe, visible behavior when the window is
smaller, and it must always leave the terminal usable after errors or panics.

## Decision
- Require at least 80x25. Add `MIN_TERMINAL_WIDTH`/`MIN_TERMINAL_HEIGHT` and a
  pure `terminal_fits(width, height)` helper.
- When the terminal is too small, render only a centered overlay:
  `Terminal too small`, the required and current size, and a resize hint. Skip
  normal board/sidebar/menu rendering.
- Freeze engine ticks, board time, and audio while the overlay is shown, matching
  the existing modal freeze rules (ADR 0027/0028). Resume automatically when the
  terminal is large enough.
- Handle `Event::Resize` explicitly and query the terminal size each iteration.
- Hide the cursor on entry; show it on every exit path. Make `TerminalGuard`
  restore best-effort and retryable: disable raw mode, leave the alternate
  screen, and show the cursor independently, and keep the guard active until
  restoration completes.
- Treat `Ctrl-C` as a clean application quit in the menu and play loops. This is
  a port convenience; the reference uses `Q`/Esc.
- Add tests for the size predicate, the overlay rendering, resize transitions,
  and the `Ctrl-C` mapping. Terminal restoration is verified manually on normal
  exit, error, and panic.

## Consequences
- Small terminals get a readable message instead of clipped UI; the game state is
  preserved and resumes after a resize.
- Time and audio do not advance while the overlay is shown, consistent with
  paused/modal/menu behavior.
- `Ctrl-C` gives terminal users a predictable quit path; it is documented as a
  divergence.
- The fixed 60x25 board and 80x25 layout remain unchanged; no scaling, reflow, or
  format change.
- A panic during the TUI restores raw mode, the alternate screen, and the cursor
  through the guard, so the terminal remains usable.

## Alternatives considered
- Let ratatui clip the fixed layout — rejected; parts of the board and sidebar
  become unreachable.
- Scale or reflow the board to the terminal size — rejected; it breaks the
  reference 60x25 layout and gameplay geometry.
- Ignore `Ctrl-C` because the reference uses `Q`/Esc — rejected; terminal users
  expect `Ctrl-C` to quit, and raw mode turns it into a key event.
- Add a full panic hook instead of relying on `Drop` — considered; `Drop` runs
  during unwinding, and the guard can cover the same restoration without a global
  hook. A hook may be added later if abort-on-panic is enabled.
