# 0009 — Scroll text, object `TOUCH`, and damaging monsters

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
Milestone 5 completed item, door, passage, terrain, and board-edge touches, but
scrolls stayed inert, touching an object did nothing, and damaging monsters
blocked the player without dealing damage. The reference handles these in
`ElementScrollTouch`, `ElementObjectTouch`, and `ElementDamagingTouch`
(`SRC/ELEMENTS.PAS`), using `OopExecute` for scroll text, `OopSend(-statId,
'TOUCH')` for objects, and `BoardAttack`/`DamageStat` for contact damage.

## Decision
Extend the existing touch pass without changing the world format or ZZT-OOP
surface:

- Scroll stats are loaded into the runtime object list even though they are not
  ticked as objects. `ElementScrollTouch` executes the scroll's raw data through
  the interpreter, which shows one line as a message or multiple lines as a text
  window, then restores the scroll's `Under` tile and clears its data.
- `ElementObjectTouch` sends `TOUCH` to the touched stat with world-event
  semantics (`OopSend(-statId, ...)`), so a locked object ignores it. The label
  runs on the object's next tick.
- `ElementDamagingTouch` subtracts 10 health and queues `Ouch!` when the player
  is not energized, then removes the monster tile so the player can step into
  the cleared square. Energized contact scoring is deferred because the engine
  does not yet carry per-element score values.
- Runtime stat removal restores `Under`, clears the stat's data, and marks the
  runtime object dead. Stat indices are not shifted, unlike the reference
  `RemoveStat`, to keep the object list and existing stat references stable.
- Object OOP errors are reported as `ERR: ...` messages without stopping the
  tick loop, matching the reference `OopError` behavior.

## Consequences
- Scrolls, object `TOUCH` labels, and monster contact now follow the reference
  for the non-energized case and are covered by integration tests.
- Scroll text reuses the interpreter text-window/message split; the TUI drains
  queued messages and texts and renders them as a bottom-row message or modal
  text window.
- Removed monster stats mark their runtime object dead, so stale objects cannot
  resume ticking or overwrite runtime coordinates.
- Leaving removed stats in place avoids reindexing objects mid-tick, at the cost
  of a dead stat slot until runtime-state save exists.
- Follow-up: energized scoring, `ReenterWhenZapped`, full element AI,
  projectiles, dark-room rendering, and runtime-state save.

## Alternatives considered
- Shift stats and objects on removal like `RemoveStat` — faithful indexing, but
  it invalidates stat IDs held by callers and complicates in-flight ticks.
- Show scroll data directly as text without running the interpreter — simpler,
  but loses embedded commands, hyperlinks, and the reference single-line
  behavior.
- Execute `TOUCH` immediately on contact — simpler tests, but diverges from
  `OopSend` timing and object lock semantics.
