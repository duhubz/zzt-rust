# 0025 — Portable PC-speaker sound cues

- Status: accepted; the terminal-bell output is superseded by ADR 0028
- Date: 2026-11-05
- Owners: zzt-port contributors

## Context
ZZT drives the DOS PC speaker through `SoundParse` and a timer-interrupt player
(`SRC/SOUNDS.PAS:60-339`). ZZT-OOP `#PLAY` passes the source text through
`SoundParse` and queues the resulting tone/duration pairs with priority `-1`
(`SRC/OOP.PAS:773-775`). The port already collects those patterns in
`EngineState::sounds`, but the TUI discarded them, so the `B` sound toggle only
changed a sidebar label.

A terminal cannot reproduce pitch, waveforms, or DOS timer interrupts. The only
portable audio primitive is the terminal bell (BEL, `\x07`), which works on
Windows, macOS, and Linux without a new dependency or platform audio API.

## Decision
- Add `src/sound.rs` with `SoundPattern::parse`, a direct port of `SoundParse`
  (`SRC/SOUNDS.PAS:223-339`): default octave 3 and duration 1; `T`/`S`/`I`/`Q`/
  `H`/`W` durations; `.` and `3` duration modifiers; `+`/`-` octave changes
  clamped to `1..=6`; `A`..`G` semitones with `!`/`#` accidentals; `X` rests;
  and `0`..`9` drums. Steps keep the reference tone-byte/duration-byte layout,
  including byte truncation of durations.
- Add `SoundPlayback`, a tick-driven scheduler. `enqueue` follows
  `SoundQueue(-1, ...)`: replace an idle buffer, append while playing when the
  255-byte (127-step) buffer has room. `tick` advances one duration unit per
  engine tick; a zero duration still consumes one tick, and rests consume their
  duration silently.
- In the TUI, drain `EngineState::sounds` into the playback buffer wherever the
  play loop drains engine messages. On each engine tick, advance playback and
  ring the terminal bell for a non-rest step while `GameFlow::sound_enabled()`
  is true.
- `B` clears both the engine queue and the playback buffer, matching
  `SoundClearQueue` (`SRC/ELEMENTS.PAS:1441-1446`). Leaving play clears the
  buffer too.

## Consequences
- World-authored `#PLAY` music and effects produce audible rhythm on terminals
  that honour BEL. The substitute has no pitch or volume, and terminals with the
  bell disabled stay silent.
- Playback follows the port's engine tick (`11 ms * (speed + 1)`) rather than
  the reference's independent 18.2 Hz timer, so the game-speed slider also
  changes cue tempo. Playback freezes while the engine is paused, in a modal
  window, or in the title menu because the port does not tick there.
- Only `#PLAY` is scheduled. The reference's element `SoundQueue` calls (shoot,
  pickup, door, damage, and so on) remain out of scope; adding them needs a
  priority-aware queue and reference-cited engine changes.
- The 127-step cap is an approximation of the reference byte-buffer limit and
  counts the current step with the pending steps.
- No new dependency, `.ZZT`/`.SAV`/`.HI` format change, or ZZT-OOP behavior
  change.

## Alternatives considered
- Synthesize PC-speaker audio with a platform audio API — rejected; it needs
  OS-specific backends or a core dependency and cannot reproduce DOS timing.
- Print notes as text in the sidebar — rejected as a substitute for audio; it
  adds a non-reference UI element without producing sound.
- Use a terminal escape sequence for pitched tones (for example OSC 777) —
  rejected; support is inconsistent across terminals and not portable.
- Port every element `SoundQueue` call in this milestone — rejected; it would
  expand scope into element behavior and priority handling. The `#PLAY` channel
  is the author-facing sound path and exercises the same parser/scheduler.

## Later decision
The parser, `SoundPlayback` queue/priority model, and tick-driven scheduler
remain in use. ADR 0028 replaces the terminal-bell output with a cross-platform
`cpal` square-wave player and keeps the bell as a fallback.
