# 0033 — Reference-faithful OOP stat lifecycle with stable runtime indices

- Status: accepted (human acceptance 2026-11-08); superseded for stat-array
  semantics by ADR 0043 (2026-11-10), retained for history
- Date: 2026-11-08
- Owners: zzt-port contributors

## Context
Milestone 29 Phase B fixed the OOP tile-color rules and the stable-slot
`#BECOME` reset, but deliberately deferred the stat lifecycle
(`docs/adr/0032-reference-faithful-oop-tile-mutation.md`). The remaining divergences were:

- `#PUT`/`#CHANGE` overwrite a tile without running `BoardDamageTile` or
  `AddStat`; a tile that owns a stat keeps that stat alive, and a cycling target
  does not create a ticking stat.
- `#BECOME`/`#DIE` restore `Under` and place the new element, but do not run
  `BoardDamageTile` on an `Under` tile that owns a stat.
- The stable-slot `#BECOME` path does not clear other stats'
  `Follower`/`Leader` links that pointed at the reused slot.
- Shared-data links (`shared_from`) that pointed at a reused slot are not
  adjusted.
- The non-OOP `add_stat` helper checks the new element's `PlaceableOnTop`
  instead of the under tile's (`SRC/GAME.PAS:916`).

The reference lifecycle is:

- `OopPlaceTile` (`SRC/OOP.PAS:407-440`): the same-element branch only recolors;
  otherwise it runs `BoardDamageTile(x, y)`, then `AddStat` when the new
  element's `Cycle >= 0`, or writes the element/color directly.
- `BoardDamageTile` (`SRC/GAME.PAS:1211`): `GetStatIdAt` plus `DamageStat`, or
  clears the tile element to `E_EMPTY` when no stat owns it.
- `AddStat` (`SRC/GAME.PAS:898-920`): appends a `StatTemplateDefault`, sets
  X/Y/Cycle/Under/DataPos, and composes the color from the *under* tile's
  `PlaceableOnTop`.
- `RemoveStat` (`SRC/GAME.PAS:927-969`): removes the stat, restores `Under`,
  clears any `Follower`/`Leader` equal to the removed index, decrements links
  above it, and shifts later stats down.
- `DamageStat` (`SRC/GAME.PAS:1163-1206`): queues the reference cue, then
  `RemoveStat`.
- `#BECOME`/`#DIE` (`SRC/OOP.PAS:734-737`, `787-791`, `857-860`): save X/Y,
  `DamageStat(statId)`, then `OopPlaceTile(ix, iy, replaceTile)`.

## Decision
Choose **stable-index emulation** (option 2 in
`docs/adr/0033-reference-faithful-oop-stat-lifecycle.md`). The runtime keeps stable stat indices; the
visible lifecycle is emulated:

- **`BoardDamageTile`.** The existing engine helper (`damage_tile`) already
  matches the reference: a stat at the tile is damaged (including stat 0, which
  routes to `DamageStat(0)`), otherwise the tile element becomes `E_EMPTY` and
  the color byte is left unchanged.
- **`OopPlaceTile`.** `EngineState::place_tile` is rewritten to the reference
  order: skip the player tile; compute the `OopPlaceTile` color; recolor only
  when the target element equals the new element; otherwise run
  `BoardDamageTile`, then `AddStat` for a cycling element or write the element
  and color directly. `AddStat` performs the placeable-on-top composition, so
  the earlier `oop_tile_color` shortcut is removed.
- **`#PUT`/`#CHANGE`.** Each matching target is routed through `place_tile` in
  `FindTileOnBoard` scan order. A tile that owns a stat is damaged/removed
  first; a cycling target appends a fresh stat (respecting `MAX_STAT`); a
  cycle-less target leaves no stat. `#CHANGE` still matches through
  `GetColorForTileMatch` and normalizes a zero target color.
- **`#BECOME`/`#DIE`.** Emulate `DamageStat` then `OopPlaceTile` at the saved
  X/Y:
  - restore `Under`, clear the slot's data, and mark it dead;
  - clear other stats' `Follower`/`Leader` links equal to the slot and detach
    `shared_from` dependents;
  - if the new element cycles and differs from the restored `Under`, reuse the
    slot: reset it to `StatTemplateDefault`, set `Under` to the tile left by
    `BoardDamageTile` (usually an `E_EMPTY` tile carrying the restored `Under`
    color, or another stat's restored `Under` if `BoardDamageTile` damaged a
    stat at that position), and apply the `AddStat` composition from that tile;
  - otherwise (player `Under`, same-element `Under`, or a cycle-less element)
    leave the slot dead.
  `#DIE` places `E_EMPTY` `$0F` through the same path, which resolves to the
  `E_EMPTY` default `$70`.
- **Link adjustment.** A removed/reused slot clears `Follower`/`Leader` values
  equal to its index in every stat and detaches later stats whose
  `shared_from` points at it. Links above the slot are left unchanged because
  indices do not shift. This is the documented index divergence from
  `RemoveStat`.
- **`AddStat` composition.** `add_stat` checks `is_placeable_on_top(under)`
  rather than the new element's `PlaceableOnTop`.
- **Save compaction.** Dead slots still compact on `.SAV`/board close through
  `world::compact_stat`, which adjusts `Follower`/`Leader`/`shared_from` for the
  shifted indices.

## Consequences
- `#PUT`/`#CHANGE` now damage the stat on an overwritten tile, create ticking
  stats for cycling targets, and compose placeable-on-top colors through
  `AddStat`. A cycle-less target removes the old stat and leaves no stat.
- `#BECOME` now matches the reference's `DamageStat` + `OopPlaceTile` visible
  behavior: the old stat is retired, `Follower`/`Leader` links are cleared, and
  the new stat's `Under` is the tile left by `BoardDamageTile` (usually an
  `E_EMPTY` tile carrying the old `Under` color, or another stat's restored
  `Under`), not the old stat's `Under`. This corrects the Milestone 29
  expectation that `#BECOME` composed placeable-on-top colors from the old
  `Under`; composition now applies whenever `BoardDamageTile` leaves a
  placeable-on-top tile, including `#PUT`/`#CHANGE` onto a stat-backed tile and
  `#BECOME` onto a position with another stat.
- `ElementScrollTouch` removes `GetStatIdAt(x, y)` after `OopExecute`
  (`SRC/ELEMENTS.PAS:1035-1037`); the port now removes the stat currently at
  the scroll's original position, so a scroll that `#CHANGE`s its own tile
  removes the replacement stat instead of leaving it alive. If the scroll
  changes its own tile to a cycle-less element or runs `#DIE`, `GetStatIdAt`
  finds no stat; the reference calls `RemoveStat(-1)` (undefined), while the
  port falls back to the original stat id and no-ops. If the scroll moves itself
  with `#GO`, the port removes it at its new position; the reference removes
  whatever is at the original position and would leave the moved scroll. Both
  are safety divergences and are not known to affect official worlds.
- Dead slots count toward `MAX_STAT` until save/board close. A cycling
  `#PUT`/`#CHANGE` at the cap is skipped, whereas the reference's immediate
  `RemoveStat` frees a slot first. This is a documented consequence of stable
  indices.
- Reusing the `#BECOME` slot means the replacement cannot be ticked again in
  the same cycle. The reference appends the new stat and can tick it later in
  the same cycle when its cycle matches the new index; this is a documented
  timing divergence.
- `#BECOME` reuses its slot instead of allocating a new index, so the runtime
  object identity and stable indices survive. Removed slots stay in place until
  save/board close; the saved file compacts them like `RemoveStat`.
- A self-`#CHANGE` can remove the executing stat before the rest of its program
  runs. The reference continues from the shifted slot (`SRC/OOP.PAS:823`,
  `SRC/GAME.PAS:942-943`), which usually has no program and stops. The port keeps
  stable indices, so it continues executing the removed object's remaining
  program; `object_replaced`/`object_removed` ignore the dead slot, so a
  following `#BECOME`/`#DIE` cannot mutate the replacement stat. Commands after
  the self-`#CHANGE` can still have effects (messages, flags, sounds) where the
  reference stops; this is a documented stable-index divergence.
- `duplicate_stat` (duplicators) copies the source tile unchanged and does not
  apply `AddStat`'s under-tile `PlaceableOnTop` composition. This is pre-existing
  and deferred to Milestone 31.
- Stat-backed `E_PLAYER`/`E_MONITOR` created by `#PUT`/`#CHANGE`/`#BECOME` are
  not ticked by `tick_stat`; the reference ticks them. Deferred to Milestone 32
  (player clones/black holes).
- Shared data that pointed at a removed/reused slot is written as independent
  data after detaching, rather than pointer-sharing. The bytes and visible
  behavior are unchanged, and `.SAV` serialization stays valid.
- `Follower`/`Leader` links above the removed slot are not decremented because
  indices do not shift. Save compaction adjusts them when slots are removed.
- `add_stat` (used by shots, slimes, and OOP placements) now composes colors
  from the under tile, matching `AddStat` (`SRC/GAME.PAS:916`).

## References
- `SRC/OOP.PAS:407-440` — `OopPlaceTile`.
- `SRC/OOP.PAS:387-405` — `FindTileOnBoard`.
- `SRC/OOP.PAS:734-737`, `757-771`, `787-791`, `857-860` — `#BECOME`,
  `#CHANGE`, `#DIE`, and the replacement path.
- `SRC/GAME.PAS:898-920` — `AddStat` and the under-tile `PlaceableOnTop` check.
- `SRC/GAME.PAS:927-969` — `RemoveStat`.
- `SRC/GAME.PAS:971-1005` — `GetStatIdAt`.
- `SRC/GAME.PAS:1163-1206` — `DamageStat`.
- `SRC/GAME.PAS:1211` — `BoardDamageTile`.
- `SRC/GAMEVARS.PAS:278-280` — color sentinels.
- ADR 0032 — Milestone 29 OOP tile mutation; superseded here for the stat
  lifecycle.
