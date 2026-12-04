# 0023 — Remaining `ZZT.DAT` resources: About, exit messages, registration

- Status: accepted
- Date: 2026-11-05
- Updated: 2026-11-05 (About truncation/caching, regular-file resource checks, exit-wait/placement notes)
- Owners: zzt-port contributors

## Context
ADR 0022 added a read-only `ZZT.DAT` parser for the in-game help viewer and
listed the remaining resource consumers as out of scope: the monitor menu's
About screen (`GameAboutScreen`, `SRC/GAME.PAS:1411-1414`), the shareware exit
message (`GamePrintRegisterMessage`, `SRC/GAME.PAS:1688-1736`), and the
registered-version banner (`SRC/ZZT.PAS:186-192`). The About window still showed
a built-in attribution text, and the process printed nothing on exit.

The same `TextWindowOpenFile` resolution (`SRC/TXTWIND.PAS:518-598`) serves all
of these resources, so the remaining work is small and testable with synthetic
containers. Differential testing against the DOS executable, PC-speaker audio,
and the sidebar memory readout remain unsuitable for this milestone: the first
needs Epic's licensed binary, and the other two need hardware or platform audio
that the terminal port cannot reproduce faithfully.

## Decision
- Add `zztdat::load_resource(world_path, file_name, allow_dat)` and
  `zztdat::decode_lines`. The loader tries `ZZT.DAT` beside the world first, then
  a plain file, and treats an empty result as absent. A matching container entry
  stays authoritative even when unreadable, matching `TXTWIND.PAS:561-595`.
  Plain fallback files must be regular files (symlinks to regular files are
  followed); directories and special files are treated as absent.
- Move `TextWindowDrawLine`'s marker handling into `textfile::format_help_line`
  so the help viewer and About window strip `$`/`!`/`:` markers consistently.
- Make `TitleMenu::about_lines` read `ABOUT.HLP` through the shared loader and
  cache the lines while the About window is open, matching
  `TextWindowDisplayFile`'s single load. Truncate lines to
  `TTextWindowLine`'s 50-character limit (`TXTWIND.PAS:35`). Keep the built-in
  attribution text as a fallback because the port does not ship Epic's
  `ZZT.DAT`.
- Add `src/exit_message.rs`:
  - `end_message_name(random)` maps `Random(4)` to `END1.MSG`..`END4.MSG`
    (`GAME.PAS:1699`);
  - `load_end_message` reads the selected entry through `ZZT.DAT`, then a plain
    `END*.MSG` beside the world (a documented port extension);
  - `registered_exit_lines` returns the reference banner.
- After the terminal frontend returns, `main` prints the registered banner when
  `zzt.cfg` supplied a registration name. Otherwise it prints a random
  `ENDn.MSG` when found and, on an interactive stdin, shows
  `Press any key to exit...` and waits in raw mode so any key works.
- Sanitize decoded control characters before printing exit lines as
  defense-in-depth; CP437 decoding already maps control bytes to printable
  glyphs, so an ESC byte cannot reach the terminal as an escape sequence.

## Consequences
- Worlds distributed with the original `ZZT.DAT` show the canonical About text
  and the shareware exit messages.
- A port without the container still has an About window and remains usable; it
  simply prints no exit message unless a plain `END*.MSG` exists.
- The registered banner reflects `zzt.cfg`; the deferred `Game Configuration`
  screen still does not display the registration name.
- Scripted runs cannot block on `Press any key` because the wait is skipped when
  stdin is not a terminal.
- About lines longer than 50 characters are truncated like `TTextWindowLine`
  (`TXTWIND.PAS:35`), and the About resource is loaded once when the window
  opens.
- Plain resources must be regular files (symlinks to regular files are
  followed); empty files, directories, FIFOs, and other special files are
  treated as absent.
- A matching `ENDn.MSG` entry with no readable lines prints nothing and skips
  the key wait; the reference still waits inside the matched-entry branch
  (`GAME.PAS:1726-1730`).
- The exit message prints at the current cursor without clearing the screen; the
  reference clears (`ZZT.PAS:184`) and draws the prompt at row 24, column 28
  (`GAME.PAS:1726`).
- The exit message prints plain text without the reference's per-blank-line
  color decrement (`GAME.PAS:1714`).
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Show nothing when `ABOUT.HLP` is missing — rejected; the port does not ship
  Epic's resource file, and a built-in attribution window is more useful.
- Wait for a key unconditionally — rejected; piped or scripted runs would block.
- Read `END*.MSG` only from `ZZT.DAT` — rejected; the plain-file fallback is
  consistent with the port's other asset lookups and lets worlds ship loose
  resources.
- Reproduce the DOS color decrement — rejected; the port prints outside the TUI
  where DOS text-mode colors have no stable equivalent.
- Implement the interactive `Game Configuration` screen — rejected; terminal
  input/video hardware choices have no meaningful equivalent.
