# Title/monitor screen fidelity

Reference path: `GameTitleLoop` (`SRC/GAME.PAS:1610-1686`) calls
`GamePlayLoop(boardChanged)` with `GamePaused = false` and
`GameStateElement = E_MONITOR` (`SRC/GAME.PAS:1619-1626`, `1500-1502`). Board 0
is the title board; the player tile is replaced by the monitor glyph.

This is the audit used for the 2026-11-16 title-board message/text-window fix.
It complements ADR 0052 (ticks and audio) and DIV-066.

| Behavior | Reference | Port | Status |
| --- | --- | --- | --- |
| Switch to board 0 and replace stat 0's tile with `E_MONITOR` | `GAME.PAS:1620`, `1500-1502` | `Engine::enter_monitor` | Ported |
| Draw the monitor sidebar and `Pick a command:` row | `GAME.PAS:1420-1482`, `1505` | `render::monitor_sidebar_lines*` | Ported |
| Clear the message line on every monitor `GamePlayLoop` entry | `GAME.PAS:1503-1506` | `Engine::enter_monitor`, `Engine::refresh_monitor` | Ported (fixed 2026-11-16) |
| Reassert the monitor tile on re-entry (a title stat may have changed it) | `GAME.PAS:1500-1502` | `Engine::refresh_monitor` | Ported (fixed 2026-11-16) |
| Restore stat 0's player tile on every `GamePlayLoop` exit, including modal/command exits | `GAME.PAS:1604-1605` | `Engine::suspend_monitor` on modal/quit exits, `Engine::leave_monitor` on play exits; an immediate command re-entry collapses the exit/entry to a net monitor tile | Ported (fixed 2026-11-16) |
| Reset `CurrentTick` and `CurrentStatTicked` at loop entry | `GAME.PAS:1515-1516` | `Engine::enter_monitor`/`refresh_monitor` reset the deterministic phase; `tick_monitor` starts the stat loop at 1 | Ported with DIV-104 (deterministic phase) |
| Run `TransitionDrawBoardChange` when `boardChanged` is true | `GAME.PAS:1508-1509` | `EngineState::draw_board_transition` | Ported (DIV-162 closed) |
| Reload board 0 on each outer `GameTitleLoop` iteration | `GAME.PAS:1620` | `Engine::enter_monitor` (`change_board(0)`) | Ported; `boardChanged` only gates the transition draw |
| Set `TickTimeDuration := TickSpeed * 2` at loop entry | `GAME.PAS:1511` | `TitleMenu::cycle_hundredths`, `timing::TickTimeCounter`, `Engine::set_tick_speed` | Ported (ADR 0054) |
| Tick board-0 stats at the title cadence | `GAME.PAS:1518-1591` | `Engine::tick_monitor` on the shared foreground counter | Ported (ADR 0052/0054) |
| Stat 0 `E_MONITOR` consumes the reference command keys | `ELEMENTS.PAS:1497-1501` | `run_loop` menu key handling, `monitor_transition` | Ported (direct TUI handling) |
| Tick objects and run ZZT-OOP | `ELEMENTS.PAS:932-947`, `OOP.PAS` | `Engine::tick_object` | Ported |
| One OOP text line becomes a bottom-row message | `OOP.PAS:850-853`; `ELEMENTS.PAS:62-78` | `OopHost::message`, `Engine::message_state`, `draw` | Ported (fixed 2026-11-16) |
| `DisplayMessage` redraws the border when replacing an existing timer | `GAME.PAS:1151-1153` | Stateful `message_state` renderer hides the old line until the new timer ticks | Equivalent |
| Multiple OOP text lines open a blocking text window | `OOP.PAS:831-845`; `TXTWIND.PAS:273-368` | `OopHost::show_text`, `draw_menu`, `handle_text_window_key` | Ported (fixed 2026-11-16) |
| Resume the interrupted stat cycle after a title text window closes | `GAME.PAS:1570-1591` | `Engine::tick_monitor` resume path | Ported (fixed 2026-11-16) |
| Play title-board cues from `#PLAY`, shots, damage, etc. | `OOP.PAS`, `SOUNDS.PAS` | `PlayUi` queue; cues advance on the independent PIT sound clock | Ported (ADR 0052/0053, DIV-032 note) |
| Clear the sound queue when any monitor command key exits the loop | `GAME.PAS:1594` | `run_loop` clears `PlayUi` for every command-key `Leave`/`Reenter` (modal-close re-entry does not re-clear) | Ported (fixed 2026-11-16) |
| Clear sidebar row 5 on monitor exit | `GAME.PAS:1600-1601` | `render::menu_prompt_lines` / monitor sidebar | Ported (DIV-158) |
| Reset `SoundBlockQueueing` on exit | `GAME.PAS:1607` | `PlayUi::clear` | Ported |
| Reset `GamePlayExitRequested` at entry | `GAME.PAS:1512` | One-shot `monitor_exit_requested` consumed after each tick | Equivalent |
| Block the tick loop in title modals (pickers, About, high scores, speed, configure, quit, debug) | `GAME.PAS:1628-1676` | `monitor_ticks` gating | Ported |
| Start play paused and unpause on a successful move | `GAME.PAS:1678-1683`, `1562-1567` | `start_play`, `GameFlow` | Ported |
| Return to board 0 after play ends | `GAME.PAS:1682-1684` | `handle_play_key` end-game path | Ported |
| `N` exits the monitor loop but has no `GameTitleLoop` case | `ELEMENTS.PAS:1499`, `GAME.PAS:1628-1676` | Treated as a monitor command: clears the cue, refreshes the tile/message | Ported (fixed 2026-11-16) |
| `Alt-P` print from a text window | `TXTWIND.PAS:340-341` | Wired for help windows only; engine OOP title/play windows, About, and high-score viewers ignore it | Gap |
| `TextWindowSelect` accept on Enter or Shift+Left/Right | `TXTWIND.PAS:291`, `362`; `INPUT.PAS:239-242` | `tui::input::is_text_window_accept`; engine OOP windows, About, high scores, pickers, and help windows accept Enter or Shift+Left/Right (and keypad `4`/`6`). Shift+Up/Down moves, Shift+PageUp/PageDown pages, Shift+letters are no-ops | Ported (fixed 2026-11-16) |
| `TextWindowSelect` label/file selection in a file viewer | `TXTWIND.PAS:293-334` | `TitleMenu::activate_about_line`, `GameFlow::activate_help_line`, `engine::find_label_line`; a `!label` jumps to `:label`, a `!-file` opens the linked resource inside the asset directory, and a failed label or missing file closes the viewer | Ported (fixed 2026-11-16) |
| Startup About screen (`JustStarted`) | `GAME.PAS:1616`, `1488-1489`; `TXTWIND.PAS:626` | `SessionOptions::startup_about` opens `TitleMenu::open_startup_about` on the first menu frame when `ABOUT.HLP` has lines; an absent resource skips the screen. `--configure` waits until the configuration screen closes | Ported (fixed 2026-11-16) |
| Startup About backdrop and post-About board transition | `GAME.PAS:1488-1497` (About over the blank `WorldCreate` board, then `WorldLoad` + `BoardChange(0)` + `TransitionDrawBoardChange`) | The port loads the startup world before the TUI (DIV-065), so About draws over the loaded title board; `enter_monitor` runs the transition before About | DIV-065 (startup load order) |
| Startup world load (`StartupWorldFileName`, default `TOWN`) | `GAME.PAS:1490-1497` | CLI/`zzt.cfg` world; menu-first startup | DIV-060/DIV-065 |
| Random `CurrentTick := Random(100)` at loop entry | `GAME.PAS:1515` | Deterministic phase reset at monitor/play entry | DIV-104 |
| Independent ~18.2 Hz sound timer | `SOUNDS.PAS` | One duration unit per 54.925 ms PIT tick, independent of game/menu speed | DIV-030/DIV-032 closed (ADR 0053) |
| Title debug-prompt completion cue | `GAME.PAS:1405`, `1670-1671` | Kept and played on the PIT sound clock | DIV-095 closed (ADR 0053) |
| Joystick/mouse/40-column monitor input | `GAME.PAS`/`INPUT.PAS` | Keyboard-only | DIV-067 |
| `E_TEXT_*` tiles | Static draw | Static draw | Ported (no tick behavior) |
| `#ENDGAME` on a title object sets health 0 | `OOP.PAS:695-696` | `EngineState::end_game` | Ported; the monitor does not show the game-over line |

## Notes

- The title message line is drawn even while a menu modal is open, because the
  reference clears it on the next `GamePlayLoop` entry, not when the modal opens.
- A title text window takes priority over the menu's own modal window; the
  reference blocks inside `TextWindowSelect` before `GameTitleLoop` can handle a
  menu key.
- The reference restores stat 0's player tile on every `GamePlayLoop` exit and
  reasserts the monitor tile on the next entry; the port's `suspend_monitor` /
  `refresh_monitor` pair mirrors that around title modals.
- A direct-play `--configure` launch never enters monitor mode, so the modal
  re-entry refresh is gated on `Engine::is_monitor_mode()`.
- The reference shows the startup About over the blank `WorldCreate` board, then
  loads the startup world and runs `TransitionDrawBoardChange`. The port loads
  the startup world before the TUI (DIV-065), so About draws over the loaded
  title board and `enter_monitor` has already run its transition.
- `TextWindowSelect`'s `InputShiftPressed` accept is exactly Shift+Left/Right
  (or keypad `4`/`6`): `InputUpdate` sets `InputShiftPressed` only when a
  movement key produced a delta (`INPUT.PAS:239-242`), and the select loop checks
  `InputDeltaY` before Shift (`TXTWIND.PAS:289-290`). Shift+Up/Down moves,
  Shift+PageUp/PageDown pages, and Shift+letters are no-ops.
- The DOS oracle harness still skips dynamic title boards because it renders the
  title immediately after `enter_monitor` without replaying the DOS monitor tick
  cadence. The local-only `CODERED1.ZZT` probe pins the message and credits
  window at the engine level.
