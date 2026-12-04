# 0020 — In-game help/order windows and the sound toggle

- Status: accepted
- Date: 2026-11-04
- Updated: 2026-11-05 (hyperlinks/printing and `ZZT.DAT` lookup later implemented by ADR 0021/0022; corrected sidebar column mapping)
- Owners: zzt-port contributors

## Context
Earlier milestones deferred the reference's `H` (`GAME.HLP`) and `F`
(`ORDER.HLP`) help windows and its `B` sound toggle
(`SRC/ELEMENTS.PAS:1441-1452`). The play sidebar also omitted the reference's
T/B/H/S and Shift+arrow hints (`SRC/GAME.PAS:1420-1455`) and the
` Be quiet`/` Be noisy` sound row (`SRC/GAME.PAS:1137-1140`). The port already
has a shared text-window modal, the editor's `.HLP` reader, and a case-
insensitive file resolver.

## Decision
- Extract DOS text-file line handling into `src/textfile.rs` (CRLF/LF/CR reads,
  CRLF writes; `TXTWIND.PAS:518-617`) and share it with the editor.
- Move the editor's case-insensitive file lookup into `src/fsutil.rs` and use it
  for `.HLP` files in both the editor and the play loop.
- Add `Mode::HelpWindow` to `GameFlow` with a display-only title, lines, and
  scroll offset:
  - `H` displays `GAME.HLP` as `Playing ZZT`; `F` displays `ORDER.HLP` as
    `Order form` (`ELEMENTS.PAS:1447-1452`);
  - files resolve beside the loaded world (or the working directory), a port
    extension matching the editor's existing `.HLP` behavior;
  - a missing or empty file leaves play unchanged, matching
    `TextWindowDisplayFile`'s `LineCount > 0` guard (`TXTWIND.PAS:619-632`);
  - the window shows 15 content rows and scrolls with arrows and page keys,
    closing on Escape or Enter (`TXTWIND.PAS:201-210`, `273-368`).
- Add `GameFlow::sound_enabled`, starting true (`SOUNDS.PAS:348`). `B` toggles
  it only while playing, returns `FlowAction::ToggleSound`, and the terminal
  loop clears the engine's sound queue (`ELEMENTS.PAS:1441-1446`).
- Draw ` Be quiet`/` Be noisy` on sidebar row 15 and add the T/B/H/S and
  Shift+arrow hints (`GAME.PAS:1137-1140`, `1420-1455`). Use the 20-column
  sidebar mapping documented in ADR 0007: local column `n` is absolute column
  `60 + n`, so reference `VideoWriteText` x values map directly.
- Defer the interactive `Game Configuration` screen: a terminal has no
  joystick/mouse and a fixed color display, so the DOS input/video choices have
  no meaningful equivalent. Defer PC-speaker synthesis, help hyperlinks/printing,
  and the DOS memory readout for the same portability reasons. Hyperlinks/printing
  were later implemented by ADR 0021; the memory readout by ADR 0024; `ZZT.DAT`
  lookup by ADR 0022; portable terminal-bell sound cues by ADR 0025/0026.

## Consequences
- The play loop gains one modal mode; ticks freeze while a help window is open.
- At M17, `B` was visible state only: the port did not produce PC-speaker audio.
  ADR 0025/0026 later added portable terminal-bell cues driven by the toggle.
- At M17, help/order content was read from `.HLP` files beside the world rather
  than `ZZT.DAT`, matching the editor and making worlds self-contained. ADR 0022
  later added the reference `ZZT.DAT`-first lookup, with the plain file as a
  fallback.
- At M17, the window scrolled by top visible line and clamped so the last line
  sat at the bottom, rather than centering the reference's `LinePos`; the 15-row
  content window and 14-line page step matched. ADR 0021 later added selected-line
  tracking and scroll-to-selection. It is a centered modal with a fixed content
  width (`board width - 4`, clamped to 56) and a content-sized height, not the
  reference's fixed 50x18 window (`ZZT.PAS:160`).
- `$` heading markers are stripped but headings are not centered; `!`/`:` links
  lose their pre-`;` text but not the reference link glyph/colors.
- `SoundEnabled` persists across menu play/restore in one TUI session because
  `start_play` copies the toggle into the new `GameFlow`; the editor handoff
  re-enters the TUI with sound reset to on.
- `sidebar_rows`/`sidebar_lines` gain sound-aware variants; the existing
  sound-enabled entry points remain and default to sound on.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Read `ZZT.DAT` resources — rejected at M17 because the port did not ship or
  parse `ZZT.DAT`, and the editor already resolved `.HLP` beside the world. This
  was later reversed by ADR 0022's read-only `ZZT.DAT` lookup.
- Draw the help window in the sidebar like the reference — rejected; the shared
  modal handles scrolling and sanitized rendering, and the reference content
  width and key rules are preserved.
- Implement PC-speaker audio — rejected as a separate, platform-specific
  concern; `B` still toggled the reference state. ADR 0025/0026 later added a
  portable terminal-bell substitute.
- Implement the Game Configuration screen — rejected because terminal
  input/video hardware choices are not meaningful; `zzt.cfg` already covers the
  startup world and editor gate.
