# 0030 — Terminal-native Game Configuration and monochrome mode

- Status: accepted; reviewed 2026-11-07; `C` menu command removed 2026-11-09;
  mouse-equivalence wording corrected 2026-11-30 (I9-9); amended 2026-12-03 by
  ADR 0072 (cross-platform joystick/gamepad support & live controller selector
  replacing the "unavailable" note)
- Date: 2026-11-06
- Owners: zzt-port contributors

## Context
The reference runs `GameConfigure` before parsing arguments (`SRC/ZZT.PAS:154-155`).
It reads `zzt.cfg`, displays the version/registration banner, then calls
`InputConfigure` (`SRC/INPUT.PAS:345-382`) and `VideoConfigure`
(`SRC/VIDEO.PAS:316-338`). The input screen selects keyboard/joystick/mouse; the
video screen selects color or monochrome. Monochrome output uses the
`VideoWriteTextBW80` attribute mapping (`SRC/VIDEO.PAS:174-186`).

The port reads `zzt.cfg` silently (`src/startup.rs`, ADR 0017) and opens the
title/monitor menu. It has no configuration screen, and `src/tui/render.rs`
always uses the DOS color palette. Terminals do report mouse events, but
relative mickeys, mouse calibration/button memory, joystick calibration, and
40-column or CGA/Hercules video modes have no terminal equivalent (I9-9).

## Decision
- Add a terminal-native `Game Configuration` screen modeled on the reference
  banner and flow:
  - show `<=-  ZZT  -=>`, `Shareware version 3.2` or `Version  3.2` based on
    registration, `Created by Tim Sweeney`, the separators, `Game Configuration`
    at reference column 30 (`GOTOXY(30, 7)`, `SRC/ZZT.PAS:106-107`), and the
    reference footer;
  - offer controller `Keyboard` only, with a note that joystick/mouse are
    unavailable;
  - offer video `Color` or `Monochrome`.
- `C`/`M` select color/monochrome; Escape cancels and restores the previous mode;
  Enter accepts. The choice is session-only, matching the reference input/video
  behavior; the port does not write `zzt.cfg` or add config-file lines. The mode
  survives menu/play transitions and is carried across an editor handoff through
  `TuiOutcome::Edit`, which now returns `{ path, video_mode }` so `main` can
  restore it.
- The video prompt uses the reference `TextColor(LightGreen)` (`SRC/ZZT.PAS:122`,
  `SRC/VIDEO.PAS:326`).
- Add a `Palette`/`RenderOptions` value in `src/tui/render.rs` and implement the
  reference `VideoWriteTextBW80` mapping:
  - bright foreground + no background -> white on black (`0x0F`);
  - bright foreground + background -> white on light gray (`0x7F`);
  - dark foreground with a nonzero color -> light gray on black (`0x07`);
  - dark foreground with color `0` -> black on light gray (`0x70`).
  Use DOS grayscale values: black `0`, light gray `170`, white `255`.
- Apply monochrome to the board, sidebar, message line, text windows (content,
  frame, and title), menu overlays, and configuration screen. The editor remains
  color.
- Expose the screen through `--configure` at startup. `--configure [<world>]`
  opens it before the menu, `--configure --play <world>` before direct play, and
  `--configure <saved.sav>` before resuming the saved game. The default startup
  remains menu-first; the reference always runs the screen. The original port
  also exposed a `C` title-menu command; it was removed on 2026-11-09 for
  reference fidelity, and the reference title menu has no `C` command.
- Tests cover the attribute mapping, screen selection/cancel/accept, banner
  variants, menu/CLI entry points, and color/monochrome `TestBackend` rendering.

## Consequences
- The port gains a reference-derived configuration screen and a monochrome
  rendering mode for terminals that cannot display color.
- Keyboard and color/monochrome are the available options. Terminals can report
  mouse events, but the port does not bind them; relative mickeys,
  mouse-button memory, joystick calibration, 40-column mode, and DOS video
  hardware modes remain unavailable (I9-9). The controller prompt and note are
  port additions; the reference omits the prompt when no joystick or mouse is
  available (`SRC/INPUT.PAS:345-382`).
- Configuration is session-only; restarting the port returns to color unless
  `--configure` is used again. The mode survives menu/play transitions and
  editor handoffs within the process session.
- Esc restores the previous mode and returns to the menu or direct play. The
  reference `VideoConfigure` returns false and `GameConfigure` sets
  `GameTitleExitRequested`, exiting the game; the port keeps the reference
  `Press ESC to abort` footer wording (`SRC/ZZT.PAS:122-126`).
- `--configure` does not force a `.SAV` into the monitor menu; the saved game
  resumes directly after the screen. The port no longer has a `C` title-menu
  command; configuration is available only through `--configure`.
- The configuration screen's controller/`Current:`/help rows are port
  additions, so their exact row placement differs from the DOS
  `Window(1, 8, 80, 23)` flow.
- The editor keeps color rendering; a later milestone can extend monochrome to
  the editor if desired.
- Public API: `SessionOptions` gains `video_mode`; `TuiOutcome::Edit` becomes a
  struct variant carrying `video_mode`; `run_world_with_options` and
  `run_world_playing_with_options` are the option-aware entry points. The
  unused `GameConfigScreen::{previous, registered}` getters and
  `RenderOptions::{color, monochrome}` constructors are removed.
- No `.ZZT`/`.SAV`/`.HI` format or ZZT-OOP change.

## Alternatives considered
- Run the reference configuration screen at every startup — rejected; it would
  force a modal screen on every launch and complicate non-interactive runs.
- Persist the configuration in `zzt.cfg` — rejected for this milestone; it would
  add a port-only config-file format and a write path. The reference input/video
  choices are session-only.
- Emulate joystick/mouse/40-column/CGA modes — rejected; terminals report mouse
  events but relative mickeys/calibration have no DOS-equivalent semantics,
  joystick and 40-column/CGA modes have no terminal equivalent, and the fixed
  80x25 color layout is the port's contract (ADR 0007).
- Use a simple luminance mapping for monochrome — rejected in favor of the
  reference `VideoWriteTextBW80` attribute rules.
- Add the `C` menu command only — originally implemented as a port convenience,
  then removed on 2026-11-09; `--configure` gives a startup path closer to the
  reference flow without forcing it by default.
