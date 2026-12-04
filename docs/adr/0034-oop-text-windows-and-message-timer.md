# 0034 — OOP text windows, message timer, and combat fidelity

- Status: Accepted (Milestone 31)
- Date: 2026-11-08
- Amended 2026-12-01 (Phase 8 P8.5): a bare `@` title becomes `Interaction`
  even for a scroll, and a one-line message is cut to 50 characters (T1/T2).

## Context

Milestone 30 closed the ZZT-OOP stat-lifecycle gaps. The remaining
highest-impact player-facing gaps are:

- multi-line OOP text is display-only; `$` headings, `!` links, `!label`,
  `!object:label`, `!-file`, conditional links, selection, and paging are not
  modelled (`SRC/OOP.PAS:815-852`, `SRC/TXTWIND.PAS:147-330`);
- messages are TUI-local with a fixed real-time expiry instead of the reference
  `E_MESSAGE_TIMER` stat (`SRC/GAME.PAS:1151-1160`,
  `SRC/ELEMENTS.PAS:62-78`);
- bomb explosions do not send `BOMBED` (`SRC/ELEMENTS.PAS:1266-1300`);
- `#ENDGAME` sets a port-only `ended` flag instead of health zero, so a later
  `#GIVE HEALTH` cannot revive the game (`SRC/OOP.PAS:695`);
- `#GIVE` uses unchecked arithmetic instead of the reference signed-16-bit
  guard (`SRC/OOP.PAS:655-690`);
- duplicators copy the serialized stat, cap at `MAX_STAT`, and skip the
  `AddStat` under-tile color composition (`SRC/ELEMENTS.PAS:963-999`,
  `SRC/GAME.PAS:916-919`);
- an empty tile word errors instead of selecting `E_BOARD_EDGE`
  (`SRC/OOP.PAS:350-375`, `SRC/ELEMENTS.PAS:1538`).

## Decisions

### 1. Engine-owned text windows

The interpreter stays terminal-free. `EngineState` owns an optional
`TextWindow` with the reference state fields that matter to the port:

- `title`, `lines`, `source_stat`, `selected`, `hyperlink`,
  `loaded_filename`, and `viewing_file`.

`OopHost::show_text` gains the source `StatId` so the engine can attribute the
window, default an unnamed object's title to `Interaction` and an unnamed
scroll's title to `Scroll` (`SRC/OOP.PAS:830-837`), and send a selected
hyperlink back to the correct stat.

Lines are truncated to 50 characters and capped at 1,024
(`TTextWindowLine`, `MAX_TEXT_WINDOW_LINES`, `SRC/TXTWIND.PAS:32-35`). The
engine exposes selection/paging/activation methods; the TUI renders the frame,
`$`/`!`/`:` formatting, the selected-row arrows, and the
`«Press ENTER to select this»` hint. A file link is resolved by the TUI through
the existing `zztdat`/`textfile` loader because the engine has no world path;
the TUI then replaces the engine window's lines and `LoadedFilename`.

A selected `!label` / `!object:label` is sent through the interpreter's existing
`send` implementation, so positive-stat self sends ignore the target lock and
in-world sends respect it (`SRC/OOP.PAS:487-515`). The window closes first, like
`TextWindowDrawClose` + `TextWindowFree`.

### 2. Message timer as a real stat

Messages use a real `E_MESSAGE_TIMER` stat at `(0, 0)` with cycle 1, matching
`DisplayMessage` (`SRC/GAME.PAS:1151-1160`). This keeps `Board.Info.Message` and
the timer in the existing `.SAV`/board layout instead of inventing save fields.

- `EngineState::display_message(ticks, message)` removes/replaces the timer,
  sets `P2 := ticks div (TickTimeDuration + 1)`, and writes
  `Board.Info.Message`.
- The port stores `TickTimeDuration` (default 8 hundredths for the reference
  default `TickSpeed = 4`) in engine state. Speed mapping itself is deferred to
  Milestone 32, so the value stays at the reference default for now.
- `Engine::tick_with_board_time` ticks the timer before the stat loop because
  `(0, 0)` is outside the 60x25 grid and `tick_stat` cannot resolve a tile
  there. The timer draws `9 + (P2 mod 7)`, decrements `P2`, and on expiry retires
  the stat and clears `Board.Info.Message` (`SRC/ELEMENTS.PAS:62-78`).
- Every `DisplayMessage` call site routes through `display_message` with the
  reference tick count (200 for items/terrain/hints/OOP lines, 100 for
  `Ouch!`/water/invisible walls, 150 for fake walls, 32000 for game over). The
  existing `messages` vector is kept as a notification log for tests and
  callers.
- The game-over message is shown only when no timer exists
  (`SRC/ELEMENTS.PAS:1315-1348`); the TUI renders the engine message instead of
  a real-time local expiry.

### 3. Game over is health-only

`#ENDGAME` sets health to zero and nothing else (`SRC/OOP.PAS:695`).
`Engine::is_game_over` is `health <= 0`; the public `EngineState::ended` field is
removed. A later `#GIVE HEALTH` can revive the game, matching the reference.

### 4. Duplicator copies the live template

`duplicate_stat` copies the live `Object` program, labels, name, cycle, and step
from the runtime source rather than the serialized `Stat`, but resets `DataPos`
to 0 as `AddStat` does (`SRC/ELEMENTS.PAS:963-999`, `SRC/GAME.PAS:908`). The
effective cap is `MAX_STAT`: the duplicator's outer `MAX_STAT + 24` guard is
followed by `AddStat`'s `StatCount < MAX_STAT` check (`SRC/ELEMENTS.PAS:983`,
`SRC/GAME.PAS:900`). The copied tile color is composed from the target's
`PlaceableOnTop` like `AddStat` (`SRC/GAME.PAS:916-919`). Runtime program bytes
are synced back to the new stat on save/board change as usual.

The 2026-11-09 M35 review corrected two errors in the original M31 text: the
copy does not keep the source `DataPos`, and the effective cap is `MAX_STAT`,
not `MAX_STAT + 24`. See DIV-135/DIV-140.

### 5. Speed mapping (deferred)

The reference uses `TickTimeDuration := TickSpeed * 2` hundredths
(`SRC/GAME.PAS:1511`); the port currently uses `11 ms * (speed + 1)`. Changing
the slider mapping is a Milestone 32 follow-up and is not part of M31. The
message timer uses the reference default duration until then.

### 6. Empty tile word is a board edge

`element_id("")` returns `E_BOARD_EDGE` (1). The reference default element name
is empty and `ElementDefs[1]` is never assigned a name, so `OopParseTile` selects
it (`SRC/OOP.PAS:350-375`, `SRC/ELEMENTS.PAS:1538`). Unknown non-empty words
still fail with `BadObjectKind`.

## Consequences

- Public API: `OopHost::show_text` takes a `StatId`; `EngineState::ended` is
  removed and `EngineState::texts` is replaced by `text_window`. `texts()` is
  removed in favour of `text_window()`.
- `.SAV` files keep the message timer stat and `Board.Info.Message`; a saved
  game with an active timer resumes it with its remaining `P2`.
- The port's stable-index stat handling can leave a dead message-timer slot; it
  is compacted on save/board close like other removed stats.
- Text windows remain modal and freeze ticks/audio, as before.
- Milestone 32 owns passage pause, Shift+arrow shooting, the title `|` debug
  prompt, speed mapping, and player clones.

## Acceptance

Accepted by the human on 2026-11-08. Three divergences are accepted and tracked
in `docs/divergences.md`:

- `TickTimeDuration` stays at the reference default 8 until M32's speed mapping
  (DIV-016).
- A dead/reused message-timer slot compacts on save/board close rather than
  shifting immediately (DIV-017).
- `!-file` lookup resolves beside the world (DIV-018).

The fourth flagged item, text-window file loads, was verified equivalent to the
reference's free-and-reopen of the same state (DIV-019); see the registry's
Verified equivalent section. The official sweep reports `texts=0`, so text-window
behavior is covered by synthetic tests rather than official-world play (VG-002).

## Amendment — 2026-12-01 (Phase 8 P8.5, T1/T2)

The decision's title default was imprecise. `OopExecute` receives the caller's
name (`'Interaction'` for objects, `'Scroll'` for scrolls) and replaces it with
the `@` line when one exists; a bare `@` therefore becomes the empty string,
which then becomes the literal `Interaction` (`SRC/OOP.PAS:831-841`,
`SRC/ELEMENTS.PAS:1035`, `938`). Only a program with no `@` line keeps the
caller's default. The one-line message path also goes through
`TextWindowAppend`'s `TTextWindowLine` (`string[50]`), so it is cut to 50
characters before `DisplayMessage` (`SRC/TXTWIND.PAS:35`, `SRC/OOP.PAS:820-851`).
