# Mutation-informed regression tests

Mutation testing is a supplementary way to find behavior that lacks a strong
regression test. The committed tests are organized around observable behavior,
not around a live mutation queue.

For reference-derived behavior, tests should cite the relevant routine and
source lines, assert observable results, and keep expectations independent of
the production helper under test. See the [style guide](../style.md) for the
full testing conventions. Existing mutation-focused test modules live beside
their production code or under `tests/`; their assertions remain pinned to the
reference implementation.
