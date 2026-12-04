# 0035 — Shift+arrow shooting, passage pause, title debug prompt, and speed mapping

- Status: Accepted (Milestone 32 Phase A; accepted 2026-11-10; implemented 2026-11-08)
- Date: 2026-11-08
- Owners: zzt-port contributors

## Context

Milestone 31 closed the OOP text-window and message-timer gaps. Four
player-facing input/timing gaps remained scheduled in `docs/divergences.md`
(DIV-001..DIV-004, DIV-016):

- `ElementPlayerTick` shoots when Shift is held with a direction key and also on
  Space using the last `PlayerDir` (`SRC/ELEMENTS.PAS:1351-1355`); the port only
  handled Space.
- `BoardPassageTeleport` sets `GamePaused := true` (`SRC/GAME.PAS:1348`); the
  port returned `Moved` without a pause signal.
- The title loop handles `'|'` by calling `GameDebugPrompt`
  (`SRC/GAME.PAS:1670-1671`); the port had no title debug prompt.
- The reference derives `TickTimeDuration := TickSpeed * 2` hundredths from the
  speed slider (`SRC/GAME.PAS:1511`, default `TickSpeed = 4`,
  `SRC/ZZT.PAS:166`). The port used `11 ms * (speed + 1)` and kept
  `tick_time_duration = 8` regardless of the slider.

These changes touch input, flow state, and timing only. The `.ZZT`/`.SAV`/`.HI`
formats are unchanged.

## Decisions

### 1. Shift+arrow shooting carries a direction

`GameFlow::handle_playing` receives the full `KeyEvent` so it can inspect
`KeyModifiers::SHIFT`. When Shift is held with a movement key, it returns
`FlowAction::ShootDir(dx, dy)`; the TUI sets `last_direction` to that delta and
calls `Engine::shoot_player(dx, dy)`. Space keeps `FlowAction::Shoot` and uses
the stored `last_direction`. This mirrors the reference, which updates
`PlayerDirX/Y` from `InputDeltaX/Y` before the shot attempt, so a failed shot
(no ammo, `MaxShots`, no-shooting board) still updates the direction. Shift
without a direction does not shoot.

### 2. Passage pause is a one-shot engine signal

`EngineState` gains `passage_paused: bool`, set by `teleport_passage` after a
successful board switch and `BoardEnter`, with a
`take_passage_paused()` accessor analogous to `take_reentered()`. The TUI calls
`GameFlow::begin_paused()` after a passage move. A blocked passage (missing
board or no stats) does not set the signal. The reference sets `GamePaused`
before the transition sound/`BoardEnter` (`SRC/GAME.PAS:1348-1352`); the port
sets it at the end of the same teleport path, which is observationally
equivalent because the flow pauses after the move returns.

### 3. Title debug prompt reuses the shared prompt rules

`TitleMenu` gains `MenuMode::DebugPrompt` with the same eleven-column buffer and
first-printable-key-clear behavior as the in-game prompt. The prompt key handling
is factored into `game_flow::debug_prompt_key`, shared by `GameFlow` and
`TitleMenu`, so Backspace/Left delete, Esc cancels, and Enter accepts. The menu
returns `MenuAction::Debug(String)`; the TUI applies it through
`Engine::debug_command` on the loaded engine, which refreshes `DebugEnabled`
after the flag change (including a cancelled prompt), matching
`SRC/GAME.PAS:1380`.

The title prompt is rendered through the existing shared text-window modal. The
engine's completion cue is discarded because the debug prompt modal freezes
audio (DIV-095); the monitor screen itself now plays title-board cues (ADR 0052).
This is a port-only audio divergence, not a command divergence.

### 4. Speed mapping follows `TickSpeed * 2` hundredths

`SPEED_STEP_MS` becomes `20` and `TitleMenu::tick_rate` returns
`Duration::from_millis(20 * speed)`. `Engine::set_tick_speed(speed)` sets
`tick_time_duration = speed * 2` (clamped to the reference `0..=8`), so the
message timer uses `P2 := ticks div (TickTimeDuration + 1)` with the selected
duration (`SRC/GAME.PAS:1157`). The TUI calls it when play starts: menu-selected
games, direct `--play`/`.SAV` launches, and configure-then-play launches.

Speed `0` maps to a zero-duration poll, matching the reference's "no wait"; the
port therefore busy-loops at speed `0` (a documented consequence). The default
speed `4` maps to 80 ms; speed `8` to 160 ms.

## Consequences

- Public API: `FlowAction` gains `ShootDir(i16, i16)`; `GameFlow::handle_key`
  keeps its signature, while `handle_playing` takes the full `KeyEvent`.
  `Engine::set_tick_speed` and `EngineState::take_passage_paused` are new;
  `MenuMode` gains `DebugPrompt` and `MenuAction` gains `Debug(String)`.
- The default tick is now 80 ms instead of 55 ms; the board clock and audio
  scheduler follow the engine tick, so cues and drums run at the reference
  cadence for the selected speed.
- The title prompt can change live engine state (health, ammo, flags, `DARK`,
  `ZAP`) before `P` starts play, matching the reference global debug state.
- `TickTimeDuration` now follows the slider, closing DIV-001, DIV-002, DIV-003,
  DIV-004, and DIV-016.
- The title prompt's completion cue is not audible while the menu is displayed;
  the in-game `?` prompt is unchanged.
- Speed `0` intentionally busy-loops instead of sleeping; no floor is added.

## Acceptance

Pending human review. The milestone spec is `docs/adr/0035-input-pause-title-prompt-and-speed.md`; tests
cite the reference for every behavior. Phase B (stat-backed player/monitor tiles
and black holes) remains in `docs/adr/0036-stat-backed-player-monitor-ticks.md` under ADR 0036.

## Amendment — 2026-12-01 (Phase 8 P8.4, NEW-E)

`SidebarPromptSlider` exits on Enter, Esc, or `InputShiftPressed`
(`SRC/GAME.PAS:458-499`, `494`). `InputShiftPressed` is set only when a movement
delta exists (`SRC/INPUT.PAS:239-242`), so Shift+Left/Right applies the delta and
closes the slider, Shift+Up/Down closes without changing the value, and
Shift+letter does nothing. The speed slider now follows that rule.
