# 0038 — Divergence cleanup: silent movement, help formatting, and fidelity fixes

- Status: Accepted (accepted 2026-11-10; implemented 2026-11-08; fidelity follow-up and divergence sign-off 2026-11-09; amended 2026-11-17 under the DIV parity plan pre-approval)
- Date: 2026-11-08
- Owners: zzt-port contributors

## Context

`docs/divergences.md` still listed six `OPEN` rows after Milestone 33. The
divergence-cleanup spec (`docs/adr/0038-divergence-cleanup.md`) asks for either
reference-faithful behavior or an explicit, cited decision for each:

- `DIV-011` — the movement blip rings an audible terminal bell where the
  reference `Sound(110)` is a silent table entry (`SRC/ELEMENTS.PAS:1395-1403`,
  `SRC/SOUNDS.PAS:88-103`);
- `DIV-012` — help/order `$` headings are not centered, `!`/`:` lines lack the
  reference marker/colors, and the link title hint appears whenever a link is
  selected instead of after the selection moves (`SRC/TXTWIND.PAS:147-210`,
  `356-362`);
- `DIV-013` — the quit prompt underscore uses `$1E` instead of blinking `$9E`
  (`SRC/GAME.PAS:611-629`);
- `DIV-014` — `ReenterWhenZapped` stops at the board start instead of continuing
  the input delta, and treats the teleport as a successful move for `IsSave`
  (`SRC/GAME.PAS:1192`, `1544-1567`);
- `DIV-015` — a passage tile on a board edge teleports instead of reverting to
  the old board when the entry tile is not walkable
  (`SRC/ELEMENTS.PAS:1244-1256`);
- `DIV-028` — the note-frequency table is a closed-form approximation of the
  reference's iterative `Exp`/`Ln` table (`SRC/SOUNDS.PAS:88-103`).

## Decisions

### 1. Movement blip is silent (DIV-011)

The reference calls `Sound(110)` before the movement branch, but tone 110 maps
to a zero entry in `SoundFreqTable`, so the original game is silent there. The
port removes the direct movement bell entirely. Touch/effect sounds, the `B`
toggle, and the terminal-bell fallback for unavailable audio are unchanged. The
movement-blip gate tests are removed; the remaining move tests assert `IsSave`
and pause behavior only.

### 2. Help/order formatting (DIV-012)

Help rows now follow `TextWindowDrawLine` (`SRC/TXTWIND.PAS:147-210`):

- `$` headings skip the marker, use `$1F`, and are centered using the original
  line length;
- `!` lines draw the CP437 `#16` marker in `$1D` and the text after `;` in
  `$1F`; a `!` line without `;` shows the whole line at the link position;
- `:` lines show the text after `;` (or the whole line) at the normal indent in
  `$1F`;
- other lines keep the two-column indent and `$1E`;
- the selected row keeps the port's full-width `»`/`«` arrows, now drawn in the
  reference `$1C`; text overwrites the right arrow on long lines.

The port keeps its centered modal geometry (DIV-042) rather than the reference
50x18 window, so absolute columns differ, but the per-line formatting and colors
match. The link title hint is now shown only after the selection moves onto a
`!` line, matching `TextWindowSelect` (`SRC/TXTWIND.PAS:350-358`); opening a file
or a help window shows the file title.

### 3. Quit-prompt underscore (DIV-013)

`SidebarPromptYesNo` writes the underscore with `$9E`
(`SRC/GAME.PAS:611-629`). The port uses the same attribute byte. `ratatui` has no
blink attribute, so `dos_style` drops the high bit and the port toggles the
underscore glyph every 267 ms (~1.875 Hz CGA blink) as a visual approximation;
the attribute is pinned by a constant and test, and the missing hardware blink is
recorded as the platform limitation DIV-102.

### 4. `ReenterWhenZapped` movement continuation (DIV-014)

`DamageStat(0)` sets `GamePaused := true` after teleporting the player to the
start (`SRC/GAME.PAS:1192`). The reference has two stages:

1. the same `ElementPlayerTick` movement branch tries the original delta from
   the start position and moves there, without unpausing
   (`SRC/ELEMENTS.PAS:1391-1404`);
2. the paused branch polls the keyboard on the next loop iteration. If a fresh
   input delta exists, it calls `TouchProc` again, moves, unpauses, and sets
   `IsSave` (`SRC/GAME.PAS:1544-1567`, `1566`); if the key was released, the game
   stays paused.

The port now models that structure: `Engine::move_player` performs the same-tick
move from the start position, keeps the one-shot `reentered` signal set, and
does not set `IsSave`. The TUI pauses; a later successful move from the paused
flow runs the touch, unpauses, and sets `IsSave`. The continuation checks
`Walkable` only, so it does not step onto a non-walkable `E_PLAYER` clone.

The reference polls the keyboard every loop iteration; a terminal port cannot
guarantee that. The port relies on key-repeat events or a new keypress for the
paused branch. This is recorded as the platform approximation DIV-099.

### 5. Board-edge passage (DIV-015)

`ElementBoardEdgeTouch` touches the entry tile, then checks
`Board.Tiles[entryX][entryY]` on the resulting board
(`SRC/ELEMENTS.PAS:1244-1256`). For a passage tile, the touch teleports first;
the post-touch check usually finds the destination board's edge coordinate
non-walkable and calls `BoardChange` back to the original board. The port now
performs the same post-teleport walkability check, reverts to the original board
when the entry coordinate is blocked, and leaves the reference pause signal set.
A walkable destination entry still moves to the edge coordinate and calls
`board_enter`, matching the reference branch.

### 6. Note-frequency table (DIV-028, DIV-103)

`note_frequency` reproduces `SoundInitFreqTable` (`SRC/SOUNDS.PAS:88-103`). The
reference fills `SoundFreqTable[octave * 16 + note]` iteratively:
`ln2 := Ln(2)`, `noteStep := Exp(ln2 / 12)`, `noteBase := Exp(octave * ln2) * 32`,
then truncates each semitone and multiplies by `noteStep`. Its `real` arithmetic
rounds octave boundaries one below the exact power of two (`C3 = 255`,
`C5 = 1023`, `C10 = 32767`), which the earlier closed form missed.

The port originally mirrored that recurrence with `f64`, but `f64` rounds tones
80, 160, and 176 up (1024, 32768, and a wrapped zero), while the reference build
yields 1023, 32767, and 65535. The project's reference build is Free Pascal
3.2.2 i386 in `-Mtp` mode; its `real` is an 8-byte IEEE double, and its
`Ln`/`Exp` x87 results round differently from Rust's `f64` routines at those
boundaries. The port therefore stores the reference table verbatim for tones
`0..=239` and indexes it instead of recomputing the recurrence; this closes
DIV-103. `#PLAY` clamps octaves to `1..=6`, so octave 12-14 entries are
unreachable from scripts but still wrap through the reference `word` assignment:
the C entries become 65535, while their other semitones wrap to the reference
`u16` values. Tone `240..=255` selects a drum (`SRC/SOUNDS.PAS:206-209`).

Amended 2026-11-17 under the DIV parity plan pre-approval (P3.1): the verbatim
table replaces the `f64` recurrence and closes DIV-103.

## Consequences

- All six rows move to `CLOSED` in `docs/divergences.md`; the quit-prompt blink
  limitation is recorded as DIV-102.
- ADR 0028's closed-form description is superseded by the reference table; the
  former `f64`/reference-`real` difference (DIV-103) is closed by the verbatim
  table (2026-11-17 amendment). The drum tables were fixed separately under
  ADR 0028's P3.2 amendment, which closed DIV-029.
- The TUI loses the movement bell, which is intentional reference fidelity.
- Re-enter continuation and board-edge passage behavior gain reference-cited
  regression tests. The re-enter continuation now keeps the pause signal and
  leaves `IsSave` unset until the paused flow unpauses; normal moves no longer
  set `IsSave`. The terminal key-polling approximation is DIV-099.
- `Engine::cancel_tick_delta` lets the TUI zero the shared movement delta after a
  touch cancels stat 0's move, so player clones in the same cycle do not move.

## References

- `SRC/ELEMENTS.PAS:1395-1403` — movement `Sound(110)`.
- `SRC/SOUNDS.PAS:88-103` — `SoundInitFreqTable`.
- `SRC/TXTWIND.PAS:147-210`, `350-362` — help formatting and title hint.
- `SRC/GAME.PAS:611-629` — `SidebarPromptYesNo` underscore.
- `SRC/GAME.PAS:1192`, `1544-1567` — re-enter pause and movement continuation.
- `SRC/ELEMENTS.PAS:1244-1256` — board-edge entry.
- ADR 0028 — pitched audio and the previous frequency approximation.
- ADR 0031 — sidebar palette and input fidelity.
- `docs/adr/0038-divergence-cleanup.md` — cleanup scope.

## Amendment — 2026-12-02 (star draw-proc coverage, DIV-111/DIV-181)

The star color advance is reference behavior at the draw sites that call
`ElementStarDraw` (`SRC/ELEMENTS.PAS:669-675`): the odd-`P2` tick, the
`MoveStat` follow-up, `AddStat` creation, and the visible transition/draw-tile
passes. The editor runs the same side effect at its deterministic redraw sites
(DIV-181), and the copied-slot preview runs the copied tile's draw procedure
(E8-2). Play draw sites that record a cell without the star draw proc remain a
documented approximation (A6, DIV-111); the timing-dependent editor idle redraw
stays excluded (DIV-175).
