# 0019 — In-game debug prompt

- Status: accepted
- Date: 2026-11-04
- Updated: 2026-11-05 (cached `DebugEnabled`; memory-readout deferral superseded by ADR 0024); 2026-11-28 (P2.5: empty/cancelled prompt models the reference stale `input[1]` prefix)
- Owners: zzt-port contributors

## Context
Milestone 15 implemented the editor's `?` binding (`GameDebugPrompt`,
`SRC/GAME.PAS:1354-1409`) but deferred the in-game prompt
(`SRC/ELEMENTS.PAS:1453-1456`). The reference binds `?` to the same command
prompt in both places, and `GameDebugPrompt` also updates `DebugEnabled`, which
the title menu consults before reloading a `.SAV` world (`GAME.PAS:1636-1645`).
The editor and the play loop therefore need one parser and two state adapters.

## Decision
- Add `src/debug.rs` with `DebugInput::parse` for the reference input rules:
  upper-case, strip a leading `+`/`-`, record the flag change, and carry the
  `toggle` value used by `DARK` (`GAME.PAS:1367-1376`). Both
  `Editor::debug_command` and `Engine::debug_command` use it.
- Track the stale `input[1]` prefix. `PromptString` restores the old buffer on
  Esc and backspace deletes the last character (`GAME.PAS:600-608`), while
  `input := ''` rewrites only the length byte (`GAME.PAS:1360`), so a typed `+`
  erased before Enter/Esc still reaches `WorldSetFlag('')` (`1369-1377`). The
  stale byte is the character last written at position 1 (a character appended
  to the empty buffer); later characters land after it, and an Esc restore of
  the empty old buffer copies only the length byte. The play, title, and editor
  prompts remember it: only `+`/`-` apply a flag change, letters do not, and no
  typing leaves it 0. With an open flag slot the empty name already matches
  `WorldGetFlagPosition('')` and the write is a no-op; a full array overwrites
  slot 10 (O4-10).
- Add `Engine::debug_command` for the live engine:
  - `+FLAG`/`-FLAG` set or clear a world flag (`OOP.PAS:314-332`);
  - `HEALTH`, `AMMO`, `KEYS`, `TORCHES`, `TIME`, `GEMS`, `DARK`, and `ZAP`
    follow `GAME.PAS:1382-1403`;
  - `ZAP` uses the engine's runtime `BoardDamageTile`/`DamageStat` path, then
    forces `E_EMPTY`, and marks removed objects dead.
- Add a cached `DebugEnabled` on the engine, initialized false (`ZZT.PAS:167`)
  and refreshed only by `debug_command` after applying flag changes
  (`GAME.PAS:1380`). A world's `DEBUG` flag or an OOP `#SET`/`#CLEAR` does not
  update it until the prompt runs. Use the cached value in the title menu: `P`
  reloads the `.ZZT` only when `IsSave` is set and `DebugEnabled` is false. The
  port still reloads a dead engine as a safety choice.
- Add `Mode::DebugPrompt` and `FlowAction::Debug(String)` to `GameFlow`:
  - `?` opens the prompt only while playing; the reference paused branch does
    not run `ElementPlayerTick`.
  - the prompt accepts eleven columns with `PromptString` semantics
    (`GAME.PAS:559-609`, `1364`) and freezes ticks.
  - the terminal frontend renders it in the shared text-window modal and hands
    the accepted string to `Engine::debug_command`.
- Keep the reference's lack of a display message: only the command effect is
  visible (the editor still reports `Debug: ...` in its sidebar).
- Defer the DOS memory readout (`m<MemAvail> `, `GAME.PAS:1142-1145`) because
  memory availability has no portable equivalent. This deferral was later
  superseded by ADR 0024's free-stat-slot substitute.

## Consequences
- The in-game cheat prompt is available without a developer build and shares
  its parsing rules with the editor.
- `DebugEnabled` behaves like the reference global: only the prompt updates it,
  so a world's pre-set or OOP-changed `DEBUG` flag does not suppress the `.SAV`
  reload on `P` or show the debug sidebar readout until `?` runs. It survives
  menu play/restore within one TUI session; an editor handoff or a new process
  starts false (the port keeps the editor's value per editor session).
- The play loop gains one modal mode; ticks freeze while the prompt is open.
- A cancelled or erased `+` clears flag slot 10 when every flag slot is full,
  matching the DOS prompt; an open empty slot makes the write a no-op.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Duplicate the editor's parsing in the engine — rejected because the two
  prompts must stay identical.
- Put the debug logic in the TUI — rejected; the engine owns live world state
  and the command must be testable without a terminal.
- Derive `DebugEnabled` from the world flag on demand — rejected after review;
  it diverges from the reference global (`ZZT.PAS:167`, `GAME.PAS:1380`) and
  from the editor's cached field, and lets a world or OOP flag change bypass the
  `P` reload gate and the debug sidebar readout.
- Draw the prompt in the sidebar like the reference — rejected for now because
  the shared modal already handles input and sanitized rendering; the width and
  key rules match.
