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
