# 0005 — ZZT-OOP interpreter module and host interface

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
ZZT-OOP programs are stored as raw text in object stats. The original engine
executes them with byte-oriented readers (`OopReadChar`, `OopReadWord`,
`OopReadValue`, `OopSkipLine`) and mutates program bytes in place for `#ZAP`
and `#RESTORE` (`SRC/OOP.PAS`). The interpreter must be faithful to those
semantics without depending on the engine, TUI, or editor, so it can be tested
in isolation and integrated later.

## Decision
Add `src/oop/` with three concerns:

- `tokenizer` — reference-compatible byte readers, direction/item/tile parsing,
  and typed `OopError` values via `thiserror`.
- `parser` — a `Program` model exposing labels, comments, object names, commands,
  moves, text lines, and hyperlinks for inspection and tests.
- `interpreter` — `Interpreter`, `Object`, `RunOutcome`, and the `OopHost` trait.

Execution walks the raw program bytes with the reference cursor semantics rather
than a normalized instruction tree. This preserves CR/NUL handling, `#ZAP`/
`#RESTORE` byte edits, label-prefix matching, and self/target send behavior.
The interpreter owns object programs and stat-local state (`position`, `cycle`,
`char`, `locked`, `step`); the engine implements `OopHost` for movement checks,
tile queries and mutations, projectiles, player counters, flags, sound/message
output, end-game, and object callbacks. No new dependencies are added; the
module uses the existing `thiserror` dependency.

## Consequences
- The interpreter can be unit-tested with a mock host, independent of the game
  loop and terminal.
- Raw-byte execution keeps behavioral fidelity with `OOP.PAS`; the parsed
  `Program` model is advisory and may become stale after `#ZAP`/`#RESTORE`
  unless callers reparse it.
- The engine must translate host callbacks into board and player state, and
  keep object coordinates synchronized with its tile grid.
- Follow-up: wire `OopHost` to the engine, add object-tick movement (`WALK`/
  `THUD`), and integrate text windows with the TUI.

## Alternatives considered
- Parse into an instruction tree and execute that — simpler control flow, but
  loses the reference's byte-position quirks, in-place label edits, and exact
  `#SEND` prefix matching.
- Let the interpreter mutate the world directly — fewer abstractions, but it
  would couple OOP to the engine and make isolated testing and TUI separation
  harder.
- Return an effect list instead of a host trait — easy to inspect, but every
  effect needs a data type and callers lose direct board/player access.

## Amendment 2026-12-01 (fix-plan P6.3)

The reference's `OopError` displays the error, sets `DataPos := -1`, and
returns normally (`SRC/OOP.PAS:40-47`), so a bad `#` command is non-fatal: the
pass still reaches the text/message block and the caller applies the step
(`831-860`). The interpreter now reports the error through
`OopHost::oop_error` and continues instead of returning `BadCommand`.

`OopFindLabel` copies the target and message into `string[20]` fields
(`SRC/OOP.PAS:262-283`, `SRC/TXTWIND.PAS:41`, `315`). The interpreter no longer
uppercases the send label: `OopIterateStat` compares the uppercase `@` name
from `OopReadWord` to the target as passed, so a mixed-case hyperlink target is
case-sensitive, while `OopFindString` remains case-insensitive. Target and
message labels truncate to 20 characters.

`OopHost` gains `defer_stat_replacement`, `text_window_open`, and
`defer_object_step` hooks so a blocking text window can postpone `replaceStat`
and the object step until `TextWindowSelect` returns (`SRC/OOP.PAS:545-552`,
`843-860`, `SRC/ELEMENTS.PAS:936-945`). Mock hosts keep the default no-op
implementations.
