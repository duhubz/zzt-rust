# 0037 — Compatibility limits and remaining visual/OOP fidelity

- Status: Accepted (Milestone 33; accepted 2026-11-10; implemented 2026-11-08, board-limit follow-up 2026-11-09)
- Date: 2026-11-08
- Owners: zzt-port contributors

## Context

The Milestone 29/31 findings left five small compatibility gaps:

- the reference writes each board record through a fixed 20,000-byte
  `TIoTmpBuf` (`SRC/GAMEVARS.PAS:149`, `SRC/GAME.PAS:152-213`), while the port
  only rejected records that did not fit the two-byte `.ZZT`/`.BRD` length. The
  reference's load path uses dynamically allocated `BoardData`, so the 20,000
  byte limit is a DOS memory constraint, not a file-format limit;
- `WorldGetFlagPosition` returns the **last** matching flag slot
  (`SRC/OOP.PAS:303-332`), while the port cleared the first;
- `ElementObjectDraw` indexes `Board.Stats[-1]` when an `E_OBJECT` tile has no
  stat (`SRC/ELEMENTS.PAS:949-952`), which is undefined with range checking off;
- `ElementPlayerTick` flashes the player tile color as well as the glyph
  (`SRC/ELEMENTS.PAS:1322-1338`), while the port only flipped the glyph;
- `OopError` displays reference strings such as `Bad #PUT` and
  `Bad command <text>` (`SRC/OOP.PAS:40-44`, `179`, `463`, `595`, `739-746`,
  `759-761`, `806`), while the port displayed its lowercase typed error text.

These are compatibility-limit, cosmetic, and diagnostic differences. None
changes the `.ZZT`/`.SAV`/`.HI` byte layouts.

## Decisions

### 1. Board-record limit follows the file format, not the DOS buffer

`world::MAX_BOARD_BYTES` is `i16::MAX` (32,767), the largest record the two-byte
`.ZZT`/`.SAV`/`.BRD` length field can encode. `parse_board` rejects an input
record above the limit and `serialize_board` rejects an output record above it
with `WorldError::BoardTooLarge { len }`. Because `serialize_world` and the
editor's `.BRD` export both call `serialize_board`, the guard covers `.ZZT`
saves, `.SAV` snapshots, and editor export.

The reference's 20,000-byte `TIoTmpBuf` is a DOS memory constraint; its
`WorldLoad` path reads boards into dynamically allocated `BoardData`, and only
`BoardClose` writes into the fixed buffer. The port deliberately supports the
full 16-bit record length so legacy worlds with boards above 20,000 bytes can be
opened and played. Those files are a port extension and are **not safely
savable** by the original DOS ZZT; the editor shows a notice when saving a board
over 20,000 bytes. This is recorded as DIV-100. The editor import path keeps its existing
`InvalidBoardFile` wrapper for a malformed `.BRD`; a record above the format
limit is one such malformed record.

### 2. Last-duplicate `#CLEAR`

`EngineState::flag_position` and the editor's equivalent now use `rposition`,
matching `WorldGetFlagPosition`'s full scan that keeps the last match
(`SRC/OOP.PAS:303-332`). `flag_set` and `WorldSetFlag` semantics are unchanged:
a flag is set if any slot matches, and `#SET` still fills the first empty slot.
With duplicate flags, `#CLEAR` removes the last duplicate and a later `#IF`
still sees the earlier one.

### 3. Statless object glyph

`ElementObjectDraw` calls `GetStatIdAt(x, y)` and indexes `Board.Stats[-1]`
when no stat occupies the tile (`SRC/ELEMENTS.PAS:949-952`). This was originally
treated as undefined memory, but it is a deterministic `TBoard` alias: `Stats`
follows `Tiles[0..61][0..26]` and `StatCount` (`SRC/GAMEVARS.PAS:80-92,
130-136`), and `BoardCreate` fills the outer border with `TileBoardEdge (1,0)`
(`SRC/GAME.PAS:291-298`). The aliased record has `P1 = 0`, `P2 = 1`, `P3 = 0`,
and `StepX = StepY = Cycle = 256`. The port draws `Board.Stats[-1].P1` (a blank
cell) and models the record (`EngineState::dummy_stat`) so statless object touch,
passages, and bombs match DOS (`tests/statless_quirks.rs`). DIV-008 is therefore
`CLOSED`, not a safety difference.

### 4. Energized player color

`EngineState::update_player_color` applies the reference color/glyph branches to
stat 0's tile after `CurrentTick` advances:

- odd tick: `$0F`;
- even tick: `(((CurrentTick mod 7) + 1) * 16) + $0F`;
- no energizer: the element default `$1F`.

`Engine::tick_with_board_time` runs it before the torch/energizer countdowns and
the stat loop, matching `ElementPlayerTick`'s top-of-tick branch
(`SRC/GAME.PAS:1584-1587`, `SRC/ELEMENTS.PAS:1322-1338`). The engine records the
cycle-start `EnergizerTicks` before the movement touch and countdown, so a touch
in the current cycle does not flash and the expiry tick keeps the toggled glyph
until the next cycle, matching the reference. Stat-backed `E_PLAYER` clones use
the same formula in `tick_player_clone`; the global
`ElementDefs[E_PLAYER].Character` is mirrored in `EngineState::player_character`
and the renderer uses it for every player tile. The tile color is therefore
observable to movement (which carries the old tile color) and to saves, as in
the reference.

### 5. OOP error wording

`OopError::reference_message` returns the reference strings for the variants
that have a reference equivalent (`Bad direction`, `Bad object kind`,
`Bad #BECOME`, `Bad #PUT`, `Bad #CHANGE`, `Bad command <text>`). Port-only
internal variants keep their typed display text. The interpreter now maps
`OopParseTile` failures for `#BECOME`/`#PUT`/`#CHANGE` to `BadBecome`/`BadPut`/
`BadChange` rather than the generic `BadObjectKind`, matching the reference call
sites (`SRC/OOP.PAS:739-762`). Both engine `ERR: ` display sites use
`reference_message()` and keep the priority-5 `#80#10` cue.

## Consequences

- Public API: `world::MAX_BOARD_BYTES` is new; `OopError::reference_message` is
  new; `Editor::board_exceeds_dos_buffer` is new. `WorldError::BoardTooLarge`
  now reports the 16-bit format limit.
- Board records up to 32,767 bytes are accepted on load, `.ZZT`/`.SAV` save, and
  `.BRD` export; 32,768 bytes is rejected. Boards over 20,000 bytes are a port
  extension and are not safely savable by DOS ZZT (DIV-100).
- Duplicate flags clear from the end; `#SET`/`flag_set` behavior is unchanged.
- Energized player tile colors follow the reference formula and are restored on
  expiry; non-player tiles are untouched.
- OOP diagnostics use the reference wording; internal typed errors remain
  available to callers.
- `.ZZT`/`.SAV`/`.HI` formats are unchanged. The statless-object record is
  modeled as the deterministic `Board.Stats[-1]` alias (DIV-008, `CLOSED`).

## Acceptance

Pending human review. The milestone spec is `docs/adr/0037-compatibility-limits-and-remaining-fidelity.md`; every
behavior test cites the reference. The official-world sweep must report no new
P1/P2 findings and zero panics. DIV-006, DIV-007, DIV-009, and DIV-010 close;
DIV-008 was reframed from an accepted safety fallback to a `CLOSED` deterministic
alias on 2026-12-07; the board-size
extension is recorded as DIV-100.
