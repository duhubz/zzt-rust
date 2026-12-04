# ZZT world file format

This document describes the `.ZZT` world layout used by ZZT 3.2. It is derived
from the Reconstruction of ZZT: the record definitions in
`reference/reconstruction-of-zzt/SRC/GAMEVARS.PAS` and the serialization logic in
`reference/reconstruction-of-zzt/SRC/GAME.PAS` (`BoardOpen`, `BoardClose`,
`WorldLoad`, `WorldSave`). All integers are little-endian.

## World file

A world starts with a fixed 512-byte header:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 2 | Version marker (`-1` for the current format) |
| 2 | 2 | Board count (maximum board index, not a count) |
| 4 | 275 | `WorldInfo` |
| 279 | 233 | Reserved padding |

Canonical saves zero the reserved padding. The writer always emits the current
format: version `-1`, the board count, `WorldInfo`, then zero padding.

For compatibility, the reader also accepts the legacy layout where the first
word is the board count and `WorldInfo` begins at offset 2 (no version marker).
Saving upgrades a legacy world to the current format.

After the header, each board is stored as a 2-byte signed length followed by
exactly that many board bytes. Boards appear in index order. A world contains
`BoardCount + 1` boards; `BoardCount` is the maximum index, not the number of
boards.

## WorldInfo (275 bytes)

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 2 | Ammo |
| 2 | 2 | Gems |
| 4 | 7 | Keys 1-7 (one byte each; 0 = false, 1 = true) |
| 11 | 2 | Health |
| 13 | 2 | Current board index |
| 15 | 2 | Torches |
| 17 | 2 | Torch ticks |
| 19 | 2 | Energizer ticks |
| 21 | 2 | Unknown (`unk1`) |
| 23 | 2 | Score |
| 25 | 21 | World name (`string[20]`) |
| 46 | 210 | Flags 1-10 (ten `string[20]` fields) |
| 256 | 2 | Board time, seconds |
| 258 | 2 | Board time, hundredths |
| 260 | 1 | Is-save flag (0 or 1) |
| 261 | 14 | Reserved padding (`unkPad`) |

A Pascal `string[N]` occupies `N + 1` bytes: a length byte followed by `N`
storage bytes. The storage bytes after the logical string can contain nonzero
junk; preserve them.

## Board

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 51 | Board name (`string[50]`) |
| 51 | variable | RLE-compressed 60x25 tile grid |
| ... | 86 | `BoardInfo` |
| ... | 2 | Stat count (maximum stat index, not a count) |
| ... | variable | Stats, in index order |

The tile grid is serialized row by row: 60 tiles for row 1, then 60 for row 2,
through row 25. Each RLE run is three bytes:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | Run count |
| 1 | 1 | Tile element ID |
| 2 | 1 | Tile color |

A run count of `0` decodes as 256 tiles because the reference decrements the
byte and underflows. The reader accepts `0`; the writer only emits `1..255`.
Runs may cross row boundaries.

## BoardInfo (86 bytes)

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | Maximum shots |
| 1 | 1 | Is-dark flag (0 or 1) |
| 2 | 4 | Neighbor boards for north, south, west, east |
| 6 | 1 | Re-enter when zapped flag (0 or 1) |
| 7 | 59 | Board message (`string[58]`) |
| 66 | 1 | Start player X |
| 67 | 1 | Start player Y |
| 68 | 2 | Time limit, seconds |
| 70 | 16 | Reserved padding (`unkPad`) |

## Stats

There are `StatCount + 1` stats, numbered from 0. Stat 0 is the player. Each
stat begins with a 33-byte record:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | X |
| 1 | 1 | Y |
| 2 | 2 | Step X |
| 4 | 2 | Step Y |
| 6 | 2 | Cycle |
| 8 | 1 | P1 |
| 9 | 1 | P2 |
| 10 | 1 | P3 |
| 11 | 2 | Follower |
| 13 | 2 | Leader |
| 15 | 1 | Under element |
| 16 | 1 | Under color |
| 17 | 4 | Data pointer (opaque) |
| 21 | 2 | Data position |
| 23 | 2 | Data length |
| 25 | 4 | Unknown (`unk1`) |
| 29 | 4 | Unknown (`unk2`) |

The data pointer field holds a DOS segment:offset pointer. It is runtime state,
not meaningful to this port, but it can be nonzero in existing files, so it is
preserved verbatim.

After the 33-byte record:

- A positive data length is followed by that many inline data bytes.
- A zero data length has no inline data.
- A negative data length means the stat shares the data of the earlier stat at
  index `-DataLen`. The referenced index is a 0-based stat index (the reference
  indexes `Board.Stats[-DataLen]`), is always earlier than the current stat, and
  is never 0. Shared stats carry no inline bytes.

`DataLen` is a signed 16-bit value, so inline data is limited to 32,767 bytes.
`BoardCount` and `StatCount` are signed 16-bit maximum indices.

## Saved games (`.SAV`)

A saved game uses this exact layout. The reference writes it through the same
`BoardClose`/`WorldSave` path as `.ZZT` (`GAME.PAS:152-213`, `763-801`). The
port marks `WorldInfo.IsSave = 1` when writing a saved game as a port
guarantee; the reference sets the flag on the first successful unpause
(`GAME.PAS:1566`), not at save time.

- `WorldInfo.IsSave` is `1` (byte 260 of `WorldInfo`, file offset 264).
- `WorldInfo.CurrentBoard` is the board the player was on.
- The board at `CurrentBoard` is serialized from live runtime state (tiles,
  stat positions, `DataPos`, and object/scroll program bytes, including
  `#ZAP`/`#RESTORE`/`#BIND` edits); `WorldInfo` carries the live counters,
  flags, and save flag. Other boards keep their last serialized runtime state
  (their loaded bytes if never visited).
- Runtime-removed stats are compacted before writing, shifting later stats and
  adjusting `Follower`/`Leader`/`shared_from` like `RemoveStat`
  (`GAME.PAS:927-969`), so a reload cannot address a dead slot. The removed
  stat's `Under` tile was already restored at runtime; compaction leaves the
  live tile untouched.
- The world name is unchanged; `.SAV` saves do not rename the world.
- Resuming runs `BoardEnter` (`GAME.PAS:1307-1319`): the player position becomes
  the board start position and the board clock resets. The save flag also makes
  the editor refuse the file.

## Single-board transfers (`.BRD`)

A `.BRD` file is a little-endian `i16` length followed by one board record: the
same bytes written after each board length in a `.ZZT` (51-byte Pascal board
name, RLE tiles, 86-byte `BoardInfo`, `i16` stat count, stats, and inline data)
(`BoardClose`, `GAME.PAS:152-214`). The editor's import reads exactly `length`
bytes (`EDITOR.PAS:546-550`), replaces the current board, and clears all four
neighbor links (`EDITOR.PAS:558-561`); export writes the record through
`fsutil::write_atomic`. A bad length, short read, corrupt record, or over-cap
stat count is rejected as `EditorError::InvalidBoardFile` without changing the
edited board.

## Trailing bytes

The parser retains any bytes after the final board (world trailing data) and
after the last stat in a board (board trailing data). The writer emits those
bytes unchanged. The reference engine ignores trailing bytes on load and drops
them on save; the port preserves them so unedited files can round-trip
byte-for-byte. Treat trailing bytes as opaque.

## Preservation rules

- Preserve fixed-width Pascal-string padding, `WorldInfo`/`BoardInfo` reserved
  padding, and stat `unk1`/`unk2` bytes. They can be nonzero in canonical files.
- Preserve the opaque stat data pointer bytes.
- When writing, a stat that shares data (`shared_from` / negative `DataLen`)
  must have data bytes equal to its target stat's data. Inconsistent sharing is
  rejected rather than silently dropping edits; edit the target stat or clear
  the sharing link to change shared data.
- Canonical saves zero the 512-byte header padding.
- A world with no boards or a board with no stat 0 is invalid.
