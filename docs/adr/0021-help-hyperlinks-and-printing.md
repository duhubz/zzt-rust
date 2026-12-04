# 0021 — Help-file hyperlinks and printing

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors
- Superseded in part by: `0022` — the in-game help viewer now resolves
  `ZZT.DAT` resources before plain files, so the plain-file-only alternative
  recorded below no longer applies.

## Context
Milestone 17 added the in-game `GAME.HLP`/`ORDER.HLP` windows but deferred the
`TextWindowSelect` actions that make the reference viewer interactive:
`!` links (`SRC/TXTWIND.PAS:293-334`) and `Alt-P` printing
(`SRC/TXTWIND.PAS:232-263`, `340-341`). The viewer also had no selected line,
so a link could not be activated. The port has a shared text-window modal, a
case-insensitive `.HLP` resolver, and an atomic file writer.

## Decision
- Keep raw CP437-decoded help lines and the loaded file name in `GameFlow`.
  Apply `TextWindowDrawLine` formatting when drawing instead of at open time.
- Track a selected line separately from the first visible line. Up/Down move it
  by one line and PageUp/PageDown by `TextWindowHeight - 4`
  (`TXTWIND.PAS:336-339`); the window scrolls to keep it visible and clamps at
  both ends.
- Draw the selected row with the reference full-width `»`/`«` arrows
  (`TextWindowStrInnerArrows`, `TXTWIND.PAS:652-654`): text starts two columns in
  (`TXTWIND.PAS:155-160`), and other rows keep the same indent. The port does not
  reserve the reference link-glyph columns for `!` lines. Show
  `«Press ENTER for more info»` when the selected line is a link
  (`TXTWIND.PAS:356-362`).
- Enter activates the selected `!` line:
  - `!-file;text` opens `file` (append `.HLP` when it has no dot, strip a leading
    `*`), resolved case-insensitively beside the world. Only plain file names
    are accepted, so a world-supplied link cannot escape the asset directory. A
    missing or empty file closes the window. A successful file link resets the
    selection to the first line, matching `TextWindowInitState`
    (`TXTWIND.PAS:542`, `93-100`).
  - `!label;text` jumps to the first line matching `:label`
    case-insensitively; no match closes the window. An empty pointer is treated
    as a `:` label search, matching the reference's empty `pointerStr` branch.
  - Enter on a plain line closes the window; Escape closes it.
- Truncate decoded help lines to 50 characters like `TTextWindowLine`
  (`TXTWIND.PAS:35`, `567`, `580-587`). CP437 decoding maps one byte to one
  character, so the character limit matches the reference's byte limit.
- `Alt-P` writes the reference-formatted text (centered `$` headings, `!`/`:`
  text after `;`, ten-space indent for other lines, trailing form feed) to
  `<stem>.TXT` beside the loaded world through `fsutil::write_atomic`. The file
  is UTF-8 rather than CP437 bytes.
- Omit the `OrderPrintId` registration line on `ORDER.HLP` printouts because the
  port does not retain the `zzt.cfg` registration string.

## Consequences
- The help viewer becomes navigable: `GAME.HLP` can link to other `.HLP` files
  and to labelled sections within a file.
- Printing has a portable file-based equivalent instead of the DOS `Lst`
  device; `GAME.HLP` produces `GAME.TXT`, `ORDER.HLP` produces `ORDER.TXT`.
- Linked names are restricted to plain file names beside the world; the
  reference opens them relative to the working directory, which would let a
  malicious world read or print arbitrary files.
- The window still scrolls by first visible line and clamps so content stays on
  screen, rather than centering `LinePos` with blank rows like
  `TextWindowDraw` (`TXTWIND.PAS:201-210`). The selected row remains visible
  and bracketed.
- Following a file link resets the selection to the first line, matching
  `TextWindowInitState`; an empty `!` pointer searches for the first `:` label.
- Help lines are truncated to 50 characters like `TTextWindowLine`; long lines
  no longer wrap the modal. `!` link rows keep the port's two-column text indent
  rather than reserving the reference link-glyph columns.
- The link title hint appears whenever the selected line is a link, not only
  after the selection moves.
- `$` headings are centered with character counts; CP437 decoding maps one byte
  to one character, so this matches the reference's DOS byte count.
- `<stem>.TXT` printouts are UTF-8, not CP437 bytes, so high-byte glyphs are not
  byte-identical to the DOS printer output.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Resolve links through `ZZT.DAT` resources — rejected; the port does not ship
  or parse `ZZT.DAT`, and Milestone 17 already resolves `.HLP` beside the world.
- Send print output to a system printer — rejected as platform-specific and
  unverifiable; a text file beside the world is deterministic and testable.
- Keep top-line-only activation — rejected because the scroll clamp makes links
  near the end of a file unreachable; a separate selection is required.
- Preserve the previous selection across file links — rejected; the reference's
  `TextWindowInitState` resets `LinePos` to the first line.
- Center the window like `TextWindowDraw` — rejected for now to keep the port's
  established top-anchored scrolling and avoid blank rows; the selected row is
  still marked and kept visible.
- Write CP437 bytes to the printout — rejected; the port's `.TXT` output is a
  modern UTF-8 text file, and byte-identical DOS printer output is out of scope.

## Amendment — 2026-12-01 (Phase 8 P8.2, DIV-050/DIV-063)

`TextWindowSelect` handles `Alt-P` in every file viewer (`SRC/TXTWIND.PAS:340-341`),
so the About viewer now prints `ABOUT.TXT` (or the linked file's stem) and the
title high-score table prints `<world name>.TXT` because it has no
`LoadedFilename`. The reference also prints OOP/scroll windows (they have no
`LoadedFilename`, but DOS writes to `Lst`); the port does not, because it has no
file stem to name the output. The file viewers also keep Home/End as port-only
selection conveniences; the reference uses only Up/Down and PageUp/PageDown.
See DIV-050.
