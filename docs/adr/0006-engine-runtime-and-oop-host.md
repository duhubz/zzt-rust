# 0006 — Engine runtime state and OopHost integration

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
Milestone 2 delivered the ZZT-OOP interpreter with an `OopHost` trait, but no
implementation backed by real board or player state. Milestone 3 needs object
ticks, `WALK` step movement, `THUD` delivery, flags, and player counters wired to
the world model before the TUI can be built. The engine must stay independent of
rendering and input.

## Decision
Add `src/engine/` with:

- `Engine` — owns the current `world::Board`, `WorldInfo`, and the runtime
  `oop::Object` list built from the board's stats.
- `EngineState` — mutable board, counters, flags, tick counter, RNG, and output
  buffers. A private `EngineHost` adapter implements `oop::OopHost` over it while
  object programs are executed.
- `elements` — minimal reference-derived metadata: walkability and pushability.

Object ticks mirror `ElementObjectTick` in `SRC/ELEMENTS.PAS`: execute when the
program position is active, then apply `StepX`/`StepY`; a blocked step sends
`THUD` through `OopSend`. Movement uses the reference `MoveStat` tile/under
handling. Flags and counters stay in `WorldInfo`, matching `WorldSetFlag` and the
`#GIVE`/`#TAKE` counter pointers in `SRC/OOP.PAS`.

Runtime object state is not serialized back into the world yet; saving runtime
state remains out of scope. Bullets, board transitions, element AI, player input,
and full element behavior remain deferred.

## Consequences
- Object programs can run against board state and are covered by unit and
  integration tests.
- The engine exposes board/player state without depending on the TUI.
- Object coordinates and board tiles stay synchronized through `MoveStat`.
- Follow-up: add player movement/input, projectiles, board transitions, full
  element metadata, and runtime-state save support.

## Alternatives considered
- Let `Interpreter` own the engine directly — creates a self-referential
  ownership problem and couples OOP execution to the game loop.
- Execute against a mock or separate model — simpler, but would duplicate board
  and stat state and delay integration bugs.
- Add a full element-definition table now — more faithful, but larger than the
  milestone; walkability/pushability are the only metadata needed for ticks.

## Amendment 2026-12-01 (fix-plan P6.3)

`OopExecute` blocks inside `TextWindowSelect`, and the reference applies a
pending `replaceStat`, the scroll removal, and the `ElementObjectTick` step only
after it returns (`SRC/OOP.PAS:843-860`, `SRC/ELEMENTS.PAS:936-945`,
`1035-1039`). The engine now stores `pending_replacement`,
`pending_object_step`, and `pending_scroll_removal` in `EngineState` and applies
them from `close_text_window` or after a link continuation finishes. A
successful self-link clears the pending replacement because `goto StartParsing`
resets `replaceStat`.

The differential harness needs the oracle's checkpoint timing: the oracle's
instrumented `TextWindowSelect` returns immediately and keeps the window active
(`extras/differential/build/src/TXTWIND.PAS:295-309`). `Engine::complete_blocked_oop_pass`
applies the deferred actions without closing the window and is called only by
the trace replay harness; the TUI keeps the blocking model.
