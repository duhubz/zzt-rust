# 0064 - Process-global session state and editor handoff

- Status: accepted (amended 2026-12-02 in Round 10–14 Phase 0)
- Date: 2026-11-30
- Owners: zzt-port contributors

## Context

The reference keeps one process-wide state across the title screen, play, and
the editor. `EditorLoop` edits the in-memory `World`; a quit answered "N" to
`Save first?` leaves those edits in memory, and `EditorLoop` ends with only
`InitElementsGame` (`SRC/EDITOR.PAS:925-937`). `GameTitleLoop` then runs the
editor on that same `World` and records `ReturnBoardId :=
World.Info.CurrentBoard; boardChanged := true` (`SRC/GAME.PAS:1650-1654`), so
`P` plays the edited board.

The reference globals persist across that handoff: `RandSeed`,
`TickSpeed`, `SoundEnabled`, `DebugEnabled`, `SavedGameFileName`,
`SavedBoardFileName`, the `Message*NotShown` flags, `PlayerDirX/Y`, the player
glyph, and the single foreground `TickTimeCounter`
(`SRC/GAMEVARS.PAS:163-172`, `194`; `SRC/ZZT.PAS:167-169`;
`SRC/SOUNDS.PAS:35`, `348`; `SRC/EDITOR.PAS:621-637`, `935-937`). A `.SAV`
launched directly enters play paused (`SRC/ZZT.PAS:46-50`,
`SRC/GAME.PAS:1678-1682`).

The port currently re-reads the disk world after the editor and builds a new
engine. That resets `RandSeed` to the fixed default (ignoring `--seed`), the
tick speed, sound, debug, save name, hint flags, and `PlayerDirX/Y`; a quit
answered "N" discards the in-memory edits and `P` plays the disk file
(C1/C2/C4/NEW-F/DIV-069/T7-2).

## Decision

Introduce one process-owned session state, carried across every TUI/editor
handoff:

- `RandSeed` and the live `Rng`
- `TickSpeed`, `SoundEnabled`, `DebugEnabled`
- `SavedGameFileName` and `SavedBoardFileName`
- `Message*NotShown`
- `PlayerDirX/Y` and the player glyph
- the foreground `TickTimeCounter`
- the audio device probe state (`audio_probe_failed`, amended 2026-12-02 for
  `A10-8` so a failed audio device is probed at most once across TUI and editor
  handoffs)

`main` owns the state. The editor opens from the live `World` instead of
re-reading the disk file, returns the edited world and board, and `P` plays
that in-memory board. The editor `L` load keeps `DebugEnabled` and allows a
`.SAV`/`SECRET` world when debug is on. `SavedBoardFileName` persists for the
process. A directly launched `.SAV` enters paused. `EditorStatSettings` are
preserved when opening a world rather than reset by `Editor::open`.

The editor still runs `InitElementsGame` on exit, so the player glyph resets to
`#2` there, matching the reference. The safety policy DIV-054 (`.BRD` import
sets `wasModified` so quitting prompts to save) is retained.

## Consequences

- C1, C2, C4, NEW-F, DIV-069, and T7-2 are fixed.
- The main loop, `TuiOutcome`, `GameFlow`, `TitleMenu`, and the editor handoff
  change; this is a crate-level API change, not a `.ZZT`/`.SAV` format change.
- Session continuity is covered by the integration and unit tests in
  `tests/session.rs` and the editor UI test suite.
- `--edit` and `--configure` remain port-only CLI extensions; they have no
  reference equivalent.
- The editor DOS checkpoints and the differential traces must still pass.

## Alternatives considered

- **Keep rebuilding the engine after the editor.** Rejected: it discards the
  in-memory edits and resets the process globals, which the reference does not.
- **Keep the globals per engine/editor session.** Rejected: the reference
  state is process-wide, and per-session copies produce the observed C2/DIV-069
  resets.
- **Serialize the editor world to a temporary file and reload it.** Rejected:
  it loses the live board index, RNG state, and runtime flags, and adds a
  write that DOS does not perform.
