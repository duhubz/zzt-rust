# 0048 — DOS ZZT oracle automation and comparison policy

## Status

Accepted 2026-11-15 as verification-harness scaffolding for VG-001 Phase 2.
The pilot and full 46-world corpus are complete: 42 worlds captured and
compared with 0 P1, 0 unexplained P2, and 0 port panics; four worlds are
DOS-only P3 failures. The comparison found DIV-154 (title game-speed slider
labels) and DIV-155 (board-edge `E_LINE` glyph); both were fixed under ADR 0049
and accepted on 2026-11-15, both are `CLOSED`, and the ignored DOS oracle test
no longer normalizes them. Current differences are tracked in
`docs/divergences.md`; local run instructions are in
`extras/differential/README.md`.

## Context

VG-001 Phase 1 (ADR 0047) compares the port with an instrumented
Reconstruction-of-ZZT build. That oracle forces the seed and tick and dumps a
`VideoScreen` buffer, which is ideal for dynamic state comparison but is not
the shipped DOS executable. VG-001 Phase 2 adds the original DOS `ZZT.EXE` as a
screen-level oracle.

DOS ZZT seeds Turbo Pascal `Random` from the timer and starts `CurrentTick` at
`Random(100)`, so raw runs are not reproducible by default. DOS screen capture
also cannot use the Win32 `VideoScreen` path; the DOS build writes directly to
the VGA text buffer at `B800:0000`.

## Decision

1. **Use DOSBox-X, not plain DOSBox.** DOSBox-X 2026.10.01 or later provides a
   debugger, `MEMDUMPBIN` with a filename argument, and a line-oriented MCP
   control channel on `127.0.0.1:<mcp_server>`. Plain DOSBox lacks the control
   channel and the filename argument.
2. **Capture the guest text buffer directly.** The driver sends `BREAK`, runs
   `MEMDUMPBIN B800:0000 4000 <file>`, and resumes with `RUN`. This yields the
   exact 80x25 character/attribute bytes, not a screenshot or OCR result.
3. **Inject keys through the BIOS keyboard buffer.** The driver reads the
   head/tail pointers at `0040:001A`/`0040:001C`, writes the ASCII/scan-code
   pair at `0040:001E`, and advances the tail with the debugger `SM` command.
   `AUTOTYPE` remains a fallback.
4. **Synchronize on emulated time.** Checkpoints wait on the BIOS tick counter
   at `0040:006C`, not host wall-clock sleeps. The emulator uses fixed
   cycles/core and a fixed startup sequence.
5. **Compare static cells only.** The DOS timer seed and starting tick are not
   forced. A cell is static when two DOS captures separated by a few ticks
   agree; static cells are compared strictly with the port. Dynamic cells are
   P3 observations. If repeat runs do not agree on static cells, stop with a
   feasibility report.
6. **Compare the board region, not the menu.** The title checkpoint compares
   only the world's board 0 render; the port's menu-first startup is the
   deliberate `DIV-065` difference. The post-`P` checkpoint compares board and
   sidebar.
7. **Keep assets untracked.** DOS ZZT, `ZZT.DAT`, worlds, per-world run
   directories, and B800 dumps stay under `test-worlds/dos/` and
   `extras/differential/build|dumps/`. Commit only the driver, config,
   comparison test, docs, and results summary.
8. **No production fixes without approval.** A real divergence gets a `DIV-*`
   row with a reference citation; `src/` changes require explicit human
   approval and an ADR. P1 is a panic or data loss; P2 is a real static-screen
   divergence; P3 is a documented observation or DOS format limit.

## Alternatives considered

- **Patch the DOS executable to force the seed.** Rejected for this phase: it
  modifies the artifact under test and requires locating Turbo Pascal runtime
  internals in the binary. The static-cell policy gives useful coverage without
  patching.
- **Screenshot plus OCR.** Rejected: fragile, font-dependent, and loses exact
  attribute bytes.
- **A DOS TSR that dumps `B800`.** Rejected as the primary path: it requires
  writing and compiling a DOS program. It remains a fallback if the DOSBox-X
  MCP/debugger path is unavailable.
- **Use only the Reconstruction oracle.** Rejected: it does not exercise the
  actual DOS executable.

## Consequences

- The DOS oracle is a screen-level check, not a full dynamic-state oracle.
  Dynamic behavior remains covered by the Phase 1 Reconstruction traces and the
  engine tests.
- The comparison is robust to the timer seed but intentionally does not claim
  tick-by-tick DOS equality.
- DOSBox-X version, config, and MCP/debugger support become local prerequisites;
  the ignored test skips cleanly when dumps are absent.
- The driver and result summary are committed; licensed DOS assets and raw
  dumps are not.
