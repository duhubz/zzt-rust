# 0022 — `ZZT.DAT` help-resource lookup

- Status: accepted
- Date: 2026-11-04
- Superseded in part by: `0023` — the shared loader now also serves
  `ABOUT.HLP` and `END*.MSG`.
- Owners: zzt-port contributors

## Context
Milestones 17 and 18 added the in-game help viewer and its `!` links but resolved
every `.HLP` name as a plain file beside the world. The reference
`TextWindowOpenFile` instead looks in the `ZZT.DAT` resource container first
(`SRC/TXTWIND.PAS:544-570`), and only falls back to a plain file when the name is
`*`-prefixed or no entry matches. ADR 0021 recorded the missing resource lookup
as a deliberate divergence because the port did not parse `ZZT.DAT`.

The container format is small and fully specified by the reference:
`TResourceDataHeader` is an `i16` entry count, 24 Pascal `string[50]` names, and
24 `i32` offsets (`TXTWIND.PAS:33-50`); each entry is a run of Pascal-string lines
terminated by `@` (`TXTWIND.PAS:570-595`). Reading it needs no new dependency and
can be tested with a synthetic fixture, so the port does not need to ship Epic's
licensed `ZZT.DAT`.

## Decision
- Add a read-only `src/zztdat.rs` parser and expose `ResourceData::lines(name)`
  with ASCII case-insensitive matching over CP437-decoded names.
- Resolve `ZZT.DAT` case-insensitively beside the loaded world (or the working
  directory without a path), like the existing DOS asset lookup.
- In the in-game help viewer, try `ZZT.DAT` first, then the plain file. A
  `!-*file` link strips `*` and skips the container, matching
  `TXTWIND.PAS:535-540`.
- A missing, short, zero/negative-entry, oversized, non-regular, or otherwise
  malformed container is treated as absent and falls back to the plain file. A
  matching entry whose offset cannot be read yields zero lines and closes the
  window, matching the reference's `LineCount = 0` outcome for a failed seek
  (`TXTWIND.PAS:561-595`).
- Clamp a corrupt entry count to `MAX_RESOURCE_DATA_FILES` (24) and a corrupt
  name length to 50 so a malicious header cannot read past the fixed header.
- Reject containers above 16 MiB and directories or special files before
  reading; symlinks to regular files are followed. This keeps a world-supplied
  `ZZT.DAT` from exhausting memory or blocking on a special file.
- Decode entry names through the shared CP437 table and match them
  case-insensitively; the reference's scan keeps going after a match, so the
  last duplicate name wins (`TXTWIND.PAS:554-559`).
- Keep the `@` terminator as a trailing empty line because the reference counts
  it before clearing it (`TXTWIND.PAS:576-592`). Keep a truncated final line as
  far as it was read; only a complete one-byte `@` line terminates an entry.
  Stop at end-of-file without adding the reference's extra uninitialized line
  when an entry lacks `@`.
- Truncate decoded help lines to 50 characters like `TTextWindowLine`
  (`TXTWIND.PAS:35`, `580-587`); this also applies to plain-file lines.
- Print DAT-loaded lines with the existing `TextWindowPrint` formatting to
  `<stem>.TXT` beside the world; no format change is needed. The output is UTF-8
  rather than CP437 bytes.
- Leave the editor's `.HLP` editing path on plain files. The reference already
  passes `*` there (`EDITOR.PAS:1029`), so this is reference-faithful.

## Consequences
- Worlds distributed with the original `ZZT.DAT` now show the canonical
  `GAME.HLP`/`ORDER.HLP` content, including linked files stored only in the
  container.
- A plain `.HLP` beside the world is still usable when no container is present,
  so existing worlds and tests keep working.
- The container is never written; editing help still writes plain files.
- CP437-decoded entry names match DOS filenames, including high-byte names; the
  last duplicate entry wins like the reference.
- A container above 16 MiB or a non-regular `ZZT.DAT` is ignored, so untrusted
  world content cannot exhaust memory or block the viewer.
- The reference resolves `ZZT.DAT` and plain files from the working directory;
  the port resolves both beside the world, the established asset-lookup
  divergence.
- A symlinked `ZZT.DAT` to a regular file is followed; directories and other
  special files are rejected. The reference would attempt to read any path.
- At M19 only help lookup read the container. ADR 0023 later extended the shared
  loader to `ABOUT.HLP` and `END*.MSG`; the earlier “other resources out of
  scope” statement is historical.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Keep the plain-file-only behavior — rejected; the reference's primary help
  source is `ZZT.DAT`, and the format is small enough to parse safely.
- Write or repack `ZZT.DAT` — rejected; it is a read-only distribution asset and
  writing it would risk corrupting the original package.
- Use a third-party resource-file crate — rejected; the fixed header and Pascal
  lines are simple enough that a dependency would add supply-chain risk without
  reducing code.
- Reject any malformed container with an error dialog — rejected; the reference
  silently falls back, and a world should remain playable when the container is
  damaged.
- Load the container once at startup — rejected for now; the file is small and
  lazy per-open parsing keeps the viewer independent of TUI startup order.
