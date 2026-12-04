# 0042 — `#BIND` skips runtime-dead stat slots

- Status: Accepted (implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

The port emulates the reference's compacting stat list with stable indices
(ADR 0033): a removed stat's slot is marked dead instead of shifting later
stats down. The interpreter's `OopIterateStat` port scanned every stable slot
and matched an object's retained `@` name without checking whether the slot was
alive (`SRC/OOP.PAS:217-260`). Because `Engine::remove_object` clears the
program and labels but keeps the name, `#BIND NAME`, `#BIND ALL`, and
`#BIND OTHERS` could select a removed object and copy its empty program and
stale name into the binder.

The reference's `RemoveStat` shifts later stats down and decrements
`StatCount` (`SRC/GAME.PAS:927-969`), so a removed object is outside
`1..Board.StatCount` and cannot be matched. `SELF` sets the index directly to
the executing stat and is unaffected.

## Decision

`Executor::iterate_stat` now skips `Object::alive == false` slots for `ALL`,
`OTHERS`, and named lookups. `SELF` keeps its existing direct-index behavior.
The binder still copies program, labels, and name (DIV-121), and
`remove_object` still retains the name for diagnostics; the dead-slot check is
the minimal fix and keeps the stable-index model intact.

## Consequences

- DIV-125 moves to `CLOSED`, pinned by the named, `ALL`/`OTHERS`, and `SELF`
  interpreter tests.
- A `#BIND` by name after a removal now fails like the reference (the binder
  keeps its current program). A live object with the same name still binds.
- Save/load behavior is unchanged; dead slots still compact on snapshot
  (ADR 0033). `#BIND` still copies rather than shares program bytes (DIV-121),
  and malformed stat-ID bounds keep their safe checks (DIV-124).
