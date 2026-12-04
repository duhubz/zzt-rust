# 0043 — Reference-faithful stat-array shifting

- Status: Accepted (human direction and milestone acceptance 2026-11-10; implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors
- Supersedes: ADR 0033 for stat-array semantics

## Context

ADR 0033 chose **stable runtime stat indices**: `RemoveStat` marks a slot dead
instead of shifting later stats down, and dead slots compact only on save/board
close. That kept runtime object identity stable and simplified `#BECOME`,
`Follower`/`Leader` links, shared data, and the save path.

The reference does not do this. `RemoveStat` (`SRC/GAME.PAS:927-969`):

- restores `Under` and clears `Follower`/`Leader` links equal to the removed
  index, decrementing links above it;
- decrements `CurrentStatTicked` when the removed stat is before the stat being
  ticked;
- shifts every later stat down by one and decrements `StatCount`.

`OopExecute` (`SRC/OOP.PAS:530-823`) then continues with its local `statId` and
its `with Board.Stats[statId]` / `var position` alias. After a `#CHANGE`/`#PUT`
removes an earlier stat, that slot now holds the next stat, so the interpreter
reads and writes the next stat's record and program. This is the
"Lion, The Switch, And The Wardrobe" glitch (DIV-147): a duplicator or other
normally non-OOP element can execute a few commands.

Stable indices therefore suppress **defined** reference behavior, not just
undefined memory behavior. The human directed the port to pursue fidelity on
2026-11-10. DIV-020, DIV-023, and DIV-147 are the recorded consequences; DIV-017
(message-timer slot lifetime) is the same class.

## Decision

Replace stable-index emulation with the reference's immediate-shift stat array.

- `Board.stats` is always compact. Removing a stat shifts later stats down and
  decrements the stat count; there are no dead slots.
- Runtime objects stay aligned with the compact stat array. `objects[stat_id]`
  always corresponds to `board.stats[stat_id]`; removing a stat shifts both
  arrays.
- The stat loop carries a `CurrentStatTicked`-equivalent cursor. Removing a stat
  before the cursor decrements it; `BoardAttack` decrements it after damaging
  the attacker when the reference does.
- OOP execution resolves the current stat slot dynamically after every command
  that can remove or shift stats. A `#CHANGE`/`#PUT` that removes an earlier
  stat therefore continues on the shifted stat, including the Wardrobe glitch.
- `#BECOME`/`#DIE` follow the reference order: save X/Y, remove the executing
  stat (shifting the array), then `OopPlaceTile` at the saved position. A
  cycling replacement is appended as a new stat; a cycle-less replacement leaves
  no stat.
- `Follower`/`Leader` and `shared_from` indices adjust on removal. `RemoveStat`
  keeps a shared `Data` buffer alive while any member still points at it
  (`SRC/GAME.PAS:933-941`); the whole `shared_from` group is re-linked so the
  earliest survivor owns the buffer and each later survivor points at the
  immediately preceding one, matching `BoardClose`'s largest-earlier-sharer
  scan (`SRC/GAME.PAS:192-198`).
- `MAX_STAT` capacity is the compact stat count; removal frees a slot
  immediately.
- `.SAV`/`.ZZT`/`.BRD` formats are unchanged. Runtime programs and `DataPos` are
  written into the compact stat records before snapshot/board change.

Safety fallbacks for genuinely undefined reference behavior remain: out-of-grid
tile/stat access, statless `E_OBJECT` draws, key/door color index 0, and
out-of-range OOP stat IDs keep their bounds checks (DIV-008/101/114/124).

## Consequences

- DIV-017, DIV-020, DIV-021, DIV-022, DIV-023, DIV-024, DIV-025, DIV-026, and
  DIV-147 are `CLOSED` in Milestone 36. DIV-125's dead-slot skip is moot now that
  dead slots no longer exist.
- Runtime stat indices change when stats are removed. Tests and helpers that
  assume stable IDs were reworked; `Engine::tick_stat` remains a test driver for
  a specific compact index but must not be used to assert stable identity across
  removals.
- The interpreter resets its local `position` to the shifted record's `DataPos`
  after a removal at or before the executing stat, matching the reference's
  `var position` alias. Stats appended mid-pass are materialized so `#SEND`/
  `#BIND`/`ALL` see them; a push-induced shift is drained before re-evaluating
  coordinates.
- `#BECOME` no longer reuses its slot; it removes the old stat and appends the
  replacement. The new stat can be ticked later in the same cycle when its
  cycle matches the new index, matching the reference.
- Scroll removal re-resolves `GetStatIdAt` after execution, matching
  `ElementScrollTouch` (`SRC/ELEMENTS.PAS:1035-1039`); the undefined
  `RemoveStat(-1)` case is a safety no-op.
- P2.2 (2026-11-28) corrected middle-member removal. The earlier re-link only
  followed direct dependents, so removing the middle of a three-sharer
  `[data, -1, -2]` chain promoted the last stat to owner and lost the DOS
  chain. `shared_data_group` now walks the whole chain to its root and
  `relink_shared_group` re-links the survivors to the largest earlier survivor.
  Pinned by `world::tests::removing_a_middle_sharer_keeps_the_dos_chain`,
  `removing_a_middle_sharer_of_a_four_member_chain_keeps_the_dos_order`, and
  `engine::tests::stat_lifecycle::remove_stat_keeps_the_dos_chain_for_a_middle_sharer`.
- Save/load and board changes serialize the compact array; `snapshot` applies
  pending shifts to a copy of the runtime objects before `BoardClose`, so a save
  cannot write a removed stat's program into the shifted record. The old
  `compact_stat` runtime path was removed.
- A duplicator front touch that removes an earlier stat writes `P1`/`Cycle` to
  the shifted stat, matching the reference's post-touch `with` block
  (`SRC/ELEMENTS.PAS:1002-1006`).
- Shift cost is O(n) with at most 151 stats; it is negligible.
- The change was broad: stat lifecycle touches OOP, element ticks, touches,
  projectiles, duplicators, clones, the message timer, save/load, and rendering.
  The official-world sweep still reports 0 P1/P2 and 0 panics.

## Alternatives considered

- **Targeted interpreter shim** for earlier-stat `#CHANGE`/`#PUT` only. Smaller,
  but it would not match general stat-index behavior (links, `CurrentStatTicked`,
  `#BECOME`/`#DIE`, scroll removal, saves) and would create a second stat model.
- **Compatibility flag** selecting stable or shifting semantics. Doubles the
  test matrix and leaves the default unfaithful.
- **Accept DIV-147** and keep stable indices. Rejected by the human on
  2026-11-10 in favor of fidelity.

## References

- `SRC/GAME.PAS:898-920` — `AddStat`.
- `SRC/GAME.PAS:927-969` — `RemoveStat`.
- `SRC/GAME.PAS:971-1005` — `GetStatIdAt`.
- `SRC/GAME.PAS:1163-1206` — `DamageStat`.
- `SRC/GAME.PAS:1211` — `BoardDamageTile`.
- `SRC/GAME.PAS:1233-1234` — `BoardAttack` cursor adjustment.
- `SRC/OOP.PAS:407-440` — `OopPlaceTile`.
- `SRC/OOP.PAS:530-823` — `OopExecute`, `OopSkipLine`, and the command loop.
- `SRC/OOP.PAS:734-737`, `757-771`, `787-791`, `857-860` — `#BECOME`,
  `#CHANGE`, `#DIE`, and replacement.
- `SRC/ELEMENTS.PAS:938`, `1035-1037` — object/scroll `OopExecute` calls and
  scroll removal.
- ADR 0033 — the stable-index decision this ADR supersedes.
- `docs/adr/0043-reference-stat-array-shift.md` — implementation plan.
- `docs/spec/reference-resources.md` — Museum Lion/Wardrobe article and the
  glitch test.
