# ZZT-OOP interpreter (Milestone 2 scope)

This document scopes the ZZT-OOP interpreter for Milestone 2. It is derived from
`reference/reconstruction-of-zzt/SRC/OOP.PAS` and the language documentation in
`reference/reconstruction-of-zzt/DOC/LANGREF.HLP`, `LANGTUT.HLP`, and `LANG.HLP`.

## Goal

Parse and execute ZZT-OOP programs embedded in object stats with ZZT 3.2
semantics, without depending on the engine, TUI, or editor. The interpreter
exposes typed results and a small host interface for world mutations so it can
be tested in isolation and integrated with the engine later.

## Deliverables

- `src/oop/` module split into tokenizer/parser and interpreter (the exact file
  layout is an implementation choice).
- Program model: labels, commands, text lines, comments, and object names.
- Tokenizer/parser behavior:
  - Lines beginning with `:` are labels; lines beginning with `'` are comments.
  - `#` commands, case-insensitive words, numeric values, and string arguments.
  - `@objectname` identifiers used by `#SEND`/`#BIND` lookups.
  - CR (`#13`) line handling and NUL end-of-data behavior matching
    `OopReadChar`, `OopReadWord`, and `OopSkipLine`.
- Interpreter behavior for control flow and state:
  - Labels and label jumps via `#SEND`, `#ZAP`, and `#RESTORE`; `#RESTART`,
    `#END`.
  - Flags: `#SET`, `#CLEAR`, `#IF` (including `NOT`, `ALLIGNED`, `CONTACT`,
    `BLOCKED`, `ENERGIZED`, `ANY`), and `THEN`.
  - Object binding: `#BIND`, object names, `#LOCK`/`#UNLOCK`, and
    `ALL`/`OTHERS`/`SELF`/named target lookup.
  - Stat-local state: `#CYCLE`, `#CHAR`, `#BECOME`, `#DIE`, `#IDLE`.
  - World/player effects routed through a host interface: `#GO`, `#TRY`,
    `#WALK`, `#SHOOT`, `#THROWSTAR`, `#GIVE`, `#TAKE`, `#PUT`, `#CHANGE`,
    `#PLAY`, `#ENDGAME`.
- Typed `OopError` (via `thiserror`) for malformed programs, unknown commands,
  invalid directions/values, and missing labels. Library code must not panic on
  malformed input.
- Unit tests beside the code and an integration test that runs a small object
  program. Cite the reference file/symbol in tests that pin derived behavior.

## Host interface

The interpreter must not mutate the terminal or own the game loop. Define a
trait (for example `OopHost`) for effects the engine will implement: move, try,
walk, shoot, item give/take, tile put/change, sound/message output, board
transition, and object lookup. Unit tests use a mock host to assert effects.

## Out of scope

- Engine game loop, element tick/touch behavior, board transitions, and player
  state (later milestone).
- TUI rendering, input, text windows, and sound output (later milestone).
- Editor integration and program editing.
- Save/load of runtime object state.
- Differential testing against the DOS executable.
- Full element metadata (fold into the engine milestone).

## Acceptance criteria

- `cargo test`, `cargo clippy --all-targets --all-features -- -D warnings`,
  `cargo fmt --all -- --check`, and `scripts/check.ps1` pass.
- Tokenizer/parser/interpreter tests cover labels, comments, commands, flags,
  conditionals, object lookup, malformed input, and reference-derived semantics.
- The interpreter runs a small program end-to-end against a mock host with the
  expected state and messages.
- No new dependency without an ADR; use `thiserror` for errors.
- Public API changes are recorded in an ADR and linked from
  `docs/architecture.md`.

## Reference map

- `SRC/OOP.PAS` — tokenizer helpers (`OopReadChar`, `OopReadWord`,
  `OopReadValue`, `OopSkipLine`), direction parsing, label/flag lookup,
  `OopSend`, `OopExecute`, and command dispatch.
- `DOC/LANGREF.HLP` — command reference and argument syntax.
- `DOC/LANGTUT.HLP`, `DOC/LANG.HLP` — language tutorial and overview.
- `SRC/ELEMENTS.PAS` — `ElementObjectTick` object-tick integration and
  `OopExecute`/`OopSend` call sites.
- `SRC/GAME.PAS` — message display and world/player state hooks used by the
  interpreter.
