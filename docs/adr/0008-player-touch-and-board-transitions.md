# 0008 — Player touch effects and board transitions

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
Milestone 4 delivered player movement and a terminal TUI, but the engine only
handled walking and pushing. Item tiles, doors, passages, and board edges still
blocked movement, and the engine kept only the current board. Milestone 5 needs
the player touch effects and board transitions from `ElementPlayerTick`,
`TouchProc`, and `BoardChange` in the reference.

## Decision
Extend the engine runtime without changing the world format or ZZT-OOP surface:

- `Engine` retains the full `Vec<Board>` from the loaded world. `change_board`
  mirrors `BoardChange`/`BoardOpen`: it saves the current runtime board back into
  that list, loads the target board, updates `WorldInfo::current_board`, reloads
  object programs, and updates `BoardInfo::start_player_*` plus
  `board_time_sec` on entry.
- `Engine::move_player` now runs a touch pass before walking. The touch handlers
  mirror `SRC/ELEMENTS.PAS`: ammo (`+5`), gems (`+1` gem, health, `+10` score),
  keys, torches, doors (consume the matching key or report locked), passages,
  water, forest, fake walls, and invisible walls. One-time hint messages use the
  reference `Message*NotShown` flags and are queued through `EngineState::messages`.
- Board edges follow `ElementBoardEdgeTouch`. Stepping past the 60x25 board uses
  `BoardInfo::neighbor_boards`; the player enters the linked board at the
  matching edge coordinate. If the entry tile is blocked, the engine reverts to
  the previous board.
- Passages follow `BoardPassageTeleport`: switch to the stat's `P3` board and land
  on the last passage tile with the same color. The destination passage is kept
  under the player in stat 0 so it remains reusable after the player moves away.
- Scrolls, object `TOUCH` sends, monster contact damage, and full element AI stay
  deferred. Runtime-state save remains out of scope.

## Consequences
- Existing worlds can move between linked boards and collect the basic inventory
  items, so the playable loop now spans more than one board.
- Touch effects stay inside the engine and are covered by integration tests; the
  TUI continues to render the resulting board and sidebar state.
- The engine now owns a copy of every board, which is acceptable for ZZT-sized
  worlds and keeps board transitions independent of the parser.
- Follow-up: implement scroll text, object touch sends, monsters, projectiles,
  dark-room rendering, and runtime-state save.

## Alternatives considered
- Re-parse the world on every board change — simpler ownership, but loses runtime
  edits and costs more than cloning the already-loaded board list.
- Keep board transitions in the TUI — would duplicate game rules and make them
  untestable without a terminal.
- Model passages as ordinary teleports without preserving the destination tile —
  would consume passages and diverge from reference behavior.
