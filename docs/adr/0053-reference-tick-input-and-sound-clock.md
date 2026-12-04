# 0053 — Reference game tick, input cadence, and independent sound clock

- Status: Accepted
- Date: 2026-11-16
- Owners: zzt-port contributors

## Context

The port had four timing divergences that were audible and visible in play:

- **Game tick cadence.** `TitleMenu::tick_rate` mapped `TickSpeed` to
  `20 ms * speed` (`src/tui/menu.rs`), so the default speed 4 was 80 ms. The
  reference sets `TickTimeDuration := TickSpeed * 2` hundredths
  (`SRC/GAME.PAS:1511`) and compares it with DOS hundredths in
  `SoundHasTimeElapsed` (`SRC/SOUNDS.PAS:156-182`). DOS hundredths advance
  5/6 per 18.2065 Hz PIT tick, so the effective cycle is quantized: speed 0 is
  uncapped, speeds 1-2 are one PIT tick (~54.9 ms), 3-5 are two ticks
  (~109.9 ms), and 6-8 are three ticks (~164.8 ms). Default speed 4 is
  ~110 ms (9.1 Hz), not 80 ms. The Wiki of ZZT Tick table independently
  documents 9.1 Hz at default and that sound tempo is not affected by game
  speed.
- **Input cadence.** `run_loop` applied every key event immediately, and
  `apply_play_key` called `Engine::move_player` per event. The reference calls
  `InputUpdate` only at the cycle boundary (`SRC/GAME.PAS:1580-1590`), drains
  the BIOS buffer, consumes one key, and then lets `ElementPlayerTick` apply
  the movement/shoot/torch/pause/help/save/`?` actions
  (`SRC/ELEMENTS.PAS:1387-1457`). With OS key repeat the port could move
  roughly three times faster than the reference.
- **Sound scheduling.** `SoundPlayback` advanced one duration unit per engine
  tick, and `run_loop` only advanced it inside the play tick block. The
  reference `SoundTimerHandler` is a PIT ISR (`SRC/SOUNDS.PAS:184-216`), one
  duration unit per 54.925 ms tick, independent of game speed and of blocking
  text windows/prompts. Music was therefore slow (80 ms/unit at default, up to
  160 ms/unit at speed 8), and `ElementScrollTouch`'s melody
  (`SRC/ELEMENTS.PAS:1033`) did not start until the text window closed.
- **Movement blip.** ADR 0038 removed the direct movement click because it
  read `Sound(110)` as a `SoundFreqTable` tone byte. `Sound` is the Turbo Pascal
  Crt speaker procedure (a 110 Hz frequency); `Sound(110)`/`NoSound`
  (`SRC/ELEMENTS.PAS:1393-1403`) is the faint click heard on every movement
  attempt.

The public `sound::SoundPlayback` scheduler was also tied to the game tick, so
fixing sound required replacing it.

## Decisions

### 1. Game tick cadence follows `TickTimeDuration` and PIT quantization

Add `src/timing.rs`:

- `PIT_TICK` = 54.92549 ms (`65536 / 1193182` seconds).
- `pit_ticks_for_hundredths(d)` simulates the DOS 5/6-hundredth accumulation
  after a boundary (`5, 11, 16, 22, ...`) and returns the first tick count that
  reaches `d`.
- `tick_period(TickTimeDuration)` returns `None` for `0` (uncapped) and
  `PIT_TICK * ticks` otherwise.

The play loop uses `tick_period(engine.state().tick_time_duration)` for its
cycle and poll timeout. `TickTimeDuration` is set from the speed slider
(`set_tick_speed`, `TickSpeed * 2` hundredths) and becomes `0` in the
`ElementPlayerTick` health-zero branch (`SRC/ELEMENTS.PAS:1348`), so game over
runs uncapped like the reference. The title/monitor tick cadence was left on the
existing `TitleMenu::tick_rate` for a later pass (ADR 0054); title sound cues
already used the new sound clock.

### 2. Input is collected once per play cycle

`src/tui/input.rs` gains `InputBuffer`, which mirrors `InputKeyBuffer` and
`InputUpdate` (`SRC/INPUT.PAS:203-237`):

- it accumulates pending key events up to the BIOS-sized limit (15 scan
  codes);
- one update consumes the first key and keeps `Copy(buffer, Length - 1, 1)`,
  i.e. the second-to-last original entry (or a duplicate of the first when
  exactly two keys are pending), dropping the rest;
- the play loop buffers keys while `Mode::Playing` and consumes one at each
  cycle boundary, then ticks the cycle;
- paused/modal play and text-window input consume keys immediately, matching
  the reference's `InputUpdate` polling in those loops;
- a key carried into an open text window is consumed as window input rather
  than reaching the board after the window closes.

`P` pauses inside `ElementPlayerTick` after its color/glyph block
(`SRC/ELEMENTS.PAS:1322-1338`, `1437-1440`) and the same stat-0 tick still runs
the end-of-tick torch/energizer/time blocks (`1459-1493`); the paused branch only
takes effect on the next `GamePlayLoop` iteration (`SRC/GAME.PAS:1519-1578`).
The port keeps that cycle (see the 2026-11-17 amendment below).
Save/help/debug/end-game prompts stop the port's tick (the pre-existing
cycle-resume divergence for those modals is unchanged).

### 3. Sound runs on the independent PIT clock

Replace `SoundPlayback` with two pieces:

- `sound::SoundQueue` implements the reference `SoundQueue` rules
  (`SRC/SOUNDS.PAS:60-79`): replace an idle buffer, append priority `-1`
  patterns while playing when the remaining buffer plus the new pattern is at
  most 127 pairs, replace for an equal/higher non-negative priority, and drop
  while `SoundBlockQueueing` is set. It reads the output's
  `SoundIsPlaying`/position, like the reference foreground reads the ISR
  globals.
- `sound::Sequencer` is the `SoundTimerHandler`: one `tick` is one PIT tick,
  the first step starts on the tick after a replace, and a duration `d` step
  sounds for `d` ticks.

In `audio.rs`, the `cpal` callback owns the `Sequencer`. The main thread pushes
whole replace/append batches through a lock-free SPSC command ring; publishing
the write cursor only after the batch is complete prevents the callback from
observing a replace before its steps. The callback advances the sequencer on
sample-accurate PIT boundaries (a fixed-point accumulator scaled by 1,193,182),
generates the square wave/drum sequence, and publishes `SoundIsPlaying` and the
played position. `AudioState` also keeps the direct-step path for the editor's
`PauseOnError` pattern and the movement blip.

Audio is no longer frozen for pause, modal prompts, text windows, or the
title/monitor screen; only the port-only too-small overlay pauses output. The
monitor path opens the device lazily when a title cue is queued
(`drain_monitor_cues`). `SoundEnabled` is applied globally through
`AudioSink::set_enabled`, so monitor cues are silenced by `B` as well as play
cues. If no device is available, `PlayAudio` runs the same `Sequencer` in the
TUI loop at the same 54.925 ms unit and caps poll timeouts at the next unit, so
`#PLAY` tempo is preserved with terminal-bell cues; a paused bell fallback
resets its anchor instead of fast-forwarding through the program.

### 4. The movement blip is a direct 110 Hz pulse

`AudioSink::play_blip` sets a raw 110 Hz frequency for one millisecond (the
direct path, not a tone byte). `handle_play_key` plays it after draining the
touch/effect sounds when:

- the action was a move and the mode was `Playing`;
- health is positive;
- the touch did not clear the input delta (scroll, passage, transporter,
  board edge);
- `SoundEnabled` is true; and
- `SoundIsPlaying` is false.

It fires for walkable and blocked moves, like the reference. The paused branch
does not click. There is no terminal-bell fallback for the click; a BEL would be
much louder than the reference.

### 5. The title debug-prompt cue is kept

`GameDebugPrompt` queues its completion cue after the command
(`SRC/GAME.PAS:1405`). The title debug path now clears the old monitor cue
before applying the command and keeps the new cue, so the monitor tick drains
and plays it. This closes DIV-095.

## Consequences

- The default play cycle is ~110 ms; message timers at speed 4 last ~2.42 s
  (`P2 = 22` ticks), torch/energizer countdowns, board-time warnings, and OOP
  cycles follow the reference cadence. Speeds 1-3 are slower than before;
  speed 8 is nearly unchanged (~165 ms).
- Player movement, shooting, torch, save/help/pause/`?` keys take effect at a
  cycle boundary, so input latency can reach ~110 ms at default. The paused
  branch and modal/text-window input remain immediate.
- `#PLAY` music and element cues run at 54.925 ms per duration unit at every
  game speed and continue through pause, modals, and text windows. The Town
  scroll melody starts during the text-window open animation, matching DOS.
- Game over runs uncapped (`TickTimeDuration = 0`) and may redraw at the loop's
  rate; this matches the reference and is a deliberate CPU/terminal cost.
- `sound::SoundPlayback` is removed (public API change); callers use
  `SoundQueue` with a `SoundQueueOutput` implementation. `PitchPlayer` gains
  `replace`/`append`/`clear_program`/`is_playing`/`position_for` and
  `play_blip`; `AudioSink` extends `SoundQueueOutput`.
- The drum sequence no longer depends on the game tick; the old speed-0
  truncation (DIV-031) is gone.
- The editor's `PauseOnError` used the direct 55 ms path at the time of this
  pass; the P3.3 amendment to ADR 0027 moved it to `SoundQueue` with
  `Delay(2000)` (DIV-034).
- The title/monitor tick rate and the paused `Pausing...` blink were left on the
  old mappings in this pass (`20 ms * speed` and 250 ms); ADR 0054 replaced both
  with the one foreground `TickTimeCounter` (DIV-117 closed).
- The PIT 5/6-hundredth mapping assumes the steady-state `GetTime` phase
  (5 then 6 after a boundary). The reference's startup `TimerTicks * 6` path is
  not modeled; a phase-dependent one-tick result for `d = 6` is possible in DOS,
  but the measured effective table uses two ticks. `TimerTicks` is a 16-bit
  `word` (`SRC/SOUNDS.PAS:48`) and that path's `Word` difference (`171-173`)
  wraps at 16 bits, not at one minute (T9-5; the `advance_board_time` comment
  now says so).
- Speed 0 and the game-over loop use `TickTimeDuration = 0`; `tick_period`
  returns `None`, so the port runs one cycle plus a terminal draw per loop
  iteration and the rate depends on host/terminal throughput (T9-6, DIV-220).
  This matches the reference's uncapped `SoundHasTimeElapsed` but not its
  CPU-bound DOS timing.

## Amendment (2026-11-16)

The reference `SoundTimerHandler` stores the duration counter in a `byte`
(`SRC/SOUNDS.PAS:196-212`). A parsed duration of `0` (for example `t3`/`s3`, or
a duration that truncates to 0) therefore wraps to `255` on the next decrement,
so the step lasts **256** PIT ticks, not one. `sound::effective_duration` now
models that wrap in the sequencer and the direct-step sample count; the
"duration `d` sounds for `d` ticks" wording above applies to `d >= 1`. Found by
the Wiki `Play` page and the corpus scan (`CODERED3.ZZT` board 17 stat 5); see
DIV-170.

## Supersedes

- ADR 0025's tick-driven scheduler consequence.
- ADR 0027's "one bell" movement blip and tick-driven audio.
- ADR 0028's tick-driven playback consequence.
- ADR 0035's 80 ms default-speed consequence.
- ADR 0038's decision 1 (silent movement blip).
- ADR 0052's menu-tick-rate audio consequence.

## Alternatives considered

- Keep the main-thread sound clock and pump it from every loop iteration —
  rejected as the primary path because a blocking UI or a long tick can delay
  notes; the `cpal` callback is the faithful ISR. The bell fallback still uses a
  main-thread clock because there is no callback to own.
- Keep `SoundPlayback` and add a separate callback sequencer — rejected; two
  schedulers would drift and the queue rules need the callback's live position.
- Rate-limit movement without the input buffer — rejected; it does not reproduce
  `InputUpdate`'s one-key-per-cycle buffer semantics or the carried-key quirk.
- Keep the 80 ms default to preserve input responsiveness — rejected; the
  reference is 110 ms and the user requested faithful behavior.
- Add a CPU floor for the game-over uncapped loop — rejected for this pass; the
  user requested the reference behavior.
- Fall back to BEL for the movement click — rejected; it is far louder than the
  reference's faint speaker click.

## Tests

- `timing::tests::tick_period_quantizes_to_pit_ticks`,
  `default_speed_is_two_pit_ticks`,
  `hundredths_above_the_slider_range_continue_the_5_6_sequence`,
  `tick_counter_keeps_the_pit_grid_in_dos`, and
  `tick_counter_does_not_accumulate_wake_latency`.
- `tui::input::tests::input_buffer_consumes_one_key_per_update`,
  `input_buffer_caps_at_the_bios_size`, and
  `input_buffer_holds_fifteen_keys_in_dos`.
- `sound::tests::queue_*` and `sequencer_*`.
- `audio::tests::callback_sequencer_advances_one_step_per_pit_tick` and
  `direct_blip_uses_110_hz`.
- `src/tui/tests.rs::movement_blip_*`,
  `bell_fallback_advances_on_the_pit_clock`,
  `bell_paused_resumes_at_the_next_pit_unit`,
  `bell_fallback_respects_sound_enabled`,
  `monitor_cues_reach_the_audio_output`,
  `monitor_cues_respect_the_global_sound_toggle`,
  `failed_program_replace_falls_back_to_the_bell_with_the_request`,
  `cycle_blocks_tick_for_paused_and_modal_states`,
  `ticks_freeze_for_paused_modal_and_text_windows`, and the title debug-prompt
  cue assertion.
- `sound::tests::queue_replaces_with_the_reference_buffer_cap`,
  `audio::tests::command_ring_rejects_a_full_batch`,
  `audio::tests::replace_command_masks_the_generation`,
  `audio::tests::callback_sequencer_honors_pause_failure_and_enabled`, and
  `audio::tests::callback_sequencer_renders_a_drum_program`.
- `tests/sound.rs` integration coverage of the queue and PIT sequencer.

## Amendment — 2026-11-17 (pre-approved under the DIV parity plan)

The original text recorded DIV-169: the split stat-0 model skipped the stat-0
top work for the cycle that pressed `P`. The reference does not skip that cycle.
`ElementPlayerTick` handles `P` after the color/glyph block
(`SRC/ELEMENTS.PAS:1322-1338`, `1437-1440`) and then runs the end-of-tick
torch/energizer/time blocks (`1459-1493`); `GamePaused` is only tested at the
top of the next `GamePlayLoop` iteration (`SRC/GAME.PAS:1519-1578`).

The TUI now gates the cycle on the mode before the key
(`cycle_blocks_tick_after_key`): a `P` pressed while playing still ticks stat 0,
while keys consumed in the paused branch remain outside the play cycle. DIV-169
is `CLOSED`, pinned by
`tui::tests::pause_key_cycle_still_runs_the_stat_zero_top_work`. No other
timing behavior changes.

## Amendment — T9-2 PIT-grid tick anchor (2026-11-30)

`SoundHasTimeElapsed` stores `hSecsTotal` from `TimerTicks * 6` or `GetTime`
(`SRC/SOUNDS.PAS:168-178`); both only change on PIT interrupts, so a check that
wakes a little late still stores the grid boundary. The port's `fire` set the
anchor to the actual wake-up instant, so the overshoot accumulated and the play
cycle, monitor tick, and pause blink ran progressively late (about 0.5-2% on
Unix and more on Windows' default timer quantum).

`TickTimeCounter` now keeps an epoch and snaps `fire`/`reset` to the last PIT
boundary at or before the wake-up. The period and no-catch-up behavior are
unchanged: a late fire still starts the next period from the grid boundary, not
from the late wake-up. The counter remains injectable (`new`/`stale` take the
clock) and is still passed across the editor handoff, so all consumers share the
same phase. This is a timing-only change; input cadence and sound scheduling are
unchanged. Pinned by `timing::tests::tick_counter_keeps_the_pit_grid_in_dos` and
`timing::tests::tick_counter_does_not_accumulate_wake_latency`.

## Amendment — I9-1 Shift+movement list windows (2026-11-30)

The text-window input path follows the same `InputUpdate` rule as the play
cycle: `InputUpdate` sets `InputShiftPressed` only for a movement key with a
delta (`SRC/INPUT.PAS:239-242`), and `TextWindowSelect` applies `InputDeltaY`
before it tests Shift (`SRC/TXTWIND.PAS:288-290`, `362`). The port's
`is_text_window_shift_move` therefore moves then closes on Shift+Up/Down and
keeps Shift+PageUp/PageDown and Shift+letters in their non-closing paths. This
is an input-semantics change only; the tick cadence and sound clock are
unchanged. See ADR 0052's I9-1 amendment for the per-surface behavior and
tests.
