# Accepted-divergence audit (Phase 3)

Status: audit complete 2026-12-07. No behavior changes were required.

This note closes the Phase 3 question that motivated the `Board.Stats[-1]`
work: *which of the `ACCEPTED` rows in [`docs/divergences.md`](../../divergences.md)
are deterministic `ZZT.EXE` 3.2 behavior that real worlds rely on, rather than
genuinely undefined or crashing DOS behavior?* Only the former needs code.

The earlier statless family was the answer to that question. `DIV-008` treated
`Board.Stats[-1]` as undefined heap memory, but it is a deterministic `TBoard`
alias (`SRC/GAMEVARS.PAS:80-92,130-136`, `SRC/GAME.PAS:291-298`). It is now
`CLOSED` and modeled by `EngineState::dummy_stat` (`tests/statless_quirks.rs`).
The remaining rows below are not in that class.

## Categories

| Category | Meaning |
| --- | --- |
| `UNDEFINED` | DOS reads out-of-bounds memory, uses an uninitialized local, frees and re-reads, divides by zero, or loops forever. There is no portable, deterministic result to copy. |
| `CORRUPT` | Reachable only from a malformed/corrupt world, save, or `.HI` file. The editor and ZZT-OOP cannot produce the input. |
| `EDITOR` | Editor presentation only; not part of play. |
| `DEBUG` | The `?` debug prompt only. |
| `POLICY` / `PLATFORM` | A deliberate safety or platform substitute already documented by the row. |

## Verdicts

Play-relevant rows:

| ID | Category | Reachable by a real world? | Verdict |
| --- | --- | --- | --- |
| DIV-101 | `UNDEFINED` | No: only *truly* out-of-grid clone steps; the reference border itself is modeled | Keep |
| DIV-118 | `UNDEFINED` | Malformed-only: the extra byte past `DataLen` is read after the last `\r` and discarded; well-formed text is unaffected | Keep |
| DIV-124 | `UNDEFINED` | Only out-of-range stat IDs, which ZZT-OOP cannot name. The in-range Koopo duplicator tail is reproduced and pinned (see below) | Keep |
| DIV-127 | `CORRUPT` | Only a corrupt `.HI` length byte | Keep |
| DIV-178 | `UNDEFINED`/`CORRUPT` | Valid transporter steps `-1..1` index `1..8` (in range); only a corrupt step or a statless transporter goes out of range, and the DOS byte is a far OOB read | Keep |
| DIV-179 | `UNDEFINED` | Blink-wall ray on a player clone loops forever in DOS | Keep |
| DIV-223 | `DEBUG` | Debug `ZAP` only. `DummyStat` now models `Tiles[61]` `P1`/`P3` across `BoardChange`; the full border and cross-`WorldLoad` persistence stay unmodeled | Keep |
| DIV-242 | `UNDEFINED` | Audio-only and contrived (see below); the OOB `SoundDrumTable` read has no defined musical result | Keep |
| DIV-243 | `CORRUPT` | The format requires at least stat 0 | Keep |
| DIV-244 | `CORRUPT` | Conveyors use the constant element `Cycle`; `#CYCLE` only accepts `> 0` (`SRC/OOP.PAS:779`), so `Cycle = 0` needs corrupt data | Keep |
| DIV-246 | `UNDEFINED` | Cyclic interior board edges overflow the DOS stack | Keep |
| DIV-231 | `UNDEFINED` | Only an overflowing stat/board count from a malicious file | Keep |
| DIV-232/233 | `CORRUPT` | Overlong Pascal/flag length bytes | Keep |
| DIV-234 | `UNDEFINED` | Free-then-use of shared stat data | Keep |
| DIV-235 | `EDITOR` | Editing a bound stat's text; not reachable in play | Keep |

Editor, debug, and policy rows:

| ID | Category | Note |
| --- | --- | --- |
| DIV-175 | `UNDEFINED` | Editor idle-star recolor is CPU-speed-dependent |
| DIV-176 | `UNDEFINED` | Editor copied-stat program after a board switch is a use-after-free |
| DIV-177 | `UNDEFINED` | `[1]` on an empty Pascal string; the common padding-byte-0 case is already equivalent |
| DIV-225 | `CORRUPT` | Only long `SECRET` names or corrupt slider bytes overflow the sidebar |
| DIV-236/237/238/239/241/245 | `UNDEFINED` | Editor-only out-of-range reads/leaks/indices; the text-ID `> 53` input is not producible by the editor or ZZT-OOP |
| DIV-240 | `POLICY` | Atomic export and symlink refusal |
| DIV-043/046/051/052/053/054/055/056/058/061/062/064/068/071/072/073/100/248 | `POLICY`/`PLATFORM` | Port extensions, file-format tolerance, atomic writes, and the desktop frontend |

## Reachability proofs for the interesting rows

**DIV-178 — transporter glyph index.** `ElementTransporterDraw` builds a
1-based index `Step * 2 + 3 + (CurrentTick div Cycle) mod 4` into an 8-character
string (`SRC/ELEMENTS.PAS:659-667`). For a valid step of `-1`, `0`, or `1` the
base is `1`, `3`, or `5` and the phase adds `0..3`, so the index is always
`1..8`. Only a step outside `-1..1` (corrupt) or a statless transporter (which
reads `Board.Stats[-1].StepX = 256`) leaves the string. The port's
`rem_euclid(8)` wrapping is a safety fallback; it cannot differ for a valid
stat-backed transporter.

**DIV-242 — sound tones `250..=255`.** `#PLAY` digit characters `0..9` map to
tones `240..249` (`Ord(c) + $F0 - Ord('0')`, `SRC/SOUNDS.PAS:332-335`), and an
unused byte is read as a tone only after the `SoundBuffer` odd-tail shift
(DIV-035). A tone slot then holds the appended pattern's first *duration* byte.
Durations are `noteDuration` truncated to a byte (`SRC/SOUNDS.PAS:326`), and
repeated `.` (`duration * 3 div 2`) can push a duration to `250..255`. So the
OOB read is reachable in principle by a long `#PLAY` with long held notes plus
the odd-tail shift — but the result is an adjacent-table drum index with no
defined musical meaning, and audio is `PLATFORM` (DIV-027). The port silences
`250..255`.

**DIV-244 — zero `Cycle`.** `ElementConveyorCWDraw` divides by
`ElementDefs[E_CONVEYOR_CW].Cycle` (`SRC/ELEMENTS.PAS:514`), a compile-time
element constant, and the transporter draw divides by the stat's `Cycle`.
`#CYCLE` writes only when `OopValue > 0` (`SRC/OOP.PAS:777-780`), and the
editor never stores a zero cycle, so a zero divisor is a corrupt-file condition.

**DIV-118 — scroll text over-read.** `CopyStatDataToTextWindow` loops
`0 to DataLen` inclusive (`SRC/GAME.PAS:885`), one byte past the raw text block.
A line is appended only on `\r` (`:887-889`), so for editor-written text (which
ends every line, including the last, with `\r`) the extra byte lands in a
pending `dataStr` that is never appended. The over-read is observable only for
malformed text that does not end in `\r` *and* whose following heap byte is
`\r`.

**DIV-177 — empty names.** `TextWindowSelect` reads `Lines[LinePos]^[1]`
(`SRC/TXTWIND.PAS:293`); for an empty Pascal string that is the first storage
byte, which for editor-written board names is the preserved zero padding. The
port's blank-row rendering matches the common case; only a padding byte of `!`
would differ, and that byte is file/allocator data.

**DIV-124 — in-range Koopo duplicator tail (reproduced, not divergent).**
`ElementDuplicatorTick` ends with `Cycle := (9 - P2) * 3` inside
`with Board.Stats[statId]` (`SRC/ELEMENTS.PAS:1002-1006`). When the
player-front touch teleports through a passage, `BoardChange` swaps the board
but the `with` index is unchanged, so the write lands on the *new* board's stat
at the same index. The port reproduces this through the same index
(`src/engine/mod.rs:782-786`, `810-819`), and the behavior is pinned by
`tests/milestone7.rs::duplicator_player_front_passage_teleports_with_the_player_delta`
(board 1's stat 1 gets `P1 = 0`, `Cycle = 27`). Only an index beyond the new
board's stat count is skipped, which is the `ACCEPTED` safety part.

## Conclusion

No open `ACCEPTED` row describes deterministic, real-world-reachable play
behavior. `DIV-008` did, and it is now `CLOSED` with reference-cited tests. The
remaining rows are undefined DOS behavior, corrupt-input-only, editor/debug
presentation, or deliberate platform/policy substitutes, so marking them
`ACCEPTED` is the correct disposition rather than a hidden fidelity gap.

Anything that *does* turn out to be deterministic and reachable later should be
verified against `ZZT.EXE` 3.2 directly. The optional
`extras/differential/dbx_oracle.py` driver (deterministic breakpoints,
`RandSeed`/`CurrentTick` pinning, `read_bulk`) is the intended tool for that
deeper pass and does not change this conclusion.
