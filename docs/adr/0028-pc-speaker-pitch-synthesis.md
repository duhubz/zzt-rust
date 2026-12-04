# 0028 — Portable PC-speaker pitch synthesis with `cpal`

- Status: accepted (amended 2026-11-18 under the DIV parity plan pre-approval; amended 2026-12-02 in Round 10–14 Phase 0)
- Date: 2026-11-06
- Owners: zzt-port contributors

## Context
ADR 0025 deliberately used the terminal bell as the portable sound substitute
because a terminal cannot reproduce pitch and adding a platform audio API would
be a core dependency. Milestones 22–24 then implemented reference `SoundParse`,
the priority-aware `SoundQueue`, and the tick-driven scheduler, so the remaining
gap is the output: every non-rest step becomes one BEL with no pitch, volume, or
waveform, and terminals with the bell disabled are silent.

The human selected actual PC-speaker pitch synthesis as the next milestone. The
reference frequency table (`SRC/SOUNDS.PAS:88-103`) and drum tables
(`SRC/SOUNDS.PAS:105-131`) make the pitch mapping deterministic and small; the
only new requirement is a cross-platform audio output path.

## Decision
- Add `cpal` as a core dependency. `cpal` is the lowest-level cross-platform
  audio I/O crate and lets the port own the square-wave generator instead of
  pulling in a decoder/mixer stack.
- Add `src/audio.rs` with `PitchPlayer`:
  - `PitchPlayer::new()` opens the default output device and returns a typed
    `AudioError` on failure.
  - The output callback performs atomic loads/stores and a compare-exchange for
    frequency, remaining samples, paused state, and drum mode; it generates a
    low-amplitude square wave and never allocates, locks, or logs. On targets
    without native 64-bit atomics, the 64-bit atomics may use a lock internally;
    the port targets 64-bit desktop platforms.
  - Prefer `F32` output. If the default config is not `F32`, prefer an `F32`
    config at the default sample rate/channel count, then any available `F32`
    config; if none is available, fall back to the terminal bell rather than
    adding format-specific conversion code.
  - `note_frequency(tone)` mirrors the reference `SoundInitFreqTable`
    (`SRC/SOUNDS.PAS:88-103`): `0` is a rest; `1..=239` uses
    `octave = tone >> 4` and `semitone = tone & 0x0F`, but only when the octave
    is 1..=15 and the semitone is 0..=11; other entries are zero/silent. The
    table is built iteratively with `ln2 = Ln(2)`,
    `noteStep = Exp(ln2 / 12)`, and `noteBase = Exp(octave * ln2) * 32`, then
    multiplied by `noteStep` per semitone and truncated. Values truncate to
    `u16` like the reference `word` assignment; octaves 12-15 wrap to 65535.
    ADR 0038 replaced the earlier closed-form approximation with this
    recurrence, which matches the reference's `C3 = 255`, `C4 = 511`, and
    `C6 = 2047` boundary values.
  - `drum_sequence(tone)` returns the reference-derived sequence for
    `240..=249`; other bytes are silent.
  - `play_step(step, tick_ms) -> Result<(), AudioError>` converts a note to
    `duration * tick_ms * sample_rate / 1000` samples. A drum step starts the
    reference sequence (Len entries at 1 ms each), then silences for
    `duration * tick_ms`; a following step can replace the 14 ms sequence
    before it finishes at the fastest 11 ms tick (speed 0); at the default
    speed 4 (55 ms) the sequence completes.
  - `is_failed() -> bool` reports a cpal stream error or a failed `play_step`;
    the TUI switches permanently to the terminal bell when it is set.
  - `set_paused(bool)` freezes output and preserves the remaining samples;
    `clear()` silences and drops the current step.
  - A null/test backend keeps unit and integration tests hardware-free.
- Port the reference drum tables, including the random entries. Drums 0/1/2/3/6/7
  use the closed reference formulas. Drums 4, 5, 8, and 9 use the reference
  `Random` calls (`SRC/SOUNDS.PAS:118`, `121`, `128`, `130`) in that order.
  `SoundInitDrumTable` runs in the `SOUNDS` unit initialization section
  (`SRC/SOUNDS.PAS:341-343`), before the main program's `Randomize`
  (`SRC/ZZT.PAS:146`), so the tables are always generated from the
  process-initial `RandSeed = 0`; the port builds them at compile time with the
  TP7 LCG (`RandSeed := RandSeed * 134775813 + 1`, result
  `(RandSeed * Range) >> 32`). This is deterministic and does not consume the
  play RNG. Start each drum sequence at the reference's 1 ms per-entry step,
  then silence for the step duration; a following step may truncate the
  sequence.
- Keep the existing `SoundPlayback` queue/priority model and engine-tick
  scheduler. The TUI calls `PitchPlayer::play_step` when `SoundPlayback::tick`
  returns a step, freezes the player with the engine, clears it on `B`/leaving
  play, and lets the death cue finish before game-over blocking.
- If `cpal` initialization fails, fall back to the existing terminal bell for
  non-rest steps and keep the game playable. A failed `play_step` or a cpal
  stream error (observed through `is_failed`) switches to the fallback for the
  rest of the session.
- The editor's `PauseOnError` uses the same player for `s004x114x9`; it queues
  the pattern through `SoundQueue` and blocks for the reference `Delay(2000)`
  while the independent sound clock plays it, with the bell as fallback
  (2026-11-17 P3.3 amendment; this supersedes the earlier fixed 55 ms direct
  path).
- Ubuntu CI must install `libasound2-dev` for `cpal` (the workflow update is
  part of the implementation). Windows needs no extra package; macOS needs Xcode
  Command Line Tools because `coreaudio-sys` uses `bindgen`/libclang. CI covers
  Ubuntu, Windows, and macOS.

Amended 2026-11-17 under the DIV parity plan pre-approval (P3.2): drums 4, 5, 8,
and 9 now use the reference's seeded `Random` sequence instead of fixed
approximations, closing DIV-029. Amended again under the same pre-approval
(P3.3): the editor's `PauseOnError` now queues `s004x114x9` through
`SoundQueue` and blocks for the reference `Delay(2000)`; the direct 55 ms path
below is superseded, closing DIV-034.

Amended again 2026-11-18 under the same pre-approval (P5.1, Track C): on ALSA
targets (`linux`/`freebsd`/`dragonfly`/`netbsd`) `src/audio.rs` installs the
thread-local `snd_lib_error_set_local` quiet handler before the first device
probe, so a missing device no longer writes `ALSA lib ...` diagnostics to stderr
in headless/SSH sessions. The hook uses a target-specific direct `alsa-sys`
binding, which is already in the tree through `cpal`'s ALSA backend; it is not a
new core dependency. A failed probe or playback error switches the session to
the main-thread bell sequencer (the null pitched sink), and the device is probed
at most once per session. WASAPI and CoreAudio do not print backend diagnostics,
so the adapter is a no-op there. DIV-033 and DIV-037 stay `PLATFORM`.

Amended 2026-12-02 (Round 10–14 Phase 0, approved):
- **Process-wide ALSA error handler (`P0-ALSA` Option A, `A10-4`):** Install the
  process-wide `snd_lib_error_set_handler` once on ALSA targets (instead of only
  thread-local `snd_lib_error_set_local`) so `cpal`'s background ALSA worker
  thread cannot write `ALSA lib ...` diagnostics to stderr and corrupt the TUI
  alternate screen. `DIV-037` stays `PLATFORM`.
- **Command ring packing, lock-free sync, and overflow resilience (`A10-1`,
  `A10-2`, `A10-3`/`S10-9`, `A10-9`):** Widen command-ring entries so 32-bit
  generations never collide with command tag bits (`A10-1`), pack generation
  with `playing`/`position` state so an old callback tick cannot clobber a newer
  `replace`/`clear_program` (`A10-2`), enlarge the ring and coalesce superseded
  commands instead of permanently poisoning `state.failed = true` on transient
  bursts (`A10-3`/`S10-9`), reject `sample_rate == 0`, and keep advancing the
  PIT accumulator during direct steps (`A10-9`).
- **Turbo Pascal 5.5 drum RNG (`A10-5`) & `Real48` frequency table (`A10-6`):**
  `P0R.5` dumped `DS:SoundFreqTable` (`DS:0x89F6`) and `DS:SoundDrumTable`
  (`DS:0x8D0A`) from genuine 1991 `ZZT.EXE` 3.2 in DOSBox-X:
  - `ZZT.EXE` 3.2 uses Turbo Pascal 5.5's `Random(Range)` =
    `((next >> 16) as u16) % range` (matching all 56 random entries across
    Drums 4, 5, 8, and 9 verbatim).
  - `ZZT.EXE` 3.2's `Real48` `SoundInitFreqTable` produces exact powers of two
    on octaves 3–10 (`C3=256`, `C4=512`, …, `C10=32768`) and `0` on `C11..C14`
    (wrapping `65536` to `0`), differing at those 12 entries from FPC 3.2.2's
    `double` (`255..32767`, `65535`), while all 156 non-C entries match
    identically. `P10.3` adopts the authentic `ZZT.EXE` 3.2 tables.

## Consequences
- `#PLAY` music and element cues now have pitch on machines with an audio
  device; the terminal-bell path remains for headless/CI environments. On ALSA
  targets a process-wide `snd_lib_error_set_handler` quiet handler is installed
  once before the first device probe (`P0-ALSA` Option A, `A10-4`, P10.2), so
  neither the main thread nor `cpal`'s background ALSA worker writes
  `ALSA lib ...` diagnostics to stderr.
- The project gains a core dependency and an ALSA build requirement on Linux.
  CI must install `libasound2-dev`, and contributors on Linux need the same
  package. macOS builds need Xcode Command Line Tools for `bindgen`/libclang.
  The P5.1 amendment adds a direct target-specific `alsa-sys` binding that is
  already present transitively through `cpal`; it links the same `libasound`.
- The audio callback is real-time code: a 64-bit command ring (`A10-1`),
  generation-tagged atomic status (`A10-2`), lock-free seqlock overflow mailbox
  (`A10-3`/`S10-9`), and precomputed square-wave phase accumulator keep it
  allocation- and lock-free without poisoning the stream on transient bursts.
  Device loss or an unsupported host degrades to the bell and carries
  `SessionState::audio_probe_failed` across TUI ↔ Editor handoffs (`A10-8`).
- Playback runs on the callback-owned independent 18.2065 Hz PIT sequencer
  (54.925 ms/unit, ADR 0053), independent of game speed and continuing through
  pause, modals, and text windows; only the too-small terminal overlay pauses
  it.
- The drum tables reproduce genuine `ZZT.EXE` 3.2's Turbo Pascal 5.5
  `(HIWORD(RandSeed)) % range` sequence (`A10-5`, P10.3; 100% match across all
  56 random drum entries); the waveform is still a low-amplitude square wave,
  not the exact DOS speaker output.
- `SOUND_FREQ_TABLE` stores the verbatim 240-entry `ZZT.EXE` 3.2 `Real48`
  frequency table (`A10-6`, P10.3, `DIV-103` closed): exact powers of two on
  `C3..C10` (`256..32768`) and `0` (silent) on `C11..C14`.
- The direct movement blip (`Sound(110)`) synthesizes a direct 110 Hz
  square-wave pulse on the pitched sink (ADR 0053, `DIV-011` closed) and falls
  back to BEL only when pitched audio is unavailable; `SoundStep::rings_bell`
  suppresses BEL on silent tones (`C!`, `B#`, drum 3, and OOB `250..=255`,
  `A10-7`, `DIV-242`).
- `PauseOnError` queues the reference `s004x114x9` pattern (or rings BEL
  immediately *before* sleeping on bell fallback, `A10-7`) and blocks for the
  two-second delay (`SRC/GAME.PAS:646-650`).
- No `.ZZT`/`.SAV`/`.HI` format change or ZZT-OOP behavior change.

## Alternatives considered
- Keep the terminal bell — rejected; the human selected pitch synthesis, and
  BEL cannot convey pitch or volume.
- Use `rodio` — rejected; it pulls in a decoder/mixer stack and hides the
  output callback, which is unnecessary for a small square-wave player.
- Use OS-specific APIs directly (`Beep`, CoreAudio, ALSA ioctls) — rejected;
  it needs three backends and violates the cross-platform constraint.
- Use terminal escape sequences such as OSC 777 — rejected; terminal support is
  inconsistent and cannot guarantee pitch or timing.
- Synthesize only in tests and leave the game on the bell — rejected; it does
  not satisfy the selected milestone.
