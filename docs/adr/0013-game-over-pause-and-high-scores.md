# 0013 — Game over, pause, and high scores

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors
- Amended 2026-12-01 (Phase 8 P8.3/P8.4): the game-over key set follows
  `ElementPlayerTick`, the paused screen accepts only Esc, saves show no
  `Saved` notice and return to play on failure, and the post-entry high-score
  table is removed (DIV-074 closed).

## Context
Milestones 4-9 built the player runtime, TUI, and world editor. The engine
already tracked `Health`, `Score`, `ended`, and the reference message flags, but
the TUI never reacted to death and exited immediately on `Q`/Esc. There was no
pause state, no end-game prompt, and no `.HI` high-score reader/writer. The
reference game flow is in `SRC/ELEMENTS.PAS` (`GamePromptEndPlay`, the
game-over branch of `ElementPlayerTick`) and `SRC/GAME.PAS`/`SRC/EDITOR.PAS`
(`HighScores*`).

## Decision
- Add `Engine::is_game_over()`, true when `EngineState::ended` is set or
  `WorldInfo::health <= 0`. `#ENDGAME` already sets health to zero
  (`OOP.PAS:695-697`), so it participates without a new host method.
- Put the `.HI` format in `src/tui/high_scores.rs`: 30 records of a CP437
  Pascal `string[50]` plus a little-endian `i16` score (53 bytes per record,
  1590 bytes per file), matching `THighScoreEntry`/`THighScoreList`
  (`GAMEVARS.PAS:143-148`). Missing or short files fall back to empty names and
  score `-1`; insertion and display follow `HighScoresAdd` and
  `HighScoresInitTextWindow` (`EDITOR.PAS:972-1063`).
- Put the frontend flow in `src/tui/game_flow.rs` as a pure state machine:
  `Playing`, `Paused`, `EndGamePrompt`, `GameOver`, `NameEntry`, and
  `HighScoreDisplay`. It returns engine actions (`Move`, `Shoot`, `Torch`,
  `Exit`); pause and the end-game/name-entry/high-score modals freeze ticks,
  while the game-over board keeps ticking like the reference.
- Show the persistent ` Game over  -  Press ESCAPE` message and ignore player
  actions after death, matching `ElementPlayerTick` (`ELEMENTS.PAS:1340-1346`).
  A tick that heals the player returns to play.
- Implement pause (`P`), unpause only after a successful move, the
  `End this game?` prompt (`ELEMENTS.PAS:1302-1313`, `GAME.PAS:1519-1568`),
  name entry with the reference's empty-name-on-cancel behavior
  (`GAME.PAS:1066-1067`) and 34-column prompt width, and a scrollable
  high-score table.
- Resolve `<world name>.HI` beside the loaded world instead of the current
  directory. Only unsafe path characters are replaced, ordinary punctuation is
  preserved, and Windows device names are prefixed with `_`. Reads are limited
  to the first 1590 bytes of a regular file; saves refuse symlinks and
  non-regular files.
- Keep `tui::run(engine)` for callers without a world path and add
  `tui::run_world(engine, path)`; `main` uses the new entry point.
- No new dependency and no `.ZZT` format or ZZT-OOP change.

## Consequences
- Zero-health games and `#ENDGAME` now reach a game-over screen instead of
  silently ignoring input until the player quits.
- Pause freezes ticks and modals; movement resumes play as in the reference.
- Qualifying scores can be named and persisted to a reference-compatible `.HI`
  file beside the world; the table is reloaded on the next game.
- The TUI exits after the game-over/high-score flow. The title/monitor loop,
  `.SAV` save/restore, game-speed/sound/help menus, and editor high-score
  editing remain out of scope.

## Alternatives considered
- Put high scores in the engine — rejected because the engine owns runtime
  state, not player-facing sidecar files or terminal flow.
- Write `.HI` in the current directory like the reference — rejected because a
  terminal port may be launched from an unrelated directory; resolving beside
  the world keeps worlds self-contained.
- Add a title loop now — rejected as scope expansion; the milestone exits after
  the flow and leaves menus for a later milestone.
- Keep `tui::run` only and pass a global path — rejected because explicit
  `run_world` avoids hidden state and keeps the old API working.

## Amendment — 2026-12-01 (Phase 8 P8.3/P8.4, DIV-074)

The reference game-over path calls `HighScoresAdd(World.Info.Score)` when the
zero-health play loop exits and then returns to the title (`SRC/GAME.PAS:1596-1599`).
`HighScoresAdd` draws the table once, prompts for the name, saves, closes, and
redraws the board; it does nothing for a non-qualifying score
(`SRC/EDITOR.PAS:1039-1069`). There is no interactive table after entry and no
table for a non-qualifying score, so `GameFlow`'s `HighScoreDisplay` mode and its
port-only post-entry update are removed. The title-screen `H` viewer remains the
reference `HighScoresDisplay(1)` with `TextWindowSelect(state, false, true)`.

The original decision also said the game-over screen ignores player actions and
that the paused screen accepts `Q`; the reference keeps running the
`ElementPlayerTick` key case at zero health (`SRC/ELEMENTS.PAS:1340-1349`,
`1407-1456`) and the paused branch accepts only Esc (`SRC/GAME.PAS:1536-1537`).
Those are corrected under P8.4, along with the save notice/error return.
