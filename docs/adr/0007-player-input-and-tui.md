# 0007 — Player movement input and terminal TUI

- Status: accepted (movement bindings superseded by ADR 0031)
- Date: 2026-11-03
- Updated: 2026-11-05 (corrected sidebar column mapping)
- Owners: zzt-port contributors

## Context
Milestone 3 delivered an engine with board state and object ticks, but the player
stat was inert and there was no frontend. Milestone 4 needs player movement
against the same engine state and a terminal renderer for the 60x25 board plus
the 20-column status sidebar. ADR 0001 planned `ratatui`/`crossterm` for this
milestone.

## Decision
Add player movement to the engine and a `src/tui/` frontend:

- `Engine::move_player(delta_x, delta_y)` implements the cardinal movement branch
  of `ElementPlayerTick` in `SRC/ELEMENTS.PAS`: push boulders, sliders, or an
  armed-pushable bomb, then move onto the tile when walkable. Other item and
  monster touch effects are deferred, so those tiles currently block movement.
  It returns `PlayerMove::{Moved, Blocked, OutOfBounds}` and synchronizes stat 0
  plus any pushed runtime object positions.
- `tui::render` draws the board and sidebar. Board glyphs use a CP437-to-Unicode
  table and the DOS/CGA palette is mapped to RGB; text elements use the tile
  color byte as the character and the element ID as the background color,
  mirroring `BoardDrawTile` in `SRC/GAME.PAS`. Sidebar counters follow
  `GameUpdateSidebar` in the same file; the hint rows advertise only the
  implemented move and quit controls. The sidebar is 20 columns wide and the
  port draws the reference's vertical border in local column 0
  (`GAME.PAS:112-115`), so local column `n` is absolute column `60 + n`.
  Reference `VideoWriteText` x values are 0-based, so a reference label at
  `x = 64` sits at local column 4 (absolute 64), the same position the port
  uses (`GAME.PAS:1422-1455`). The port's uniform white sidebar style is the
  remaining cosmetic divergence.
- `tui::input` maps arrows and keypad `8`/`4`/`6`/`2` to single-tile movement,
  including repeated key events. WASD was removed by ADR 0031 because the
  reference `InputUpdate` binds only arrows and the keypad digits
  (`SRC/INPUT.PAS:217-234`). The event loop advances the engine on a fixed 55 ms
  tick and exits on Escape or `Q`.
- `main` loads a `.ZZT` file, builds the engine, and runs the TUI.

`ratatui` and `crossterm` are added to `Cargo.toml` as planned in ADR 0001.

## Consequences
- The game is playable from the terminal: load a world, move the player, and see
  the board and counters update.
- Engine movement is testable without a terminal; the TUI keeps rendering and
  input separate from engine state.
- Full element touch effects, item pickup, shooting, board transitions, and
  dark-room rendering remain deferred. Blocked movement currently reports a
  result without displaying a touch message.
- Follow-up: add touch effects, item interactions, board transitions, and the
  remaining element metadata.

## Alternatives considered
- Hand-rolled ANSI rendering — fewer dependencies, but loses the layout and
  input abstractions planned in ADR 0001.
- Put input handling in the engine — would couple gameplay to the terminal and
  make engine tests depend on key events.
- Render through a text snapshot only — easier to test, but not a usable
  interactive frontend.
