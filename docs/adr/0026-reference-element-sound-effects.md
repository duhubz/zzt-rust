# 0026 — Reference element sound effects with priorities

- Status: accepted
- Date: 2026-11-05
- Updated: 2026-11-05 (remaining sound-fidelity gaps scoped by Milestone 24)
- Owners: zzt-port contributors

## Context
Milestone 22 added the portable PC-speaker substitute and scheduled ZZT-OOP
`#PLAY` patterns as terminal-bell cues (ADR 0025). The engine still discarded the
reference's built-in `SoundQueue` calls: pickups, doors, terrain touches,
projectiles, damage, the debug prompt, and OOP errors were silent. Those calls
use the same raw tone-byte/duration-byte format as parsed `#PLAY` output but pass
explicit priorities to `SoundQueue` (`SRC/SOUNDS.PAS:60-79`). Without priority
handling, a pickup could not interrupt a lower-priority cue and `#PLAY` could not
append to a running effect.

The DOS PC speaker is still unavailable. The terminal bell remains the portable
substitute; this milestone only adds the queue model and the missing effects.

## Decision
- Add `SoundRequest` in `src/sound.rs` carrying a reference priority and a
  `SoundPattern`. `from_text` parses ZZT-OOP `#PLAY` text; `from_bytes` reads raw
  element tone/duration pairs. An incomplete final pair is ignored.
- `SoundPlayback::enqueue` implements `SoundQueue` priority semantics:
  - replace an idle buffer and adopt the request priority;
  - append priority `-1` requests while playing when the 127-step buffer fits;
  - replace a playing buffer when a non-negative priority is at least the current
    priority and the current priority is not `-1`;
  - drop every other request.
- Replace `EngineState::sounds: Vec<String>` with `Vec<SoundRequest>`.
  `Engine::sounds()` exposes the queue. ZZT-OOP `#PLAY` queues priority `-1`;
  element handlers queue the reference bytes and priorities from
  `SRC/ELEMENTS.PAS`, `SRC/GAME.PAS`, and `SRC/OOP.PAS`.
- Port the reference effects for item and terrain touches, push/pusher,
  transporters, passages, duplicators, bombs, bullet ricochet and hits, player
  and OOP shots, scrolls, player damage/re-enter/death, non-player
  `DamageStat` cues, torch and energizer expiry, OOP errors, and the in-game
  debug prompt. `#PLAY` only queues non-empty parsed patterns, and a cancelled
  debug prompt still queues its completion cue, matching the reference. Defer
  the time-limit warning because the engine does not implement `TimeLimitSec`,
  the `PauseOnError` beep (later ported in ADR 0027 on the saved-game/`SECRET`
  refusal), and direct `Sound`/`NoSound` movement blips because they bypass
  `SoundQueue`.
- The TUI drains requests with their priorities into `SoundPlayback` and keeps
  ringing the terminal bell for non-rest steps; `B` and leaving play still clear
  the queue.

## Consequences
- Built-in effects are audible on terminals that honour BEL, and higher-priority
  effects can interrupt lower-priority cues. The substitute has no pitch or
  volume.
- Effects queued during one engine tick are applied in queue order when the TUI
  drains them, rather than at the exact reference call site. Playback still
  advances one duration unit per engine tick and freezes with the engine while
  paused, in a modal window, or in the menu.
- `EngineState::sounds` and `Engine::sounds()` change type from `String` to
  `SoundRequest`; callers that only drain the queue are unaffected.
- Milestone 24 scopes the deferred cues (board-time countdown and time-limit
  warning, movement `Sound` blips, `PauseOnError`, and `SoundBlockQueueing`) in
  `docs/adr/0026-reference-element-sound-effects.md`.
- No new dependency, `.ZZT`/`.SAV`/`.HI` format change, or ZZT-OOP behavior
  change.

## Alternatives considered
- Keep a `Vec<String>` and attach priorities in a side table — rejected; the
  queue entries and priorities would drift out of sync.
- Ring the bell at every engine call site — rejected; it would bypass the
  priority rules and make playback untestable.
- Implement PC-speaker synthesis — rejected for the same portability and
  dependency reasons as ADR 0025.
- Port the deferred time-limit warning and `PauseOnError` beep in this
  milestone — rejected; they depend on engine/UI features that are not
  implemented yet (both were later ported in ADR 0027).
