# 0069 - Native graphical window frontend, Alt+Enter fullscreen, and CRT scanlines

- Status: accepted & implemented (2026-12-03)
- Date: 2026-12-03
- Owners: zzt-port contributors
- Extends: ADR 0007, ADR 0030, ADR 0058

## Context

In pure terminal mode (`ratatui` + `crossterm`), the OS terminal emulator owns
the window size, font metrics, and `Alt+Enter` shortcut:

1. An 80×25 ZZT screen pinned to the top-left of a larger terminal looks small
   and cannot scale to fill a fullscreen display.
2. Terminal fonts vary across systems and cannot guarantee authentic CP437
   block/box glyphs without seams or East Asian ambiguous-width drift
   (`DIV-247`).
3. Terminals expose only character cells, so pixel-level CRT scanline filtering
   is impossible in a pure TUI.

Because every screen in `zzt-port` (startup configuration, title/monitor menu,
play, loading spinner, text windows, high scores, and the board editor) already
renders into an 80×25 `ratatui` cell buffer, adding a native OS window backend
reuses the entire UI without duplicating engine or editor rendering logic.

## Decision

1. **Native graphical window by default (`src/gui/`, `src/frontend.rs`):**
   - Use pure-Rust `winit` (0.30) + `softbuffer` (0.4) with zero `unsafe` code
     and zero external runtime DLLs across Windows, macOS, and Linux.
   - Implement `WindowBackend` (`ratatui::backend::Backend`) rendering the 80×25
     buffer into a 640×350 logical framebuffer using the authentic 8×14 IBM EGA
     CP437 bitmap font (matching ZZT's `INT 10h AX=$1201 BL=$30` 350-scanline
     EGA text mode in `SRC/VIDEO.PAS:344-346`, converted from `asiekierka/zeta`
     `fonts/pc_ega.png`, MIT License) and the exact IBM CGA 16-color RGB
     palette (plus DOS monochrome grayscale).
   - Present the logical framebuffer using gamma-correct (linear-light)
     sharp-bilinear (area-weighted) scaling (bit-exact at integer scales,
     energy-conserving and banding-free on dithered walls `░▒▓` at fractional
     scales) centered at either **4:3 CRT** or **Native (640×350)** aspect
     ratio with black letterboxing/pillarboxing, using physical-pixel-aware
     default window sizing (`1280×960` for 4:3 CRT, `1280×700` for Native).
   - Run `winit`'s event loop on the main thread and the synchronous ZZT session
     on a worker thread so a single persistent OS window stays open across
     startup configuration, loading, title/play, board editor handoffs, and the
     exit message screen.
   - Retain the classic `crossterm` terminal frontend via `--tui`.
2. **Global `Alt+Enter` fullscreen toggle:**
   - Intercept `Alt+Enter` in the window event loop to toggle borderless
     fullscreen immediately without leaking a stray `Enter` key into ZZT's
     `InputBuffer`.
   - Synchronize the new state back to `Game Configuration` if open and persist
     it immediately.
3. **CRT horizontal scanline filter (`Off`, `Light`, `Strong`):**
   - Apply source-locked analytical CRT scanline integration in linear light
     (each of the 350 logical EGA scanlines expands to `[lit, gap]` sub-rows
     and integrates cleanly over each destination pixel's vertical footprint),
     so scanline gaps stay locked to source rows and never beat against
     dithered ZZT walls, working in both Color and Monochrome modes.
4. **Graphical `Game Configuration` options (`src/tui/config.rs`):**
   - Preserve all reference rows (`0..13`, `23..24`) and all existing terminal
     mode tests intact.
   - In graphical mode, use the empty rows `13..22` to offer `Display mode:
     W)indowed, F)ullscreen? (Alt+Enter toggles anytime)`, `Aspect ratio:
     A)spect (4:3 CRT / Native 640x350)?`, and `CRT scanlines: S)canlines
     (Off / Light / Strong)?` with live preview, `Esc` revert, and `Enter`
     accept/save.
5. **Local preferences file (`src/prefs.rs`) and CLI overrides:**
   - Persist `fullscreen`, `aspect`, and `scanlines` in a small `key=value`
     file under the platform config directory (`%APPDATA%\zzt-port\prefs.ini`
     on Windows, `~/Library/Application Support/zzt-port/prefs.ini` on macOS,
     `$XDG_CONFIG_HOME/zzt-port/prefs.ini` or `~/.config/zzt-port/prefs.ini` on
     Linux; overridable via `ZZT_PREFS_PATH`) using atomic writes
     (`fsutil::write_atomic`). DOS `zzt.cfg` stays untouched.
   - Support CLI overrides: `--tui`, `--fullscreen`, `--windowed`,
     `--aspect <crt|native>`, and `--scanlines <off|light|strong>`.
6. **In-window exit message (`src/gui/mod.rs`):**
   - In graphical mode, render `END1.MSG`..`END4.MSG` (or the registered
     banner) inside the window with `Press any key to exit...` before closing.
   - In `--tui` mode, preserve the existing stdout exit-message flow verbatim.

## Consequences

- Existing `.ZZT`/`.SAV`/`.HI`/`.BRD`/`.HLP`/`zzt.cfg` file compatibility,
  engine semantics, ZZT-OOP behavior, and all existing public library APIs
  remain unchanged.
- Graphical mode delivers native OS press/repeat/release and focus-loss events,
  so `HeldKeys` uses `HeldKeyPolling::EventTypes` on all platforms without
  terminal capability probing.
- Headless/SSH users and automated tests continue to use `--tui` and
  `TestBackend` without requiring a display server.
- Recorded in `docs/divergences.md` as `DIV-248`.
