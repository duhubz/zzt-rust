# DIV-099 held-direction polling

Platform best-effort implementation for P5.2 (Track C). ADR 0057 records the
decision; DIV-099 stays `PLATFORM` because the DOS BIOS typematic behavior
cannot be reproduced exactly.

## Reference behavior

`InputUpdate` drains the BIOS keyboard buffer on every `GamePlayLoop` iteration
(`SRC/INPUT.PAS:193-235`). The paused branch polls it every iteration before
the touch/move/unpause block (`SRC/GAME.PAS:1534`, `1544-1567`); the live branch
polls it once per stat cycle (`SRC/GAME.PAS:1589`). While a key is held, the DOS
keyboard ISR keeps refilling the buffer at the typematic rate, so the held
direction is seen without a new physical press. Movement keys are the arrows and
keypad `8`/`4`/`6`/`2` (`SRC/INPUT.PAS:217-234`).

## Capability matrix

| Environment | Capability | How |
| --- | --- | --- |
| Windows (conhost or Windows Terminal) | Win32 console key state | `GetAsyncKeyState` for the movement VK codes and live Shift, gated on terminal focus |
| Unix terminal with kitty keyboard protocol | Press/repeat/release events | `supports_keyboard_enhancement()` probe, then `REPORT_EVENT_TYPES` and best-effort focus reporting for the session |
| Anything else | Portable fallback | Terminal autorepeat events only (previous behavior) |

The probe and selection live in `src/tui/held_keys.rs`
(`detect_polling`/`select_polling`). Win32 console state wins when available
because Windows Terminal does not forward key-up events, so release tracking
cannot be trusted there.

## Loop integration

At each `GamePlayLoop` iteration the port notes every event (keys, releases, and
focus loss) in `HeldKeys`. The synthetic repeat is applied at the point the
reference consumes a key, never left in `InputBuffer`:

- the live cycle consumes a buffered real key first and otherwise uses the held
  direction (`cycle_key`);
- the paused branch applies the held direction directly after a poll that found
  no real key, when no text window or other modal owns the screen
  (`held_repeat_allowed`).

A per-iteration `key_consumed` flag suppresses the repeat after any real key or
earlier synthetic, so the paused branch and the same iteration's cycle cannot
move twice. A buffered real key therefore always wins, and a terminal that
already autorepeats does not double-move.

The synthetic event carries Shift, so a held Shift+direction keeps shooting
instead of walking (`SRC/INPUT.PAS:239-242`, `SRC/ELEMENTS.PAS:1351-1355`).
Windows polls Shift live; kitty terminals take the modifier reported with the
movement event, refreshed on each repeat where the terminal sends one.

Where the terminal reports focus changes, a focus loss clears the tracker so a
lost release cannot leave a direction stuck. The kitty flags and focus reporting
are popped by `TerminalGuard` (only the flags this session successfully pushed)
before the editor handoff and the terminal restore, including on panic; a failed
kitty push falls back to terminal autorepeat. Text windows, the too-small
overlay, and the title/monitor screen keep their existing input paths.

## Limits

- DOS typematic delay (~500 ms by default) and rate (~30 chars/s) are BIOS
  settings; the port consumes at most one synthetic repeat per iteration.
- Win32 key state cannot order simultaneous holds; the port checks vertical
  keys before horizontal ones.
- Win32 polling is focus-gated to avoid moving the player when a direction key
  is held in a non-terminal window. The gate cannot distinguish another Windows
  Terminal window or tab from this session's terminal, so that case still
  qualifies (best effort). A terminal that is neither the console window nor the
  Windows Terminal host is not polled (fallback applies).
- Kitty terminals report Shift with movement events, not as a live state; a
  Shift change while a direction is held is picked up on the next repeat event
  where the terminal sends one. A terminal that ignores focus reporting can
  still leave a direction stuck after a lost release.
- The kitty probe can add up to about two seconds at startup on a terminal that
  answers neither capability query.
- Movement timing is visible; rendering, palette, and committed trace hashes are
  unchanged.

## Tests

- `tui::held_keys::tests::event_types_track_the_newest_held_direction`
- `tui::held_keys::tests::held_shift_is_carried_on_the_synthetic_repeat`
- `tui::held_keys::tests::clear_drops_the_held_direction`
- `tui::held_keys::tests::synthetic_repeat_carries_the_repeat_kind`
- `tui::held_keys::tests::non_movement_keys_are_not_tracked`
- `tui::held_keys::tests::portable_fallback_never_synthesizes`
- `tui::held_keys::tests::polling_selection_prefers_console_state_then_event_types`
- `tui::held_keys::tests::console_state_maps_the_reference_arrow_and_keypad_vk_codes`
- `tui::held_keys::tests::console_state_maps_the_live_shift_modifier`
- `tui::held_keys::tests::terminal_host_class_comparison_matches_utf16_names`
- Windows-gated
  `tui::held_keys::tests::windows_selects_console_key_state_without_a_terminal_probe`
- `tui::tests::held_direction_repeat_unpauses_the_paused_branch`
- `tui::tests::held_shift_repeat_shoots_instead_of_walking`
- `tui::tests::held_repeat_is_only_used_for_an_idle_paused_iteration`
- `tui::tests::cycle_key_prefers_a_buffered_key_and_skips_a_repeat_after_a_consumed_key`
- `tui::tests::terminal_events_update_held_state_and_filter_releases`

The `TerminalGuard` push/pop sequence needs a real terminal; its pure decisions
(selection, per-flag tracking) are covered by the capability tests above and the
guard is exercised by the manual terminal check.
