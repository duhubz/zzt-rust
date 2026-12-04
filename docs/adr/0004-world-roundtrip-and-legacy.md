# 0004 — World round-trip and legacy-file policy

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
`.ZZT` worlds exist in several historical layouts. ZZT 3.2 writes a 512-byte
header with a `-1` version marker; older files begin with the board count and
place `WorldInfo` at offset 2. Saves also contain runtime state and padding that
can be nonzero. World authors and players expect opening and saving a world not
to corrupt it, but editing legitimately changes board and stat contents.

## Decision
- Accept both the current format and the legacy header layout when reading.
- Always write the current ZZT 3.2 format (version `-1`, board count, zeroed
  header padding); saving a legacy world upgrades it.
- Guarantee a byte-identical round-trip for canonical current-format worlds that
  are parsed and written without edits (for example `DEMO.ZZT`).
- Guarantee a semantic round-trip for edited worlds: the model preserves every
  field the parser understands, including Pascal-string padding, board/world
  reserved padding, stat `unk1`/`unk2`, and opaque stat data-pointer bytes.
- Preserve RLE `0` runs when reading (they decode as 256 tiles); emit only
  `1..255` when writing.
- Preserve negative `DataLen` sharing by recording the original target index and
  resolving shared data for consumers.
- Reject inconsistent shared-stat data when writing: a stat with `shared_from`
  set must resolve to the same bytes as its target. Editing shared data requires
  editing the target or clearing the sharing link, preventing silent data loss.
- Preserve non-canonical boolean bytes in `WorldInfo`/`BoardInfo` by keeping the
  raw byte alongside the decoded bool; write the raw byte while the decoded
  value is unchanged and the canonical `0`/`1` once game code changes it
  (ADR 0067).

## Consequences
- Existing worlds load without manual conversion, and saves use one canonical
  layout.
- Byte-identical output is a strong regression check for canonical fixtures;
  edited worlds are checked semantically instead.
- Header padding is intentionally not preserved, so byte-identical round-trip is
  not claimed for non-canonical headers. Non-canonical boolean bytes in the
  `WorldInfo`/`BoardInfo` records are preserved (ADR 0067).
- Callers must keep shared-stat data consistent with its target; the writer
  returns `InvalidSharedData` on a mismatch instead of silently dropping edits.
- Tests must cover legacy headers, RLE `0`, negative `DataLen` sharing, and
  malformed input.

## Alternatives considered
- Rewrite every file to the canonical layout on read — simpler, but destructive to unedited files.
- Preserve the original header bytes on save — keeps byte identity broadly, but contradicts ZZT 3.2 save behavior and leaves legacy layouts in place.
- Normalize away unknown/padding bytes — smaller model, but breaks byte-identical round-trip and risks losing author data.
