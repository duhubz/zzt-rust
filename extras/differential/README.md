# Differential verification

This directory contains optional tooling for comparing the port with two
behavioral oracles. The ordinary test suite and committed trace fixtures run
without these local-only assets.

## Instrumented Reconstruction oracle

The Free Pascal oracle is built from a generated copy of the vendored
Reconstruction sources. Build scripts copy `reference/reconstruction-of-zzt/SRC`
into the ignored `build/src/` directory, apply the hooks in `instrument.py`, and
compile `oracle.pas`. Never edit `reference/` in place.

Requirements: Free Pascal 3.2.2 and Python 3. Build with:

```powershell
powershell -ExecutionPolicy Bypass -File extras/differential/build-oracle.ps1
```

```sh
sh extras/differential/build-oracle.sh
```

Run an individual committed trace with:

```powershell
powershell -File extras/differential/run-trace.ps1 -Trace tests/fixtures/traces/demo-title-move.json
```

```sh
sh extras/differential/run-trace.sh tests/fixtures/traces/demo-title-move.json
```

The local comparison test is opt-in and skips when the oracle binary is absent:

```sh
cargo test --test differential -- --ignored --nocapture
```

The trace schema, replay hooks, and normalization policy are described in
[ADR 0047](../../docs/adr/0047-differential-trace-harness.md). The committed
traces are deterministic fixtures; generated binaries, sources, and dumps stay
untracked.

## Original DOS ZZT oracle

The DOS oracle uses DOSBox-X to launch the original ZZT 3.2 executable and
capture its text buffer. It is optional and local-only; do not add DOS ZZT or
third-party world collections to this repository. Set `ZZT_DOS_DIR` to a local
directory containing the required DOS files, then run a pilot or the ignored
comparison test:

```powershell
powershell -ExecutionPolicy Bypass -File extras/differential/run-dos-oracle.ps1 -Pilot
```

```sh
sh extras/differential/run-dos-oracle.sh --pilot
```

```sh
cargo test --test dos_oracle -- --ignored --nocapture
```

The DOS capture process and comparison policy are recorded in
[ADR 0048](../../docs/adr/0048-dos-oracle-automation.md). Local run directories
and captured screens are ignored; only synthetic fixtures and deterministic
trace data belong under `tests/fixtures/`.

## Play-memory calibration (stock DOSBox-X, no install)

`dump_play_memory.py` uses the **stock** DOSBox-X MCP debugger (the same
`MEMDUMPBIN`/`SM` channel `dos_oracle.py` uses) to boot ZZT 3.2 to paused play
and dump conventional memory (`0x00000..0x9FFFF`) at paused states. It then
prints candidate offsets for `Board`, `World.Info`, `CurrentTick`, and
`RandSeed` by matching the board/world name strings and the Turbo Pascal LCG.
This is the low-risk first step: it needs only the DOSBox-X you already run.

```sh
python3 extras/differential/dump_play_memory.py --dosbox /path/to/dosbox-x
python3 extras/differential/dump_play_memory.py --selftest
```

It writes `mem_a/b/c.bin`, `screen_a/b/c.txt`, and `report.json` under the
ignored `extras/differential/dumps/play_mem/`. Send the report (or the dumps)
back to fill `dbxconfig/addresses.json`. Only the per-cycle code address
(`cycle_break`) still needs a disassembly/debugger; the data offsets come from
this report.

## Deterministic ZZT.EXE oracle (`dbxdebug`)

`dbx_oracle.py` drives the original `ZZT.EXE` 3.2 through
[lokkju/dosbox-x-remotedebug](https://github.com/lokkju/dosbox-x-remotedebug)
(branch `remotedebug`) and the
[`dbxdebug`](https://github.com/lokkju/dbxdebug) Python package. Unlike the
MCP oracle above, it can break on a code address, pin `RandSeed`/`CurrentTick`,
step one game cycle at a time, and read `Board`/`World` memory in one
`read_bulk`. It is optional and local-only.

Requirements:

- the fork above built with the `gdbserver`/`qmpserver` subsystem, pointed at
  by `DBXDEBUG_DOSBOX`;
- `dbxdebug` from git (PyPI 0.2.1 lacks `DosboxSession`):
  `pip install "git+https://github.com/lokkju/dbxdebug.git"`;
- freeware ZZT 3.2 (`ZZT.EXE`, `ZZT.DAT`). The driver's `fetch` command downloads
  and sha256-verifies the exact 3.2 build into
  `extras/dos-save-check/work/zzt`, without needing DOSBox or Xvfb.

```sh
python3 extras/differential/dbx_oracle.py fetch
python3 extras/differential/dbx_oracle.py doctor
python3 extras/differential/dbx_oracle.py calibrate TOWN.ZZT --out extras/differential/dumps/dbx/cal
python3 extras/differential/dbx_oracle.py run TOWN.ZZT \
    --script extras/differential/dbxconfig/probe.example.script \
    --addresses extras/differential/dbxconfig/addresses.json \
    --out extras/differential/dumps/dbx/probe_dos
cargo run --example dbx_port_replay -- TOWN.ZZT \
    --script extras/differential/dbxconfig/probe.example.script \
    --out extras/differential/dumps/dbx/probe_port
python3 extras/differential/dbx_oracle.py compare-dir \
    extras/differential/dumps/dbx/probe_dos \
    extras/differential/dumps/dbx/probe_port
python3 extras/differential/dbx_oracle.py selftest
```

`--zzt-dir`, `--dosbox`, `--cycles`, `--addresses`, and `--verbose` follow the
subcommand. Probe scripts support `key <name>` (including `shift+<dir>`),
`pin <seed> <tick>`, `wait <n>`, `wait_pause`, `wait_window`, and
`capture <name>` (emitting `<name>.bin`, `<name>.txt`, and `<name>.state.json`
with `World.Info`, `Board` tiles/stats, `RandSeed`, `CurrentTick`, and
`GamePaused`).

`ZZT.EXE` ships no symbol map, so `addresses.json` (see
`dbxconfig/addresses.example.json`) must be calibrated once against the real
binary: `calibrate` dumps the registers, the 64 KB `DS`, and the text screen at
a stable point. `cycle_break` is a `CS`-relative per-cycle code offset; the
`rand_seed`/`current_tick`/`board`/`world` offsets are `DS`-relative. The
`compare` command applies the same normalization as `tests/harness/dos.rs`, so
captures can be diffed against the port directly. Dumps stay under the ignored
`extras/differential/dumps/`.

For genuine ZZT.EXE 3.2 the checked-in `dbxconfig/addresses.json` already
carries the measured `DS` offsets (`RandSeed` `0x046C`, `CurrentTick` `0x7408`,
`Board` `0x248A`, `World.Info` `0x4822`), derived from the stock-MCP capture.
`cycle_break` is left null: the driver scans conventional memory for the
`CurrentTick` increment/wrap signature (`A1 <off> 40 A3 <off> 81 3E <off>
A4 01`) and breaks at the live linear address, so it is independent of the
session's load address.
