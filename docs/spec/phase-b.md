# Trace and state-dump fixtures

This page documents the current trace-replay support used by the regression
tests. The historical implementation checklist is not part of the public
snapshot; durable harness decisions are recorded in
[ADR 0047](../adr/0047-differential-trace-harness.md).

## Trace fixtures

Committed JSON scenarios live in `tests/fixtures/traces/`, with the scenario
matrix in `tests/fixtures/trace-matrix.json`. The replay harness in
`tests/harness/` applies inputs to the engine and captures selected checkpoints.
The fixtures are port-side test data; oracle comparisons are optional and run
only when the local Reconstruction or DOS oracle assets are available.

## Canonical state dump

When a trace requests a state checkpoint, `tests/harness/state.rs` emits a
versioned, line-oriented representation for deterministic comparison. It
records observable board, stat/program, world/board metadata, RNG, tick/time,
and player-character state. Sound output is diagnostic rather than part of the
state comparison. Keep the serializer, trace fixtures, and their expected
values in sync when changing this test-support format.

These test dumps are not a user save format. `.ZZT` and `.SAV` compatibility is
documented in [`world-format.md`](world-format.md).
