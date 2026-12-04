# ZZT elements

This document lists the element IDs used in ZZT 3.2 tile grids. It is derived
from the constants in `reference/reconstruction-of-zzt/SRC/GAMEVARS.PAS` and the
`InitElementDefs` assignments in
`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS`. Only IDs and names are
documented here; behavior, rendering, and per-element metadata come later.

`MAX_ELEMENT` is 53. The table below covers `0..=53`; IDs not listed are unused
by ZZT 3.2. A tile stores the element ID and a color byte separately, so the
same element can appear in different colors.

| ID | Constant | Name | Notes |
| --- | --- | --- | --- |
| 0 | `E_EMPTY` | Empty | |
| 1 | `E_BOARD_EDGE` | Board edge | Reference `Name` field is empty |
| 2 | `E_MESSAGE_TIMER` | Message timer | Reference `Name` field is empty |
| 3 | `E_MONITOR` | Monitor | Title-screen state |
| 4 | `E_PLAYER` | Player | Playing state |
| 5 | `E_AMMO` | Ammo | |
| 6 | `E_TORCH` | Torch | |
| 7 | `E_GEM` | Gem | |
| 8 | `E_KEY` | Key | |
| 9 | `E_DOOR` | Door | |
| 10 | `E_SCROLL` | Scroll | |
| 11 | `E_PASSAGE` | Passage | |
| 12 | `E_DUPLICATOR` | Duplicator | |
| 13 | `E_BOMB` | Bomb | |
| 14 | `E_ENERGIZER` | Energizer | |
| 15 | `E_STAR` | Star | |
| 16 | `E_CONVEYOR_CW` | Clockwise | Conveyor, clockwise |
| 17 | `E_CONVEYOR_CCW` | Counter | Conveyor, counter-clockwise |
| 18 | `E_BULLET` | Bullet | |
| 19 | `E_WATER` | Water | |
| 20 | `E_FOREST` | Forest | |
| 21 | `E_SOLID` | Solid | |
| 22 | `E_NORMAL` | Normal | |
| 23 | `E_BREAKABLE` | Breakable | |
| 24 | `E_BOULDER` | Boulder | |
| 25 | `E_SLIDER_NS` | Slider (NS) | |
| 26 | `E_SLIDER_EW` | Slider (EW) | |
| 27 | `E_FAKE` | Fake | |
| 28 | `E_INVISIBLE` | Invisible | |
| 29 | `E_BLINK_WALL` | Blink wall | |
| 30 | `E_TRANSPORTER` | Transporter | |
| 31 | `E_LINE` | Line | |
| 32 | `E_RICOCHET` | Ricochet | |
| 33 | `E_BLINK_RAY_EW` | Blink ray (EW) | Reference `Name` field is empty |
| 34 | `E_BEAR` | Bear | |
| 35 | `E_RUFFIAN` | Ruffian | |
| 36 | `E_OBJECT` | Object | ZZT-OOP object |
| 37 | `E_SLIME` | Slime | |
| 38 | `E_SHARK` | Shark | |
| 39 | `E_SPINNING_GUN` | Spinning gun | |
| 40 | `E_PUSHER` | Pusher | |
| 41 | `E_LION` | Lion | |
| 42 | `E_TIGER` | Tiger | |
| 43 | `E_BLINK_RAY_NS` | Blink ray (NS) | Reference `Name` field is empty |
| 44 | `E_CENTIPEDE_HEAD` | Head | Centipede head |
| 45 | `E_CENTIPEDE_SEGMENT` | Segment | Centipede segment |
| 46 | — | — | Unused; no constant is defined |
| 47 | `E_TEXT_BLUE` | Text (blue) | Text element, not a stat |
| 48 | `E_TEXT_GREEN` | Text (green) | Text element, not a stat |
| 49 | `E_TEXT_CYAN` | Text (cyan) | Text element, not a stat |
| 50 | `E_TEXT_RED` | Text (red) | Text element, not a stat |
| 51 | `E_TEXT_PURPLE` | Text (purple) | Text element, not a stat |
| 52 | `E_TEXT_YELLOW` | Text (yellow) | Text element, not a stat |
| 53 | `E_TEXT_WHITE` | Text (white) | Text element, not a stat |

## Text elements

IDs `>= 47` (`E_TEXT_MIN`) are drawn as text tiles, not stat-backed elements.
Their tile color byte holds the character to display, and the element ID selects
the background color with a white foreground (`SRC/GAME.PAS:383-392`). IDs
`47..=53` have the built-in backgrounds above; `53` (`E_TEXT_WHITE`) is the
special white-on-black case. IDs above 53 are outside the reference element
table but still take the text branch: the background is
`((id - E_TEXT_MIN) + 1) * 16` with byte truncation, so 54..=61 are the blinking
colors and 69 is white on light gray. The wiki `Text` page documents this as
"Kryptonite text"; the port keeps safe defaults for the undefined
visibility/touch/stat metadata of those IDs. The reference does not assign names
to these IDs in `InitElementDefs`; the names above describe the rendered color.

## Metadata

`src/engine/elements.rs` exposes `ElementDef` for `0..=53` with the reference
character, color, destructibility, pushability, visible-in-dark,
placeable-on-top, walkability, cycle, and score value. Engine tick dispatch,
push handling, scoring, and rendering use this table.

## Rendering

`src/tui/render.rs` maps element IDs to CP437 glyphs and DOS colors for the
terminal board. Dynamic draw procedures follow the reference for conveyors,
duplicators, transporters, stars, bombs, blink walls, pushers, spinning guns,
and lines, using the current tick and stat fields.

## Touch behavior

`src/engine` implements the reference touch handlers for ammo (`5`), torch (`6`),
gem (`7`), key (`8`), door (`9`), scroll (`10`), passage (`11`), energizer
(`14`), bomb (`13`), slime (`37`), water (`19`), forest (`20`), fake wall
(`27`), invisible wall (`28`), and transporter (`30`). Board edges are handled
when the player touches element `1` anywhere or steps past the 60x25 grid, using
`BoardInfo::neighbor_boards`.

Scroll touches execute the scroll stat's data as ZZT-OOP: one text line becomes a
message, multiple lines open a text window, and the scroll stat is removed.
Touching an object (`36`) sends `TOUCH`; the object runs the label on its next
tick. Damaging elements subtract 10 health and print `Ouch!` when the player is
not energized; the monster tile is removed and the player can step into the
cleared tile. Energized contact scores by the monster's element score value and
destroys it without damage.

## Element ticks

Stat-backed elements follow the reference tick procedures:

- Creatures: bear, ruffian, lion, tiger, centipede head/segment, slime, shark,
  and spinning gun, including seeking/random movement, firing, contact damage,
  centipede follower chains, and slime splitting.
- Dynamic elements: conveyors move pushable tiles around their eight neighbors;
  duplicators copy the live front stat to the back (program, cycle, and step,
  with `DataPos` reset to 0 and an effective `MAX_STAT` cap) and synthesize the
  reference border ring (`x=0`/`61`, `y=0`/`26`) as `E_BOARD_EDGE`/`$00` for a
  front on the outer ring; transporters
  rotate their draw state; blink walls
  emit and retract rays; pushers push tiles ahead; bombs count down and damage
  surrounding tiles; stars seek the player and expire; bullets move, ricochet,
  and collide.
- Projectiles: player and enemy `BoardShoot` create bullet/star stats, enforce
  per-board `MaxShots` and ammo for the player, and deliver `SHOT` to hit
  objects/scrolls on the next tick.
- Message timer: `E_MESSAGE_TIMER` (`2`) lives at `(0, 0)` with cycle 1. Every
  `DisplayMessage` call replaces it, sets `P2 := ticks div (TickTimeDuration + 1)`,
  and writes `Board.Info.Message`; the timer draws `9 + (P2 mod 7)` centered on
  row 24 and removes itself on expiry. The game-over message is suppressed while
  another timer is active.

Complete push behavior recurses through pushables, sends pushes into
transporters, and damages destructible targets. Breakable walls are not
destructible, so pushes do not break them (matching `ElementPushablePush`).
Bomb explosions send `BOMBED` to in-radius objects and scrolls before damaging
tiles (`DrawPlayerSurroundings`, `SRC/ELEMENTS.PAS:1266-1300`). Energized
scoring and `ReenterWhenZapped` follow `BoardAttack`/`DamageStat`.

## ZZT-OOP text windows

Multi-line OOP text opens an engine-owned text window (`OOP.PAS:815-852`). The
title is the object's `@name` (or `Interaction`, or `Scroll` for scrolls), lines
are truncated to 50 characters and capped at 1,024, `$` headings are centered,
`!` links draw a `#16` marker and their post-`;` text, and `:` lines draw their
post-`;` text. Arrows/page keys move the selection and the title shows
`«Press ENTER to select this»` while a link is selected. Enter sends
`!label`/`!object:label` through `OopSend`, or opens `!-file` through the
DAT-then-plain resource loader; a missing or empty file closes the window.

## ZZT-OOP commands

`#ENDGAME` sets health to zero and nothing else, so a later `#GIVE HEALTH` can
revive the game. `#GIVE`/`#TAKE` apply a positive amount only when the result
stays non-negative and in signed-16-bit range; otherwise the inline failure
command runs. An empty tile word in `#PUT`/`#CHANGE`/`#BECOME` selects
`E_BOARD_EDGE` (`1`); tile/color names compare the raw `OopWord` to the
normalized name, so punctuated spellings such as `SLIDER_NS`, `SLIDER:NS`, and
`:` are rejected (ADR 0040). `#ZAP`/`#RESTORE` follow the reference's global
`OopWord` clobber across their lookup loops (ADR 0040).

## Sound effects

`src/engine` queues the reference `SoundQueue` calls for item and terrain touches,
doors, pushables and pushers, transporters and passages, duplicators, bombs,
bullet ricochets and hits, player and OOP shots, scrolls, player
damage/re-enter/death, non-player `DamageStat` cues, torch and energizer expiry,
OOP errors, and the in-game debug prompt. Each request keeps the reference
priority and raw tone/duration bytes; `src/sound.rs` applies the reference
replacement/append rules before the TUI rings the terminal bell. The time-limit
warning, direct movement `Sound` calls, and the saved-game/`SECRET`
`PauseOnError` bell are implemented (ADR 0027); only actual PC-speaker pitch
remains deferred.
