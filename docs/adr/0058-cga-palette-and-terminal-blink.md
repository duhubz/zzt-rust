# 0058 - Exact CGA palette and terminal blink

## Status

Accepted 2026-11-18 under the DIV parity plan's 2026-11-17 pre-approval
(amended 2026-12-02 in Round 10–14 Phase 0).
Implements P5.3 (DIV-038, DIV-102). Both rows stay `PLATFORM`: the terminal can
match the palette values and the blink attribute, but it cannot reproduce CGA
hardware output or a guaranteed blink cadence.

## Context

The reference writes text-mode cells directly to video memory with the raw DOS
attribute byte (`VideoWriteTextCO80`, `SRC/VIDEO.PAS:56-113`). The CGA hardware
turns the 4-bit foreground and 3-bit background into analog levels and blinks the
foreground when attribute bit 7 is set. `SidebarPromptYesNo` writes the prompt
underscore with `$9E` (`SRC/GAME.PAS:611-617`), so the reference blinks it; text
elements with IDs `54..=61` also carry the blink bit
(`((id - 47) + 1) * 16`, `SRC/GAME.PAS:383-392`).

The port maps attributes to `ratatui` styles. DIV-038 was accepted as `PLATFORM`
because the terminal palette cannot be hardware-exact, and DIV-102 because
`ratatui` had no blink attribute; the port toggled the quit-prompt underscore
glyph every 267 ms (~1.875 Hz) as a visual approximation (ADR 0038). The RGB
values in `dos_color` were already the canonical CGA table but were not recorded
as a single reference table, and the blink bit was always dropped, so blinking
text elements never blinked even on terminals that support SGR 5.

## Decision

- Store the exact IBM CGA 16-color table as `render::CGA_PALETTE` and index it
  from `dos_color` (`DIV-038`). `$11` resolves to index `1` for both foreground
  and background, i.e. dark blue on dark blue (`SRC/GAME.PAS:112-115`). The table
  is pinned independently by a test rather than derived from the production
  helper.
- Add `render::BlinkMode` with two paths (`DIV-102`, ADR 0058):
  - `BlinkMode::Sgr` keeps the attribute colors and adds `Modifier::SLOW_BLINK`
    (SGR 5) in color mode for any attribute with bit 7 set. This matches the CGA
    foreground blink for prompts and text elements. Monochrome still drops the
    bit through the reference `VideoWriteTextBW80` mapping
    (`SRC/VIDEO.PAS:174-186`).
  - `BlinkMode::GlyphToggle` is the portable fallback: `dos_style` drops the bit
    and the renderer toggles the foreground at ~1.875 Hz (`267 ms` half-period).
    Amended 2026-12-02 (Round 10–14 Phase 0, `R11-1`/`R11-4`/`R11-5`): in
    `VideoMode::Color`, `GlyphToggle` blinks **all** cells with DOS attribute
    bit 7 set across play, menu, and editor (Water `$F9`, kryptonite text
    `54..=61`, editor `Drawing on `/`Text entry ` `$9E`, all Yes/No prompt `_`
    `$9E`, speed-slider and stat-prompt `#31` `$9F`, and F3 Water preview
    `$F9`) by hiding the foreground on the off phase. In
    `VideoMode::Monochrome`, cells never blink in either `Sgr` or `GlyphToggle`
    (`SRC/VIDEO.PAS:174-186`). Direct `--edit` uses
    `RenderOptions::detected(VideoMode::Color)` like play/menu. `DIV-102` stays
    `PLATFORM`.
- Detect the path once per session with `BlinkMode::detect()`. Terminals have no
  standard blink query, so the port uses a conservative allowlist: `kitty`,
  `wezterm`, `rxvt`, `konsole`, and the Linux console on `TERM`, plus
  `iTerm.app`/`WezTerm` on `TERM_PROGRAM`, select SGR. Known non-blinking
  terminals (Apple Terminal, VS Code's xterm.js, Hyper, Alacritty, Windows
  Terminal) select the glyph toggle even when they report `TERM=xterm-256color`.
  Everything else, including a bare `TERM=xterm*`, stays on the glyph toggle.
- `ZZT_TERMINAL_BLINK` (`sgr`/`glyph`, or `1`/`0`, `on`/`off`, `true`/`false`)
  overrides detection for terminals the allowlist cannot identify. This is a
  display capability override, not a compatibility mode; there is no
  DOS-faithful branch.
- `RenderOptions` carries the selected `BlinkMode`. Production entry points use
  `RenderOptions::detected(video)`; tests use the portable default so palette and
  screen hashes stay deterministic.

## Consequences

- Where the terminal implements SGR 5, the quit-prompt underscore and text
  elements with the blink bit blink without the glyph toggle, matching the
  reference attribute. Elsewhere the 1.875 Hz glyph toggle is unchanged.
- The palette values are now one documented table with a full-table test;
  `$11` blue and the `$9E` prompt colors are pinned.
- DIV-038 stays `PLATFORM`: terminals quantize truecolor RGB and CRT output
  differs. DIV-102 stays `PLATFORM`: SGR blink rate is terminal-controlled, and
  terminals outside the allowlist still approximate with the glyph toggle.
- No `.ZZT`/`.SAV`/`.HI` layout, CLI, or trace-hash change; the differential and
  DOS-oracle harnesses use the portable default.

## Alternatives considered

- **Always emit SGR 5.** Rejected: terminals that ignore SGR 5 would render a
  steady underscore, losing the approximation everywhere. The capability split
  keeps a visible fallback.
- **Detect by `TERM=xterm*`.** Rejected: many non-blinking terminals (Alacritty,
  Windows Terminal, VS Code) report that value, so the allowlist would produce
  false positives.
- **Add a configuration-screen toggle.** Rejected for this packet: it expands
  the public config surface for a display capability. The environment override
  covers the rare terminal the allowlist misses.
