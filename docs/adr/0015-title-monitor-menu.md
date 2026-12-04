# 0015 — Title/monitor menu, pickers, and editor handoff

- Status: accepted (menu-tick freeze superseded by ADR 0052)
- Date: 2026-11-04
- Owners: zzt-port contributors
- Superseded in part by: `0052` — the monitor screen now ticks board 0 and plays
  its cues; modals still freeze.
- Amended 2026-12-01 (Phase 8 P8.2): the built-in About fallback is removed;
  `A`/`JustStarted` load `ABOUT.HLP` and skip when it has no lines (DIV-063).

## Context
Milestone 11 completed runtime-state save but deferred the title/monitor menu.
The reference starts every session in `GameTitleLoop` (`SRC/GAME.PAS:1610-1686`),
which shows board 0 with stat 0 replaced by `E_MONITOR` (`GAME.PAS:1500-1502`)
and offers world/saved-game pickers, play, speed, About, high scores, the editor,
and quit. The port instead jumped straight into play and exited the application
when a game ended, so players could not choose a world, restore a saved game from
inside the game, adjust speed, or return to the title screen after a game over.

## Decision
- Add `Engine::enter_monitor`/`leave_monitor` to mirror `BoardChange(0)` plus the
  monitor/player tile replacement (`GAME.PAS:1620`, `1500-1502`, `1604-1605`,
  `1643`). Monitor mode is display-only: `Engine::snapshot` restores the player
  tile in the live board copy, so a `.SAV` cannot persist the monitor glyph.
- Put the terminal-free menu state machine in `src/tui/menu.rs` (`TitleMenu`,
  `MenuMode`, `MenuAction`). The terminal loop owns world loading and editor
  handoff because both replace the engine and the TUI's terminal.
- Resolve world and saved-game pickers beside the loaded world rather than the
  current directory, matching the existing `.HI`/`.SAV` port choice. Entries are
  sorted case-insensitively for deterministic tests; DOS `FindFirst` uses
  directory order.
- Use the reference descriptions for `TOWN`, `DEMO`, `CAVES`, `DUNGEONS`, `CITY`,
  `BEST`, and `TOUR` (`WorldFileDescValues`, `SRC/ZZT.PAS:130-144`), and append
  `Exit` like `GameWorldLoad` (`GAME.PAS:855`). The picker shows 16 content rows
  (18 with borders, `ZZT.PAS:160`) and pages by 14 (`TXTWIND.PAS:339`, `425`);
  `.zzt` matching is case-insensitive for case-sensitive filesystems.
- Sanitize terminal control characters in filenames, notices, sidebar text, and
  text windows so a malicious world filename cannot inject escape sequences.
- Map the reference `TickSpeed` range `0..=8` (default `4`, `ZZT.PAS:166`) to
  `11 ms * (speed + 1)`. The default keeps the existing 55 ms tick; higher
  values are slower, matching the reference's delay semantics
  (`GAME.PAS:1511`, `1582-1589`).
- Freeze engine ticks while the menu is shown. The reference ticks board 0
  objects during the monitor loop, but title boards are static in practice;
  freezing keeps the menu deterministic.
- Start menu-selected games paused (`GamePaused := true`, `GAME.PAS:1680`) and
  unpause on a successful move. The play loop sets `World.Info.IsSave` on a
  successful move (`GAME.PAS:1566`); `P` reloads the `.ZZT` when that flag is
  set or the live engine is game over, so it never resumes a dead game.
- Rename `FlowAction::Exit` to `FlowAction::EndGame`: game-over/end-game prompts
  return to the title menu, and only the monitor's `Quit ZZT?` exits the
  application. Keep `ReturnBoardId` set when the world is loaded (`GAME.PAS:1631`)
  so `P` does not resume the board where the player died.
- Make `zzt-port <world.zzt>` open the menu by default and add `--play` for the
  old direct-play path. `zzt-port <saved-game.sav>` keeps direct resume. Return
  `TuiOutcome` (`Quit` or `Edit(PathBuf)`) from the TUI so `main` can restore the
  terminal, run the editor, reload the world, and re-enter the menu. The editor
  UI returns its final path so a save-as is reflected in the reloaded menu.
- Use a built-in About window instead of reading `ABOUT.HLP` from `ZZT.DAT`; the
  port does not ship the resource file. The text credits ZZT 3.2, Tim Sweeney,
  Epic MegaGames, The Reconstruction of ZZT, and the project licenses.
- No new dependency and no `.ZZT`/`.HI`/`.SAV` format change.

## Consequences
- The menu is the default entry point for `.ZZT` worlds; `--play` preserves the
  previous direct-play behavior.
- Players can switch worlds, restore saved games, adjust speed, view high
  scores/About, open the editor, and quit from one screen.
- Ending a game returns to the menu instead of terminating the process.
- Monitor mode is engine state, but snapshots stay clean; menu ticks were frozen
  and the speed mapping is a documented port divergence. ADR 0052 supersedes the
  tick freeze: the monitor screen now ticks board 0 and plays its cues, while
  modal menus still freeze.
- Deferred: the no-argument `TOWN` default, the `zzt.cfg` configuration screen,
  sound configuration, order form/registration message, `.BRD` transfer,
  `.HLP` editing, editor high-score editing, the debug prompt, differential
  testing, and `.SAV` restore of runtime-only OOP state.

## Alternatives considered
- Keep direct play as the default and add `--menu` — rejected because the
  reference title loop is the entry point and the menu is the milestone's goal.
- Put menu state in `GameFlow` — rejected because world loading and editor
  handoff replace engine/TUI state; a separate `TitleMenu` keeps the play flow
  focused.
- Mutate board 0 for the monitor tile and save it — rejected because the monitor
  glyph would leak into snapshots.
- Read `.HLP` resources from `ZZT.DAT` — rejected because the port does not ship
  the resource archive; a built-in attribution window is self-contained.
- Tick board 0 objects while the menu is open — rejected to keep menu timing
  deterministic and avoid object programs changing menu state. Revisited in
  ADR 0052, which ticks only while the monitor screen is shown and keeps modal
  menus frozen.

## Amendment — 2026-12-01 (Phase 8 P8.2, DIV-063)

The decision's "built-in About window" alternative no longer applies. `A` and
the startup `JustStarted` screen call `TextWindowDisplayFile('ABOUT.HLP',
'About ZZT...')` and open the viewer only when the DAT-then-plain lookup yields
lines (`SRC/GAME.PAS:1411-1414`, `SRC/TXTWIND.PAS:619-632`, `626`); an absent or
empty resource leaves the monitor unchanged. The file viewer also follows the
reference's `TextWindowSelect` title hint and `Alt-P` printing. See DIV-063 and
DIV-050.
