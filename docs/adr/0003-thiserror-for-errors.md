# 0003 — Use thiserror for typed library errors

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
The `world` module exposes a `WorldError` enum with structured variants for
malformed input. It currently implements `Display` and `std::error::Error` by
hand. More modules (engine, ZZT-OOP, TUI) will add their own error types, and
hand-written boilerplate is easy to drift from the variants and messages.

## Decision
Use `thiserror` to derive `std::error::Error` and `Display` on library error
enums. Keep error variants typed and specific (for example
`InvalidSharedData { stat, target }`) rather than collapsing failures into
strings. Add the dependency when the first error enum needs it; keep
`Cargo.lock` committed.

## Consequences
- Error variants and messages stay in one place, reducing boilerplate and drift.
- Library errors remain matchable by callers and compose with `?`.
- `thiserror` is a compile-time dependency; it does not add runtime behavior.
- The binary can still add context or convert to a top-level error type later.

## Alternatives considered
- Hand-written `Display`/`Error` — no dependency, but repetitive and easy to get wrong as variants grow.
- `anyhow` — convenient for applications, but erases the typed variants library callers need.
- Custom derive macros — unnecessary maintenance for a solved problem.
