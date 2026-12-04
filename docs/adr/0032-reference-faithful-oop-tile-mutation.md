# 0032 — Reference-faithful OOP tile color mutation and `#BECOME` replacement

- Status: accepted
- Date: 2026-11-07
- Owners: zzt-port contributors

## Context
Milestone 29 Phase A found no P1/P2 defects in the six official worlds, but its
sweep does not inspect ZZT-OOP tile-color mutation semantics. Four low-risk
reference gaps were approved for Phase B, plus a bounded attempt at `#BECOME`
(`docs/adr/0032-reference-faithful-oop-tile-mutation.md`).

The port previously handled `#PUT`, `#CHANGE`, `#IF ANY`, and `#BECOME` like
this:

- `place_tile` used the supplied color, then the source tile color, then `$0F`;
  it ignored the element's default color and the `COLOR_WHITE_ON_CHOICE`
  transform (`OopPlaceTile`, `SRC/OOP.PAS:407-440`).
- `change_tiles` matched raw tile colors instead of `GetColorForTileMatch`
  (`FindTileOnBoard`, `SRC/OOP.PAS:387-405`) and did not normalize the target
  color (`SRC/OOP.PAS:757-771`).
- `#IF ANY` used raw tile-color equality (`SRC/OOP.PAS:377-405`).
- `#BECOME` replaced the tile but left the old stat's cycle, parameters,
  follower/leader, and data pointers in place. The reference removes the old
  stat and adds a fresh one with `StatTemplateDefault` and the new element's
  cycle (`DamageStat` + `OopPlaceTile`, `SRC/OOP.PAS:734-737`, `857-860`;
  `AddStat`, `SRC/GAME.PAS:898-920`).

The runtime deliberately keeps stat indices stable and marks removed slots dead
instead of shifting indices like `RemoveStat` (`SRC/GAME.PAS:927-969`); the fix
must preserve that design.

## Decision
- Port `GetColorForTileMatch` as element metadata (`SRC/OOP.PAS:377-385`):
  - default color below `COLOR_SPECIAL_MIN` (`$F0`) yields
    `ElementDefs[element].Color and $07`;
  - `COLOR_WHITE_ON_CHOICE` (`$FE`) yields
    `((tile.Color shr 4) and $0F) + 8`;
  - otherwise it yields `tile.Color and $0F`.
- Port `OopPlaceTile` color selection (`SRC/OOP.PAS:407-440`):
  - an element default below `COLOR_SPECIAL_MIN` wins outright;
  - otherwise use the supplied color, then the underlying tile color, then
    `$0F`, and apply `((color - 8) * $10) + $0F` for `COLOR_WHITE_ON_CHOICE`;
  - skip the player tile and, for the same-element branch, only recolor the
    tile (`SRC/OOP.PAS:411-435`);
  - when a cycling element replaces a different placeable-on-top under tile,
    apply `AddStat`'s `(color and $0F) + (under.Color and $70)` composition
    (`SRC/GAME.PAS:916-919`).
- `#CHANGE` matches through `GetColorForTileMatch`, skips the player tile, and
  normalizes a zero target color to the element default when that default is
  below `COLOR_SPECIAL_MIN` (`SRC/OOP.PAS:411`, `757-771`).
- `#IF ANY` matches through the same color predicate. The `OopHost` trait gains
  a default raw-color `tile_matches` callback; the engine overrides it with
  `GetColorForTileMatch` (`SRC/OOP.PAS:387-405`).
- `#BECOME` keeps the existing stat slot:
  - restore the stat's `Under` tile like `DamageStat`;
  - place the new tile through `OopPlaceTile` color rules;
  - reset the stat to `StatTemplateDefault` fields (`step_x`/`step_y` zero,
    `p1`/`p2`/`p3` zero, `follower`/`leader` `-1`, empty data, default
    data-pointer bytes) with the new element's cycle;
  - reset the runtime object's stale cycle, character, lock, step, position,
    and name so the later `sync_stats` pass cannot restore the old values;
  - mark the slot dead without restoring the tile again when the new element
    has cycle `< 0` (including `E_EMPTY`), when the `Under` tile is the player,
    or when `Under.element` equals the new element (the reference same-element
    branch does not call `AddStat`).
- `#DIE` and `#BECOME EMPTY` place `E_EMPTY` with the reference `$70` color
  instead of restoring the `Under` tile.
- Queue the non-player `DamageStat` cue before a `#BECOME`/`#DIE` replacement
  (`SRC/GAME.PAS:1199-1206`); `E_OBJECT` remains silent.

## Consequences
- `#PUT`/`#CHANGE`/`#BECOME` colors now follow the reference defaults,
  white-on-choice transform, and `#IF ANY` color predicate. In particular, a
  named color does not match an element whose default color is below
  `COLOR_SPECIAL_MIN` (for example, `#CHANGE RED LION` does not change a lion,
  because the reference predicate returns `$0C and $07 = 4`).
- `#BECOME` visible behavior matches the reference (new element defaults, new
  cycle, empty program), but the reference allocates a fresh stat index. The
  port reuses the slot and keeps indices stable; the existing snapshot
  compaction removes dead slots on save (`world::compact_stat`), so a
  `#BECOME` into a cycle-less element does not resurrect on reload. Other
  stats' `Follower`/`Leader` links that pointed at the reused slot are not
  cleared; the reference `RemoveStat` clears them. This remains part of the
  existing stable-index divergence.
- The `DamageStat` cue for `#BECOME`/`#DIE` matches the reference ordering; it
  is silent for an object, matching the approved M23 sound behavior.
- Deferred divergence: `#PUT`/`#CHANGE` still overwrite a tile without running
  `BoardDamageTile` or `AddStat`. A tile that already owns a stat keeps that
  stat alive (it ticks according to the new tile element), and a cycling target
  does not create a ticking stat. The color composition above still applies,
  but the stat lifecycle does not. This is a broader stat-lifecycle change
  outside the approved color-only fix list and remains documented in
  `docs/adr/0032-reference-faithful-oop-tile-mutation.md`. The non-OOP `add_stat` helper also
  checks the new element's `PlaceableOnTop` rather than the under tile's
  (`SRC/GAME.PAS:916`), a pre-existing divergence not touched here.
- `#BECOME`/`#DIE` restore `Under` and place the new element, but do not run
  `BoardDamageTile` on an `Under` tile that owns a stat; the reference does
  (`OopPlaceTile`, `SRC/OOP.PAS:429-435`). This is part of the same deferred
  stat-lifecycle work.
- Synthetic regression tests cover the color helpers, `#CHANGE`/`#IF ANY`
  matching, the player/same-element guards, placeable-on-top composition, and
  `#BECOME`/`#DIE` replacement with reference citations. The licensed official
  worlds remain untracked.

## References
- `SRC/OOP.PAS:377-385` — `GetColorForTileMatch`.
- `SRC/OOP.PAS:387-405` — `FindTileOnBoard`.
- `SRC/OOP.PAS:407-440` — `OopPlaceTile`.
- `SRC/OOP.PAS:734-737`, `857-860` — `#BECOME` and the replacement path.
- `SRC/OOP.PAS:757-771` — `#CHANGE`.
- `SRC/GAME.PAS:898-920` — `AddStat` and `StatTemplateDefault` (`102-106`).
- `SRC/GAME.PAS:927-969` — `RemoveStat`.
- `SRC/GAMEVARS.PAS:278-280` — `COLOR_SPECIAL_MIN` and
  `COLOR_WHITE_ON_CHOICE`.
