# External conformance resources

This note records the third-party test material reviewed on 2026-11-10 and how
the port uses it. It is a resource map, not a fidelity decision record: behavior
decisions live in `docs/divergences.md` and `docs/adr/`.

## BASETEST v13.12.23

- Source: <https://museumofzzt.com/zgames/z/basetest.zip>
- Museum page: <https://museumofzzt.com/file/view/basetest/>
- Author: slab; released 2013-12-25; genre Utility.
- File: `basetest.zzt`, 15,794 bytes, 10 boards.
- Licensing: third-party Museum material. Keep it in untracked `test-worlds/`;
  do not commit the world file.

The world is a manual/visual conformance test. Each board states the expected
result in text, so it is useful for side-by-side terminal/DOS comparison rather
than a drop-in automated suite:

| Board | Area | Claim |
| --- | --- | --- |
| 0 | Title | Title text and layout |
| 1 | Text | CP437 glyph chart, colors, font/text elements |
| 2 | Items | Ammo/torch colors, gem/key colors, black-key 256-gem bug, duplicate keys, status sidebar |
| 3 | Line drawing | Line joins and color merging |
| 4 | Pushers | Pusher direction/chains and the purple column color |
| 5 | Terrains | Forest, water, and related terrain behavior |
| 6a/6b | Passages | Destination selection order and missing-color fallback |
| 7 | Bears | Bear sensitivity width |
| 7 | Slime | Slime spread shape |

It contains no objects and one scroll, so it is not a ZZT-OOP test.

Local sweep (the world was temporarily placed in `test-worlds/` and removed):

- parses, byte-identical round-trip, and editor round-trip byte-identical when
  the filename stem matches the world name;
- 5,000 engine ticks, 0 tick errors, 0 panics, 0 snapshot/save-load failures;
- 0 P1/P2 findings.

The deterministic claims are encoded in `tests/basetest_invariants.rs`:
passage destination order, bear sensitivity width, key color 0 safety fallback,
duplicate-key rejection, and pusher color preservation. The visual/rendering
boards remain manual checks.

## Museum of ZZT glitch articles

The Google result link resolves to the Museum article category index
(<https://museumofzzt.com/article/browse/category/>). The relevant category is
**Bugs And Glitches** (<https://museumofzzt.com/article/browse/category/bugs-and-glitches/>),
which has two articles:

- [Glitch Investigation: The Lion, The Switch, And The Wardrobe](https://museumofzzt.com/article/view/664/)
  (Dr. Dos, 2022). A `#CHANGE`/`#PUT` that destroys an earlier stat shifts the
  stat array, but the executing OOP block keeps its old index and continues on
  the shifted stat. This lets a non-object element execute ZZT-OOP ("elemental
  code execution"). ADR 0043 / Milestone 36 replaced the stable-index emulation
  with the reference's immediate-shift stat array, so the glitch is reproduced.
  Recorded as **DIV-147** (`CLOSED`) and pinned by
  `tests/reference_glitches.rs::lion_switch_wardrobe_glitch_is_reproduced`.
- [Ecch! Bugs! Look Out! - Player Clones](https://museumofzzt.com/article/view/294/)
  (Dr. Dos, 2018). Documents clone movement (the "stat 0 is the player"
  assumption), clone shooting/ammo, per-clone torch/energizer countdowns,
  clone destruction as a creature, the `B` key setting `LastKeyCode` to space
  so clones shoot, statless clone dummies, and the torch-light residue visual
  glitch. **Fully covered.** Clone movement/shooting/damage are in the M32 tests;
  the per-player-stat global side effects (countdowns, key `case`, time block,
  shared `PlayerDirX/Y`) were closed by P4.2-P4.4 and **DIV-096 is `CLOSED`**; the
  `B`-key clone shoot is implemented. The torch-light residue is reproduced by
  the persistent 80x25 `ScreenBuffer` (board region 60x25): `tick_torch_at(x, y)`
  records only the ticking stat's phase-0 `DrawPlayerSurroundings` rectangle at
  expiry, so a clone's expiry leaves stat 0's lit cells stale while stat 0's
  expiry covers the ellipse (**DIV-174 `CLOSED`**, ADR 0061/0062). A statless or
  clone `E_PLAYER` authored with `$7F` renders its authored color now that the
  broad renderer override is gone. The related text-window screen save/restore
  is covered by the persistent screen-buffer behavior in ADRs 0061 and 0062.

## Roton test suite

- Repository: <https://github.com/SaxxonPike/roton> (C#, ISC license).
- Test project: `Source/Roton.Test`; run with `dotnet test Source/Roton.Test`.
- Size: 188 NUnit `[Test]` cases across 53 `.cs` files.
- Breakdown: 131 element tests, 13 gameplay/cheat tests, 43 ZZT-OOP tests, and
  1 serialization test.
- About 175 are ZZT-relevant; the remaining 13 are Super ZZT-only
  (`Roton`, `Spider`, Super bullet/player, Super directions, Super cheats).

The suite uses an in-memory scenario DSL (`SpawnTo`, `PlotTo`, `MovePlayerTo`,
`Type`, `Step`, `StepAllKeys`) and is a useful second opinion on edge cases. It
is not a DOS ground-truth oracle: it shares the Reconstruction lineage, so it can
repeat the same assumptions. Scenarios are rewritten in Rust rather than copied;
the ISC attribution is in the test header.

Ported in `tests/roton_parity.rs` (28 tests):

- transporter perpendicular/back-side blocking, back-side movement and pushes,
  opposing-transporter fallback, both-ends-blocked, and pushable transit;
- board-edge no-neighbor, successful transition, blocked transition, and the
  blocked-entry touch (invisible wall reveal);
- pusher push, gem crush, and the adjacent-gem non-crush case;
- slime surrounded/touched breakable conversion;
- centipede head reversal when blocked in all directions;
- OOP same-line commands after short movement (with and without `#IF`),
  full-flag-list replacement, `#GO IDLE` stopping execution, and invalid
  direction errors;
- point-blank player shots against an enemy and a breakable;
- the Town of ZZT "House of Blues" touch/restart end-to-end case.

Not ported: Super ZZT-only tests, Roton's cheat tests (covered by M16), and the
title-screen clone case (covered by the M32 clone tests).

## Museum of ZZT mass downloads

- Index: <https://museumofzzt.com/file/mass-downloads/>
- ZZT games zipped up in sets by year.

This is a useful source of additional worlds for local differential testing and
coverage expansion. Licensing varies by author and the archive is third-party
Museum material: keep extracted worlds in untracked `test-worlds/` and do not
commit them. Use it for VG-001 Phase 2 / broader conformance runs, not for
committed fixtures.

## Local Museum of ZZT corpus (VG-002/VG-003)

The local corpus is 46 classic `.ZZT` worlds in a flat `test-worlds/`
directory. `harness::discover_worlds` is non-recursive, so subdirectories are
not scanned. The directory is gitignored and must stay untracked.

- Provenance is recorded locally in `test-worlds/PROVENANCE.txt`. The six
  official ZZT 3.2 worlds (`TOWN`, `CAVES`, `DUNGEONS`, `CITY`, `TOUR`, `DEMO`)
  and `basetest.zzt` have known sources; the remaining files are
  **user-supplied corpus; source not recorded**. No license is asserted for the
  untracked corpus in committed docs.
- The 2026-11-15 baseline full sweep took 3,404 s with 0 panics and 0 tick
  errors. The old `texts` field was final-state-only; 27 worlds reported a
  non-zero final-state window, while `BADAPPLE`, `FREE`, `ZEE-FREE`, and `BRAIN`
  reported zero. The sweep now counts opens in the main tick loop, per-stat OOP
  probes, and object/scroll touch probes. `BADAPPLE`'s large OOP line count is
  mostly commands/movement and produced no plain-text window in these probes;
  `FREE`, `ZEE-FREE`, and `BRAIN` do report opens.
- The post-change full run on 2026-11-15 took 3,879.52 s: 46 worlds, 0 P1,
  0 panics, 160 findings, and four expected P2 OOP errors (`RACERX` board 25
  tick/touch, `hugo` board 17, and `CODERED1` board 2 touch). Non-zero text
  opens and color digests are reported for many worlds; the per-world table is
  in the ignored local `official-worlds-corpus.log`.
- OOP color observation counts same-element color changes outside the animated
  player/star/scroll tiles and records a SHA-256 digest. This is a test-only
  observation heuristic: it cannot attribute a change to a specific OOP
  command, but the reference-cited synthetic tests pin `#PUT`/`#CHANGE` color
  rules (`SRC/OOP.PAS:407-440`, `741-775`, `757-771`).
- `zztris` boards 1/4/5 parse and play, but their live snapshot records reach
  34,655/34,748/34,850 bytes when a duplicator `AddStat` copies the 15,429-byte
  `@Piece` program (`SRC/GAME.PAS:907-918`). The original records are
  19,682/19,775/19,883 bytes. The reference `AddStat` also copies `template.Data`
  into a new allocation, so this is reference-compatible growth: the live record
  exceeds the `i16::MAX` board-record cap (`DIV-100`, ADR 0037), and DOS ZZT's
  20,000-byte save buffer would also fail. The sweep classifies only those exact
  sizes on boards 1/4/5 as `P3FormatLimit`; all other oversized-board failures
  stay P1.
- Test-only selection: `ZZT_SWEEP_WORLDS` (comma-separated stems),
  `ZZT_SWEEP_TICKS` (default 500), `ZZT_SWEEP_MAX_BOARDS` (default all),
  `ZZT_SWEEP_PROBES=0`, and `ZZT_SWEEP_COVERAGE=0`. The full-corpus run uses the
  defaults. The ignored sweep is the corpus evidence; committed fixtures stay
  synthetic.

## DOS oracle for differential testing (VG-001 Phase 1)

The committed trace comparisons and deterministic state checkpoints are
documented in ADR 0047. The oracle is an instrumented build of the vendored
Reconstruction, not the original DOS executable:

- `extras/differential/build-oracle.ps1` / `build-oracle.sh` copy
  `reference/reconstruction-of-zzt/SRC` into the untracked
  `extras/differential/build/src`, run `instrument.py` to add the oracle hooks,
  and build `ORACLE.PAS` with Free Pascal (`fpc -Mtp`). Never edit `reference/`
  in place.
- The driver forces `RandSeed` and `CurrentTick`, injects keys one reference
  cycle ahead (the reference polls input at the end of a cycle), and writes an
  untracked 80x25 raw `(character, attribute)` dump per checkpoint. The trace
  `seed` is the gameplay-start RNG state (Option A): the oracle assigns it after
  `GenerateTransitionTable`/`WorldLoad`/`BoardChange`/`BoardEnter`/`PlacePlayer`.
- A checkpoint with `"state": true` also writes a canonical `<tick>.state` text
  dump (tiles, stats, world/board info, RNG probe, tick, tick time, player
  character; sound is diagnostic). The port builds the same text in
  `tests/harness/state.rs`; `tests/differential.rs` compares the normalized
  lines and the SHA-256.
- `extras/differential/run-trace.ps1` / `run-trace.sh` convert a committed JSON
  trace to the driver's line format and run it against `DEMO.ZZT`.
- `tests/differential.rs` is ignored/local-only. It skips with a clear message
  when `ZZT_ORACLE_BIN` or `extras/differential/build/oracle[.exe]` is absent.
  Set `ZZT_ORACLE_BIN` to use an oracle built elsewhere.
- The original DOS `ZZT.EXE` is automated by `extras/differential/dos_oracle.py`
  under DOSBox-X 2026.10.01 (debugger MCP, `MEMDUMPBIN` B800 capture, BIOS
  keyboard injection). The timer-seeded RNG is not forced; static cells are
  compared across two captures. See "DOS oracle for VG-001 Phase 2" below.
- Keep DOS ZZT, official worlds, and full screen dumps in untracked
  `test-worlds/`/`extras/differential/build|dumps/`. Commit only traces and
  region hashes under `tests/fixtures/traces/`.
- Normalize the documented rows DIV-104/105/106/109/102/117/030/044 before
  comparing; see the allowlist in `tests/harness/trace.rs` and
  `docs/divergences.md`.

The first committed traces cover `DEMO.ZZT`: title/move/sidebar, scroll text
window, OOP text window, and a board transition. BASETEST’s visual boards are a
good second target because they state expected results in-world.

**Status:** Accepted 2026-11-14 (M37 / ADR 0047). Phase A and Phase B are
complete. The oracle binary builds with FPC 3.2.2 on Win32 and the four committed
DEMO traces plus the RNG-driven `rng-lion` trace match. The committed `expected`
hashes are port-side goldens verified against the oracle. The state dump found
DIV-149..152, which are fixed and pinned, and the `demo-oop-text` tick-3 state
checkpoint covers the open OOP text window (DIV-153).

### DOS oracle for VG-001 Phase 2

VG-001 Phase 2 is complete (2026-11-15, ADR 0048). The original DOS `ZZT.EXE`
runs under DOSBox-X 2026.10.01 with a fixed `cycles=fixed 3000`/`core=normal`
config. The driver:

- starts a TCP MCP server on `127.0.0.1:58991`;
- launches DOSBox-X with the ZZT 3.2 package and the world in a fresh untracked
  run directory;
- injects `K`/`C` for the reference game configuration, closes the startup
  About window, and sends a harmless key so the title sidebar shows
  `World.Info.Name`;
- captures `B800:0000` with the debugger `MEMDUMPBIN` command (the 2026.10.01
  Windows build crashes on MCP `BREAK`, so the driver uses `EXEC` while the
  emulator runs);
- injects keys through the BIOS keyboard buffer at `0040:001E`;
- captures the title sidebar and the paused first play screen twice.

The ignored `tests/dos_oracle.rs` compares the static cells with the port,
normalizing only DOS blank glyphs (`0x00`/`0xFF`), the DOS blink bit (`0x80`),
the paused player cell (`DIV-117`), and the `Pausing...` row. The title board is
skipped when board 0 has moving stats (`DIV-065`). The title speed-slider labels
(DIV-154) and board-edge `E_LINE` glyphs (DIV-155) were fixed under ADR 0049, so
those cells are now compared exactly.

Previously recorded DOS-oracle results and limitations are summarized in
ADR 0048 and the verification gaps in `docs/divergences.md`. The corpus and raw
captures are local-only and are not part of this repository.

DIV-154 (title speed-slider labels) and DIV-155 (board-edge `E_LINE` glyph) were
fixed on 2026-11-15 under ADR 0049; the ignored DOS oracle test now compares
those cells exactly and reports `46 world(s) compared; P1 0, P2 0, P3 8162`.

Assets stay untracked: DOS ZZT, worlds, per-world run directories, and B800
dumps live under `test-worlds/dos/`, `extras/differential/build/dos-run/`, and
`extras/differential/dumps/dos/`. The driver, config template, wrappers, test,
and docs are committed.

### Deterministic ZZT.EXE oracle (`dbxdebug`)

`extras/differential/dbx_oracle.py` is the optional next step beyond the MCP
oracle: it drives the original `ZZT.EXE` 3.2 through
`lokkju/dosbox-x-remotedebug` (branch `remotedebug`) and `dbxdebug`, so it can
break on a code address, pin `RandSeed`/`CurrentTick`, step one game cycle at a
time, and read `Board`/`World` memory with `read_bulk`. The MCP oracle above
cannot do any of those (the 2026.10.01 Windows build crashes on `BREAK`), which
is why RNG-heavy worlds are excluded from its corpus.

`ZZT.EXE` ships no symbol map, so the driver is calibration-driven:
`calibrate` dumps the registers, the 64 KB `DS`, and the text screen at a stable
point; `dbxconfig/addresses.example.json` documents the `CS`-relative
`cycle_break` and the `DS`-relative `rand_seed`/`current_tick`/`board`/`world`
offsets that must be filled in once. The `run` command then replays a probe
script (keys, cycle waits, RNG pin, screen captures) deterministically, and
`compare` diffs captures with the same normalization as `tests/harness/dos.rs`.
Prerequisites and usage are in `extras/differential/README.md`. The driver and
example config are committed; the emulator, ZZT files, worlds, and captures stay
untracked.

### Trace schema

Traces are JSON under `tests/fixtures/traces/`. `tick` is the starting logical
engine tick; `player` is an optional test-only setup position; each checkpoint
lists comparison regions and committed region hashes (SHA-256 over the
`(character, attribute)` bytes). The hashes are port-side goldens verified
against the oracle for the four DEMO traces:

```json
{
  "name": "demo-title-move",
  "world": "DEMO.ZZT",
  "board": 0,
  "seed": 12345,
  "tick": 0,
  "speed": 4,
  "player": [46, 17],
  "events": [{"tick": 1, "key": "Right"}],
  "checkpoints": [
    {
      "tick": 1,
      "regions": ["board", "sidebar"],
      "expected": {"board": "<sha256>", "sidebar": "<sha256>"}
    }
  ]
}
```

Regions are `board`, `sidebar`, `message`, `text_window`, `monitor`, and `menu`.
A checkpoint may also request a canonical state dump:

```json
{"tick": 1, "regions": ["board"], "state": true,
 "expected": {"board": "<sha256>", "state": "<sha256>"}}
```

`tests/trace_replay.rs` replays the committed traces in normal `cargo test`;
`tests/differential.rs` compares them with the oracle when it is available.
`tests/fixtures/traces/rng-lion.json` is the RNG-driven trace over the synthetic
`tests/fixtures/RNG.ZZT`.

## Maintenance

- Refresh `test-worlds/basetest.zzt` from the Museum download when needed; it is
  excluded from git like the other licensed worlds.
- Re-check the Roton test tree when its suite changes; port only ZZT-relevant
  scenarios and keep the Roton test name plus the reference symbol in the
  comment.
- Treat the Museum articles as reading material for glitch investigations, not
  as behavioral authority over the Reconstruction of ZZT.
