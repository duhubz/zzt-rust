# 0014 — Runtime-state save (`.SAV`) and the in-game save prompt

- Status: accepted (save-key binding and WASD movement superseded by ADR 0031)
- Date: 2026-11-04
- Owners: zzt-port contributors
- Amended 2026-12-01 (Phase 8 P8.4): the save prompt no longer shows a `Saved`
  notice or stays open on a write error; `GameWorldSave` returns to play
  (`SRC/GAME.PAS:815-826`, `652-680`).

## Context
Milestone 10 finished the game-over/pause/high-score flow and deferred
runtime-state save. The engine already owns the live board, player position,
counters, flags, and runtime object state, but nothing wrote them back to a world
file. The reference saves through `BoardClose` + `WorldSave`
(`SRC/GAME.PAS:152-213`, `763-801`) from the `S` branch of
`ElementPlayerTick` (`SRC/ELEMENTS.PAS:1435`), and resumes through
`WorldLoad` + `BoardOpen` + `BoardEnter` (`SRC/GAME.PAS:691-761`, `1307-1319`).

## Decision
- Treat `.SAV` as the existing `.ZZT` layout with `WorldInfo.IsSave = 1`,
  `CurrentBoard` set to the live board, and the current board serialized from
  runtime state. No new file format is introduced; `.SAV` saves keep the world
  name because the reference only assigns `World.Info.Name` for `.ZZT`
  (`GAME.PAS:823-825`).
- Put saved-game I/O in the engine: `Engine::snapshot()` replaces the current
  board with the live board and sets the save flag as a port guarantee so
  `.SAV` files are recognizable. The reference sets `WorldInfo.IsSave` on the
  first successful unpause (`GAME.PAS:1566`), not inside `WorldSave`; a normal
  `.SAV` load honors the stored flag, while port snapshots set it on save. The
  TUI now follows the reference rule: a normal successful move does not set
  `IsSave`, while a successful unpause does;
  `Engine::save_game` serializes and writes through the shared atomic writer
  (`crate::fsutil::write_atomic`), and `Engine::load_game` parses and constructs
  an engine. `Engine::begin_play` exposes the reference `BoardEnter`
  setup (start position from stat 0, board-time reset, dark-room hint).
- Retain the loaded world's trailing bytes in `Engine` so snapshots round-trip
  them like the `.ZZT` writer.
- Detach `shared_from` links that no longer match their target before writing.
  Runtime stat removal clears data in place, so the live board can violate
  `serialize_world`'s shared-data invariant; valid sharing is kept.
- Put the save prompt and path resolution in `src/tui/`: a `SavePrompt` mode in
  the game-flow state machine with the reference `PROMPT_ALPHANUM` rules
  (`A-Z`, `0-9`, `-`; eight-character stem; first printable key clears the
  default; Escape restores; empty name cancels), the `SAVED` default
  (`SRC/ZZT.PAS:168`), and `<name>.SAV` beside the world.
- Bind uppercase `S` only. Lowercase `s` stays mapped to movement down because
  the port supported WASD at the time; the reference's `UpCase` check has no
  such conflict. ADR 0031 later removed WASD, so both `s` and `S` now save.
- Freeze engine ticks in the save prompt, show `Saved` in the sidebar status
  line after a successful write, and keep the prompt open with the error when
  the write fails.
- Detect a `.sav` extension (case-insensitive) in `main` and load through
  `Engine::load_game` so resume runs `BoardEnter` (amended by ADR 0063: restore
  does not call `BoardEnter`); other paths keep the existing `parse_world` +
  `Engine::new` flow.
- No new dependency and no `.ZZT`/`.HI` format change.

## Consequences
- Players can save mid-game with `S`, resume by opening the `.SAV`, and the
  editor refuses saved games through the existing `IsSave` check.
- Saved games carry the live player position, counters, flags, board tiles, and
  stat positions; Milestone 13 adds runtime object/scroll program bytes and
  `DataPos`. Pending intra-tick sends remain transient.
- Runtime-removed stats are compacted before a board is written, adjusting
  `Follower`/`Leader`/`shared_from` like `RemoveStat` (`GAME.PAS:927-969`), so a
  reload cannot address a dead slot. The removed stat's tile was restored at
  runtime and is left as the live tile.
- A saved board may be larger than the original when shared data is detached;
  the writer's shared-data invariant stays enforced.
- Deferred: the title/monitor menu and its `R` file picker, pending-send
  persistence, and differential testing.

## Alternatives considered
- Save the whole runtime object list in a sidecar format — rejected because it
  would break `.SAV` compatibility and duplicate the world serializer.
- Put save/load in the TUI — rejected because runtime state belongs to the
  engine; the TUI only owns the prompt and path choice.
- Use lowercase `s` for save like the reference — rejected at the time because it
  would remove the port's WASD down movement; uppercase `S` kept both behaviors.
  ADR 0031 later removed WASD and made both `s`/`S` save.
- Write `.SAV` in the current directory like the reference — rejected for the
  same reason as `.HI`: worlds stay self-contained beside their files.

## Amendment

ADR 0063 (2026-11-21) corrects the resume entry: `Engine::load_game` mirrors the
reference `R` path (`GameWorldLoad('.SAV')` -> `WorldLoad`/`BoardOpen` ->
`BoardChange` -> `GamePlayLoop(true)`) and does not call `BoardEnter`. The `.SAV`
writer/format decision here is unchanged.

## Amendment — 2026-12-01 (Phase 8 P8.4, NEW-D)

`GameWorldSave` prompts and writes; it shows no `Saved` notice and returns to
the play loop (`SRC/GAME.PAS:815-826`). A write error calls `DisplayIOError`
(`652-680`) and then resumes play after the blocking `Error # 0` text window
closes (DIV-228, closed 2026-12-02). The save prompt therefore closes on both
success and failure, and `status()` reports only `Pausing...`.
