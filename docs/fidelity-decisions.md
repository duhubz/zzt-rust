# Fidelity decisions

This document explains how zzt-port decides what to copy from ZZT 3.2 and what
to change for a modern terminal port. It is the narrative companion to
[`docs/divergences.md`](divergences.md), which is the authoritative list of
current differences, and to the ADRs in [`docs/adr/`](adr/), which record the
design choices behind them.

The goal is faithful **gameplay**, not bug-for-bug emulation of DOS-specific
behavior, memory limits, crashes, or undefined behavior. Every observable
difference should have a registry row with a status and a link to its ADR or
spec. This document groups the decisions so readers can understand the *why*
without reading every row.

## Principles

1. **Match the reference where the behavior is defined and portable.** Tile
   semantics, ZZT-OOP execution, board transitions, save formats, input
   handling, and rendering conventions follow
   [The Reconstruction of ZZT](https://github.com/asiekierka/reconstruction-of-zzt).
   Effort, schedule, and implementation complexity are not reasons to choose a
   simpler substitute. If the reference behavior is defined and implementable,
   implement it; only a documented platform impossibility, undefined/crashing
   reference behavior, or safety issue justifies a divergence.
2. **Prefer safety over undefined behavior.** The reference was written with
   range checking off and fixed DOS buffers. The port uses bounds checks, typed
   errors, checked arithmetic, and atomic writes instead of reproducing memory
   corruption or crashes.
3. **Use the file format, not DOS hardware limits, as the compatibility
   boundary.** Limits that exist only because of 1991 memory constraints are
   raised when the format can encode the data safely.
4. **Substitute platform-specific output deliberately.** A terminal cannot
   provide a PC speaker, a DOS printer, or CGA hardware; the port documents the
   substitute rather than pretending it is exact.
5. **Record every deliberate difference.** `docs/divergences.md` uses
   `OPEN`, `SCHEDULED`, `ACCEPTED`, `PLATFORM`, `WON'T FIX`, `CLOSED`, and
   `EQUIVALENT`; a new `ACCEPTED`/`PLATFORM`/`WON'T FIX` decision needs human
   sign-off.
6. **Pin behavior with reference-cited tests.** When behavior comes from the
   reference, the test cites the source file and symbol.

## Stat-array semantics

The reference's `RemoveStat` shifts later stats down immediately and adjusts
`CurrentStatTicked`, `Follower`/`Leader`, and shared-data ownership
(`SRC/GAME.PAS:927-969`). `OopExecute` keeps using its old `statId` and its
`with Board.Stats[statId]` / `var position` alias, so a `#CHANGE`/`#PUT` that
removes an earlier stat continues on the shifted stat. That is defined reference
behavior and is what enables the "Lion, The Switch, And The Wardrobe" glitch
(DIV-147).

ADR 0033 originally chose stable runtime indices to preserve object identity and
simplify `#BECOME`, links, shared data, and saves. That was accepted at the time
but suppressed this defined behavior. ADR 0043 reversed that choice for
stat-array semantics, and Milestone 36 implemented the compact array, the
`CurrentStatTicked` cursor, and dynamic OOP stat-slot resolution. The file format
does not change. Genuinely undefined reference behavior (out-of-bounds reads,
crashes, key/door color index 0) keeps the safety fallbacks described below.

## Safety and robustness

These decisions keep the port deterministic and memory-safe even when a world
is malformed or relies on undefined behavior.

- **Statless `E_OBJECT` glyph.** `ElementObjectDraw` indexes
  `Board.Stats[GetStatIdAt(x, y)].P1`; when no stat occupies the tile,
  `GetStatIdAt` returns `-1`. `Board.Stats[-1]` is not undefined memory: `TBoard`
  places `Stats` directly after `Tiles[0..61][0..26]` and `StatCount`
  (`SRC/GAMEVARS.PAS:80-92, 130-136`), and `BoardCreate` fills the outer border
  with `TileBoardEdge (1,0)` (`SRC/GAME.PAS:291-298`), so `P1` is
  `Tiles[61][15].Color` = 0. The port draws the deterministic blank glyph and
  models the same record for statless touch, passages, and bombs (DIV-008, now
  `CLOSED`; pinned by `tests/statless_quirks.rs`).
- **Unchecked arrays and crashes.** The port does not reproduce out-of-bounds
  tile/stat access, integer overflow, or division-by-zero crashes. It uses
  bounds checks and typed errors; truly out-of-grid clone steps are blocked
  rather than undefined (DIV-101).
- **Malformed `.BRD` imports.** The reference blanks the current board; the port
  returns `InvalidBoardFile` and keeps the board (DIV-052).
- **Unreadable `.HLP` files.** The reference opens an empty window; the port
  reports an error (DIV-053).
- **File writes.** The port uses an atomic temp-file rename and refuses
  symlinks/non-regular targets (DIV-051).
- **Trailing bytes.** The port preserves world/board trailing bytes instead of
  dropping them (DIV-055, DIV-056).
- **`ZZT.DAT` corruption.** The port clamps counts/names, ignores oversized or
  non-regular containers, and falls back to plain files (DIV-061).
- **Startup and resource errors.** Missing worlds and assets produce typed
  errors with sanitized paths instead of DOS-style failures.

## Format and compatibility extensions

- **Board-record size.** The reference saves through a fixed 20,000-byte
  `TIoTmpBuf` (`SRC/GAMEVARS.PAS:149`, `SRC/GAME.PAS:152-213`), but its load
  path uses dynamically allocated `BoardData`. The port accepts the full 16-bit
  record length, **32,767 bytes**, on load and save, including `.SAV` snapshots
  and `.BRD` export/import (DIV-100). Boards over 20,000 bytes are a port
  extension and are **not safely savable** by the original DOS ZZT; the editor
  shows a notice when saving one.
- **Asset and save paths.** Asset reads resolve beside the loaded world first,
  then in the working directory, case-insensitively (DIV-018/DIV-048, ADR 0059);
  `.SAV`/`.HI` reads resolve beside the loaded world first, then in the working
  directory, while writes stay beside the world (DIV-049, ADR 0060).
- **Atomic writes and path safety.** See the safety section above.
- **Port-only CLI/menu conveniences.** `--play`, `--edit`, `--configure`, and the
  direct `.SAV` resume path are additions (DIV-064). The title menu no longer
  has a `C` command; configuration is available only through `--configure`.
- **`zzt.cfg` tolerance.** The port accepts a BOM, CRLF/LF/CR, and trims ASCII
  whitespace (DIV-058). It appends `.ZZT` unconditionally like the reference, so
  a configured `TOWN.ZZT` resolves `TOWN.ZZT.ZZT`, not `TOWN.ZZT` (DIV-059).
- **No world creation.** The reference calls `WorldCreate` for a missing world;
  the port reports `WorldNotFound` (DIV-060, DIV-076).

## Platform substitutions

- **Terminal size.** The reference assumes 80x25. The port requires 80x25 and
  shows a centered too-small overlay until resized (DIV-045).
- **Colors.** The exact IBM CGA 16-color RGB table is stored as
  `render::CGA_PALETTE` and `dos_color` indexes it (`$11` is dark blue on dark
  blue); monochrome uses the reference `VideoWriteTextBW80` grayscale mapping
  (`SRC/VIDEO.PAS:174-186`). Terminal truecolor/CRT output still differs
  (DIV-038, ADR 0058).
- **Terminal blink.** DOS attribute bit 7 blinks the foreground, including the
  `$9E` quit-prompt underscore and text IDs `54..=61`. Where the terminal is
  known to implement SGR 5 (`kitty`, `wezterm`, `rxvt`, `konsole`, the Linux
  console, iTerm2, WezTerm) the port keeps the glyph and adds
  `Modifier::SLOW_BLINK`; otherwise it toggles the prompt glyph every 267 ms
  (~1.875 Hz CGA blink) and drops the bit. `ZZT_TERMINAL_BLINK=sgr|glyph`
  overrides detection. The SGR cadence is terminal-controlled and the allowlist
  is best-effort (DIV-102, ADR 0058).
- **PC speaker audio.** The reference drives the PC speaker directly; the port
  uses `cpal` square-wave synthesis at low amplitude, with a terminal-bell
  fallback. Drums 4/5/8/9 reproduce the reference's seeded `Random` sequence
  from the unit-init seed 0 (DIV-027, DIV-033; DIV-029 is `CLOSED`).
- **Audio scheduling.** The reference uses an independent ~18.2 Hz PIT timer.
  The port's `cpal` callback owns a `Sequencer` that advances one duration unit
  per 54.925 ms tick, so tempo is independent of game speed and continues
  through pause, modals, and text windows (ADR 0053; DIV-030/031/032 are
  closed). Without a device, the same sequencer runs on a main-thread PIT clock
  for the terminal-bell fallback. Only the port-only too-small overlay freezes
  output. The movement click is a direct 110 Hz pulse, not a queued tone
  (ADR 0053).
- **Text-window input.** `TextWindowSelect` accepts on Enter, or on
  Shift+Left/Right (and keypad `4`/`6`) because `InputUpdate` sets
  `InputShiftPressed` only for a horizontal movement key (`INPUT.PAS:239-242`).
  Shift+Up/Down moves, Shift+PageUp/PageDown pages, and Shift+letters are
  no-ops. The startup About opens on the first menu frame when `ABOUT.HLP` has
  lines; the port loads the startup world before the TUI, so it draws over the
  loaded title board rather than the blank `WorldCreate` board (DIV-065).
- **DOS printer.** `Alt-P` writes a UTF-8 `<stem>.TXT` file beside the world
  instead of printing CP437 bytes to `Lst` (DIV-050).
- **Input devices.** Joystick, mouse, and 40-column configuration are out of
  scope; the port is keyboard-only with color/monochrome video (DIV-067).
- **Exit messages.** The port selects `END*.MSG` from subsecond nanos, prints
  plain text, and waits for a key only on an interactive stdin (DIV-062).
- **Executable-relative data fallback.** A packaged install with no `zzt.cfg` or
  `TOWN.ZZT` starts the bundled `DEMO.ZZT`, and `ZZT.DAT`/`*.HLP` resolve from
  the executable's directory or its `../share/zzt-rust` sibling (`/usr/bin` ->
  `/usr/share`, `/app/bin` -> `/app/share`). Local files keep their existing
  precedence; `.SAV`/`.HI` stay user-content-only (DIV-249, DIV-250, ADR 0074).

## Input, timing, and numerical choices

- **Game tick cadence.** `TickTimeDuration` (`TickSpeed * 2` hundredths) is
  quantized to 18.2065 Hz PIT ticks: speed 0 is uncapped, speeds 1-2 are one
  tick (~54.9 ms), 3-5 are two (~109.9 ms), and 6-8 are three (~164.8 ms), so
  the default speed 4 is ~110 ms (ADR 0053). Play input is collected once per
  cycle with the reference `InputKeyBuffer`/`InputUpdate` semantics; paused,
  modal, and text-window input remains immediate.
- **One foreground timer.** The play cycle, the title/monitor tick, and the
  paused blink share one `timing::TickTimeCounter` with `SoundHasTimeElapsed`
  semantics (ADR 0054). The counter starts stale, fires at the cycle boundary
  before input, and is never reset on play start, monitor re-entry, modal close,
  or mode changes. A blocked state (modal, text window, too-small overlay)
  leaves it stale, so the next cycle fires immediately; pause is different
  because the blink keeps firing the same counter every 25 hundredths. The
  paused blink is 25 hundredths (~274.6 ms). The process main loop owns the
  counter and passes it across the editor handoff; the editor cursor blink uses
  the same counter at 15 hundredths (~164.8 ms) with a 16 ms input poll split
  from the blink, so the handoff keeps the reference phase (DIV-172 closed,
  ADR 0054 amended).
- **Board time.** The port uses real elapsed hundredths from `timing::BoardClock`,
  an injectable DOS wall-clock stand-in (ADR 0056). The clock keeps running while
  paused, in a modal, on the title/menu screen, or dead; the engine advances its
  runtime stand-in before the time-limit guard, so the first live check after the
  gap fires once, stores the current timestamp, and drops the excess, and death
  time is kept until revival (DIV-092 closed). Only the port-only too-small
  overlay discards time. `BoardTimeHsec` is the DOS last-fire timestamp
  (`sec * 100 + hSec`, `0..=5999`) and fires when `(now - counter) mod 6000 >= 100`,
  matching `SoundHasTimeElapsed`; the `.SAV` field keeps the same two-byte layout
  (DIV-093 closed, ADR 0055).
- **Random tick phase and seed.** The port randomizes like the reference:
  `Randomize` seeds `RandSeed` from the system clock at startup
  (`Rng::from_clock`, `SRC/ZZT.PAS:146`), `CurrentTick := Random(100)` runs at
  play start, monitor entry, modal return, direct-play setup, and unpause
  (`SRC/GAME.PAS:1515`, `1564`), and the completed cycle increments/wraps above
  420 (`1584-1586`). `--seed <n>` and `Engine::seed_rng` force a seed for tests
  and traces; `Engine::rng_seed` and the trace/state dump record the live seed
  so a reported run is reproducible. The non-positive-range guard remains
  port-side and does not advance the LCG (DIV-104, closed 2026-11-17 under P2.4;
  ADR 0052 amendment).
- **Player glyph global.** The reference keeps
  `ElementDefs[E_PLAYER].Character` process-global, initialized once to `#2` by
  `InitElementDefs` and carried across `WorldLoad` calls. The port starts a fresh
  engine at `#2` and carries the glyph across menu world/saved-game loads in
  `apply_loaded_engine`; the editor handoff starts a fresh engine at `#2`, like
  the reference's `InitElementsGame` on editor exit. It is not part of `.SAV`,
  matching the reference (DIV-105, closed 2026-11-17 under P1.4).
- **Re-enter paused-branch polling.** The reference polls the keyboard every loop
  iteration; the port models the same-tick move and the paused branch, and where
  the terminal exposes key state (Win32 console key state, focus-gated, or the
  kitty protocol's press/repeat/release events) it feeds a held direction as a
  repeat through the normal input path. Other terminals keep the portable
  terminal-autorepeat fallback (DIV-099; ADR 0057, still `PLATFORM` because the
  DOS BIOS typematic delay/rate differs).
- **`IsSave`.** The port sets `World.Info.IsSave` on a successful unpause,
  matching `SRC/GAME.PAS:1566`; port `.SAV` snapshots set it on save, and loading
  honors the stored flag. Normal moves do not set it (ADR 0014, ADR 0038). This
  keeps the title-menu `P` behavior aligned with the reference.
- **Note frequencies.** The port stores the verbatim reference
  `SoundInitFreqTable` for tones `0..=239` (`SRC/SOUNDS.PAS:88-103`). The
  reference build's `Ln`/`Exp` rounds octave boundaries down (`C3=255`,
  `C5=1023`, `C10=32767`) where a plain `f64` recurrence rounded up, so the table
  is not recomputed (DIV-103 `CLOSED`; ADR 0038).
- **Debug memory readout.** Turbo Pascal `MemAvail` is replaced by free stat
  slots (DIV-094).
- **Debug scope.** `DebugEnabled` is cached per engine/editor session instead of
  being process-global (DIV-069); the editor reports `Debug: ...` in its message
  line (DIV-070).

## Port-only conveniences

- **Menu-first startup.** `GameConfigure` runs at every DOS startup; the port
  opens a menu and offers `--configure` instead (DIV-065).
- **Video mode persistence.** The session video mode survives menu/play and
  editor handoff within the process (DIV-068).
- **High-score display.** The port shows the updated table as a scroll-only
  convenience after name entry (ADR 0013); the reference returns to the title
  loop (`SRC/GAME.PAS:1594-1608`). The title `H` high-score window uses the
  reference `TextWindowSelect` viewer (DIV-157). Empty names occupy a slot but
  are hidden (DIV-074).
- **`Ctrl-C`.** The port quits cleanly on `Ctrl-C` (DIV-046); `Q` also closes
  About/help/high-score windows (DIV-047).

## What we deliberately do not emulate

These are the reference behaviors that are unsafe, non-portable, or tied to DOS
hardware. The port documents a substitute and keeps the safer behavior.

1. **Undefined behavior from unchecked arrays.** True out-of-grid tile indexing
   (`Tiles[0..61][0..26]` is the reference border, not the play field), and
   out-of-range stat-table reads beyond that border, are not defined behaviors;
   the port uses bounds checks and safe fallbacks there (DIV-101). The
   `Board.Stats[-1]` record is *not* in this class: it is a deterministic alias
   of the border ring and is modeled explicitly (DIV-008, `CLOSED`).
2. **The 20,000-byte save-buffer overflow.** The reference writes into a fixed
   buffer without a bounds check; the port uses the format's 16-bit length and
   rejects records it cannot encode (DIV-100).
3. **DOS hardware output.** PC speaker waveform, DOS printer output, CGA
   hardware, and terminal blink have no portable equivalent; the port uses
   documented substitutes (DIV-027, DIV-050, DIV-038, DIV-102).
4. **Bug-for-bug crashes and memory corruption.** The port keeps Rust safety,
   bounds checks, and typed errors rather than reproducing crashes.

## Verification gaps

These are not behavioral decisions, but they limit how strongly the port can
claim DOS-exact fidelity:

- VG-001: Phase 2 closed 2026-11-15. The original DOS `ZZT.EXE` is automated
  under DOSBox-X 2026.10.01; the full 46-world local corpus reports 0 P1, 0
  unexplained P2, and 0 port panics. Four worlds are DOS-only P3 failures
  (missing companion parts or DOS heap overflow). DIV-154/DIV-155 were fixed
  under ADR 0049 and accepted on 2026-11-15; their DOS-oracle normalizations were
  removed and the cells now compare exactly. See
  `docs/adr/0048-dos-oracle-automation.md`.
- VG-002: resolved 2026-11-15. The official sweep now counts text-window opens
  in the main tick loop, per-stat OOP probes, and object/scroll touch probes;
  the local corpus reports opens for many worlds. Synthetic tests pin the
  open/close/resume behavior.
- VG-003: resolved 2026-11-15. The sweep counts same-element color changes
  outside animated player/star/scroll tiles and records a per-world digest.
  This is an observation heuristic, not command attribution; reference-cited
  tests pin `OopPlaceTile` and `#CHANGE` color normalization
  (`SRC/OOP.PAS:407-440`, `741-775`, `757-771`).
- VG-004: M26 cursor/raw-mode/alternate-screen restore needs a real terminal.
- VG-005: M28 palette/keypad/save/editor handoff needs a real terminal.
- VG-006: Windows/macOS CI has not run because no remote is configured.
- VG-007: audio frequency/drum output is not compared against the DOS PC speaker.

## Reporting or challenging a decision

If you believe a divergence is unnecessary or a behavior should match the
reference more closely:

1. Find the row in [`docs/divergences.md`](divergences.md) and its ADR/spec link.
2. Check whether the difference is a safety, platform, or format decision; the
   rationale should be in the ADR or this document.
3. Open an issue or propose a change with a reference citation and a test that
   pins the intended behavior. A new `ACCEPTED`/`PLATFORM`/`WON'T FIX` decision
   needs human sign-off.

The registry is the authoritative current list; this document explains the
patterns behind it.
