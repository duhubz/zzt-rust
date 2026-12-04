# 0067 — Raw boolean bytes in world headers

- Status: accepted
- Date: 2026-11-30
- Owners: zzt-port contributors
- Approved: 2026-11-30 by the owner as part of the fix-plan Phase 0 decisions

## Context

`WorldLoad` copies the `WorldInfo` and `BoardInfo` records byte-for-byte into
the reference's `World` (`SRC/GAME.PAS:734-735`, `247`), and `WorldSave` writes
those bytes back unchanged. `Keys`, `IsSave`, `IsDark`, and
`ReenterWhenZapped` are Turbo Pascal `Boolean` fields stored as one byte, but a
third-party or corrupted file may store a non-canonical value such as `2`.

The port decoded each byte through `bool` and wrote `u8::from(bool)`, so an
unedited round trip rewrote every non-canonical byte as `1` (S3-10). Canonical
files were unaffected, but byte identity was lost for those fields.

## Decision

Keep a raw `u8` alongside each decoded boolean:

- `WorldInfo::keys_raw: [u8; 7]` and `WorldInfo::is_save_raw: u8`
- `BoardInfo::is_dark_raw: u8` and `BoardInfo::reenter_when_zapped_raw: u8`

The parser fills both the decoded value and the raw byte. The writer
(`world::write_flag_byte`) emits the raw byte while the decoded value still
agrees with it, and emits the canonical `0`/`1` once game code changes the
value, matching a Turbo Pascal `Boolean` assignment. The decoded booleans
remain the only fields gameplay reads.

`WorldInfo` and `BoardInfo` implement `PartialEq` manually so semantic equality
compares the decoded booleans and the rest of the header but ignores the raw
serialization hints. Byte-level round-trip tests compare serialized output
instead.

## Consequences

- An unedited `.ZZT`/`.SAV` round trip preserves non-canonical boolean bytes for
  all four fields. Canonical `0`/`1` files are unchanged.
- The public `WorldInfo`/`BoardInfo` structs gain raw-byte fields. This is a
  port-side model addition; the `.ZZT`/`.SAV` layout does not change.
- Game and editor writes still save canonical bytes because they change the
  decoded value before `BoardClose`/`WorldSave`.
- S3-10 is closed. `world::tests::noncanonical_boolean_bytes_round_trip_in_dos`
  pins the preserved bytes and the changed-value canonical writes;
  `canonical_boolean_bytes_round_trip_as_zero_and_one` is the canonical control.
- No DIV row is needed: this restores reference bytes without introducing a
  deviation from `SRC/`.
