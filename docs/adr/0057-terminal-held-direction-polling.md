# 0057 - Terminal held-direction polling

## Status

Accepted 2026-11-18 under the DIV parity plan's 2026-11-17 pre-approval.
Implements P5.2 (DIV-099); amended 2026-11-30 for I9-2/I9-3 modifier-aware key
bytes and live Shift sampling. The row stays `PLATFORM`: the port approximates
the reference's per-iteration keyboard polling with the terminal capability each
platform exposes, but it cannot reproduce the DOS BIOS typematic delay/rate.

## Context

`InputUpdate` drains the BIOS keyboard buffer on every `GamePlayLoop`
iteration (`SRC/INPUT.PAS:193-235`). The paused branch calls it each loop
iteration, before the touch/move/unpause block (`SRC/GAME.PAS:1534`,
`1544-1567`), and the live branch calls it once per stat cycle
(`SRC/GAME.PAS:1589`). In DOS the keyboard ISR refills that buffer at the
typematic rate while a key is held, so a held direction is seen on the next
iteration without a new physical press.

The port already models the same-tick move and unpause, but it only reacts to
terminal key events. Terminals that do not autorepeat (or that apply a host
repeat delay) leave a held direction unread until the next press. DIV-099 was
accepted as `PLATFORM` on 2026-11-09 because there was no portable key-state
polling (ADR 0038).

## Decision

- Add `tui::held_keys` with a `HeldKeyPolling` capability enum and a `HeldKeys`
  tracker:
  - **Windows:** poll `GetAsyncKeyState` for the arrow and keypad
    `8`/`4`/`6`/`2` virtual-key codes (`SRC/INPUT.PAS:217-234`) and the live
    Shift state (`VK_SHIFT`; `SRC/INPUT.PAS:239-242`). Direct
    `user32`/`kernel32` bindings; no new crate. The poll is gated on terminal
    focus (`GetConsoleWindow`/`GetForegroundWindow`, or the Windows Terminal
    host class `CASCADIA_HOSTING_WINDOW_CLASS`) so a held key in a non-terminal
    window cannot move the player.
  - **Unix:** probe `crossterm::terminal::supports_keyboard_enhancement()` once
    per session. When the terminal supports the kitty protocol, push
    `KeyboardEnhancementFlags::REPORT_EVENT_TYPES` for the session, track
    press/repeat/release events, and take the Shift bit reported with the
    movement event (refreshed on each repeat). Focus reporting is enabled
    best-effort; `TerminalGuard` pops only the flags this session successfully
    pushed, before the editor handoff and the terminal restore, including on
    panic.
  - **Fallback:** `HeldKeyPolling::KeyRepeat` keeps the existing behavior
    (terminal autorepeat events only). A failed kitty push also falls back to
    it.
- The loop applies a synthetic `KeyEventKind::Repeat` movement event at the
  point the reference consumes a key, never by leaving it in `InputBuffer`:
  - the live cycle consumes a buffered real key first and otherwise uses the
    held direction;
  - the paused branch applies the held direction directly after a poll that
    found no real key, when no text window/modal owns the screen.
  A per-iteration "key consumed" flag suppresses the repeat after any real key
  or earlier synthetic, so the paused branch and the same iteration's cycle
  cannot move twice; a terminal that already autorepeats does not double-move.
- The synthetic event carries Shift, so a held Shift+direction keeps shooting
  (`SRC/INPUT.PAS:239-242`, `SRC/ELEMENTS.PAS:1351-1355`) instead of turning
  into a walk. Windows uses the live shift state; kitty terminals use the
  modifier reported with the movement event (picked up on the next repeat where
  the terminal sends one). Other modifiers do not affect the movement mapping.
- The buffered key's Shift bit is sampled at consumption, not at press time:
  `InputBuffer::set_shift` carries the live sample into `InputUpdate`, so a
  Shift+arrow tap that ends before the cycle boundary walks instead of shooting
  (I9-3, 2026-11-30). Ctrl/Alt+letter is not the letter command: `InputUpdate`
  maps only the key byte, so `Ctrl+S` is `#19` and Alt+letter is an extended key
  (I9-2, 2026-11-30).
- A focus loss clears the tracker where the terminal reports focus changes, so a
  lost release cannot leave a direction stuck. A terminal that ignores focus
  reporting, or another Windows Terminal window/tab, remains a best-effort gap
  recorded on the DIV-099 row.
- `ZZT_HELD_KEY_POLLING=off` (also `keyrepeat`, `key-repeat`, `0`, `false`,
  `no`, `none`) disables the capability probe and the Win32 key-state poll,
  falling back to terminal autorepeat. This is a terminal/debug override, not a
  DOS-faithful mode; use it to skip the kitty probe on terminals that do not
  answer the query.
- No `.ZZT`/`.SAV`/`.HI` layout, CLI, or configuration change; no new
  dependency; no second mode.

## Documentation notes (2026-11-30, P5.8; amended 2026-12-03)

- I9-4 (amended 2026-12-03): synthetic held-direction repeats now enforce a
  typematic gate (`TYPEMATIC_INITIAL_DELAY = 250 ms` after a fresh press and
  `TYPEMATIC_REPEAT_INTERVAL = 55 ms` between synthetic repeats, refreshed on
  any real movement key consumption). This prevents short taps from
  double-stepping at speeds 1-2 and stops `TickTimeDuration == 0` (speed `0` /
  `F` and post-death `?` `+health` revival, `SRC/ELEMENTS.PAS:1348`) from
  synthesizing movement at uncapped loop speed. Exact hardware BIOS typematic
  settings remain a `PLATFORM` approximation under DIV-099.
- I9-7: closed 2026-12-02 (DIV-218). `run_paused_cycle_boundary` now fires the
  reference paused-start cycle-boundary `InputUpdate` once when
  `CurrentStatTicked > Board.StatCount` and `TickTimeDuration` elapses
  (`SRC/GAME.PAS:1580-1590`), resetting `TickTimeCounter` and consuming one
  carried key.

## Consequences

- Where the capability exists, a held direction moves/unpauses without waiting
  for the host repeat delay. The portable fallback is unchanged, so DIV-099
  stays `PLATFORM`.
- Windows key state cannot order simultaneous holds; the port checks vertical
  keys before horizontal ones. The DOS typematic delay and rate also differ.
  Both limits are recorded on the DIV-099 row.
- The kitty probe can add up to about two seconds at startup on a terminal that
  answers neither the keyboard-enhancement query nor the primary device
  attributes query; terminals that answer either return promptly. Set
  `ZZT_HELD_KEY_POLLING=off` to skip the probe and use terminal autorepeat.
- The synthetic repeat uses the same `handle_play_key` path as a physical press,
  including Shift shooting, so paused unpause, movement blips, and modal routing
  stay in one code path, and at most one key is consumed per iteration.
- Movement timing is visible; rendering, palette, and committed trace hashes are
  unchanged.

## Alternatives considered

- **Push `REPORT_EVENT_TYPES` unconditionally.** Rejected: a terminal that
  ignores the protocol never sends releases, so a pressed direction would stay
  "held" and move the player forever.
- **Rely on crossterm's Windows release events.** Rejected: crossterm reports
  key-up from console records, but Windows Terminal's VT input does not forward
  key-up, so held state would stick there.
- **Add a global DOS-faithful input mode.** Rejected by the plan's single
  faithful default and no-branch policy; this is a capability improvement, not a
  mode.
