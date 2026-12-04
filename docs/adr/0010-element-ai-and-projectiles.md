# 0010 — Full element metadata, element AI, and projectiles

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
Milestones 3–6 implemented player movement, touch effects, scrolls, object
`TOUCH`, and non-energized monster contact. The engine still treated every
non-object stat as inert, omitted most `TElementDef` fields, could not shoot,
and only handled board edges when the player stepped outside the 60x25 grid.
Milestone 7 requires the remaining element behavior and projectile support from
`SRC/ELEMENTS.PAS` and `SRC/GAME.PAS` so existing worlds behave faithfully.

## Decision
Extend the engine runtime without changing the `.ZZT` format or the ZZT-OOP
surface:

- Add an `ElementDef` table covering `0..=53` with character, color,
  destructibility, pushability, visibility, place-on-top, walkability, cycle,
  and score value, derived from `InitElementDefs`. Keep existing element
  constants public and re-export the metadata helpers the engine and renderer
  use.
- Dispatch `tick_stat` by the element at the stat's tile position. Object stats
  still run through the OOP interpreter; scrolls animate; bears, ruffians,
  lions, tigers, centipedes, slimes, sharks, and spinning guns follow their
  reference tick procedures; conveyors, duplicators, transporters, blink walls,
  pushers, bombs, stars, and bullets update runtime state.
- Implement `BoardShoot`, player shooting (`Engine::shoot_player`), enemy
  firing, bullet/star movement and collision, ammo use, and per-board
  `MaxShots` checks. OOP `#SHOOT`/`#THROWSTAR` now create enemy projectiles.
- Complete push behavior: recurse through pushables, hand pushes to transporters
  via `ElementTransporterMove`, and damage only destructible targets with
  `BoardDamageTile`. Breakable walls are non-destructible, so pushes cannot
  break them.
- Trigger `ElementBoardEdgeTouch` for interior `E_BOARD_EDGE` tiles as well as
  out-of-bounds steps.
- Mirror `BoardAttack`/`DamageStat`: energized contact scores by element score
  value and destroys monsters; `ReenterWhenZapped` returns the player to the
  board's start position after non-lethal damage.
- Add a pending-send queue so bullet hits on objects/scrolls deliver `SHOT`
  through the interpreter after the element tick completes.
- Keep stat indices stable on removal, marking dead slots instead of shifting
  like `RemoveStat`; cap dynamic stat growth at the reference `MAX_STAT`.
- Update the TUI renderer with reference draw-state characters for conveyors,
  transporters, stars, bombs, duplicators, pushers, spinning guns, blink walls,
  and lines, and map Space to shoot in the last movement direction.

## Consequences
- Existing worlds now get monster AI, projectiles, dynamic elements, complete
  push behavior, interior edges, energized scoring, and `ReenterWhenZapped`.
- `Engine::shoot_player` and the re-exported element metadata expand the public
  engine API; `tick_stat` now accepts any stat-backed element, not only objects.
- Dead stats stay in place to keep runtime object IDs stable. Centipede
  follower/leader links can therefore reference a dead slot until a future
  runtime-state cleanup pass; the current code guards against ticking dead
  slots.
- Projectiles and slimes can append stats during a tick, so object reconciliation
  and dead-slot cleanup run after each element tick.
- Deferred: dark-room rendering and torch lighting in the TUI, the editor,
  runtime-state save, differential testing, and TUI game-over/menu polish.

## Alternatives considered
- Shift stats and objects on removal like `RemoveStat` — faithful indexing, but
  it invalidates stat IDs held by callers and complicates in-flight ticks.
- Model projectiles as OOP objects only — simpler, but loses the reference
  element-specific collision, ricochet, and score behavior.
- Keep player shooting TUI-only — avoids a new engine method, but prevents
  integration tests and reuses less of the reference `ElementPlayerTick` logic.
- Treat breakable walls as destructible during pushes — rejected because the
  reference sets `ElementDefs[23].Destructible := false`, so pushes must leave
  breakable walls intact.
