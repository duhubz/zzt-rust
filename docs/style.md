# Style guide

## Language and runtime
- Rust stable (1.88+), 2024 edition; targets Windows, macOS, and Linux.
- Cargo is the package manager. Commit `Cargo.lock` because this is an application.

## Formatting
- `cargo fmt` with default rustfmt settings; add no custom config without an ADR.
- Keep imports sorted by rustfmt; prefer grouped `use` statements.
- Keep vendored reference sources under `reference/` untouched; they are not Rust and are excluded from format and lint gates.

## Naming
- Modules, files, functions, and variables: `snake_case`.
- Types and traits: `CamelCase`; constants and statics: `SCREAMING_SNAKE_CASE`.
- Organize code by domain (`engine`, `world`, `oop`, `tui`, `editor`).
- Unit tests in `#[cfg(test)]` modules beside the code; integration tests in `tests/*.rs`.

## Errors and logging
- Library code returns `Result<T, E>` with typed errors; reserve `panic!` for unreachable states.
- The binary may use a top-level error type and print actionable messages to stderr.
- Never log secrets, tokens, credentials, or personal data. No runtime telemetry.

## Tests
- `cargo test` must pass; cover `.ZZT` parser round-trips and edge cases plus ZZT-OOP behavior before merging.
- Use small committed `.ZZT` fixtures under `tests/fixtures/`; keep tests deterministic.
- When behavior is derived from the reference, add a test that pins it and cite the reference file/symbol in a comment. Every behavior test needs a reference or ADR citation.
- Do not restate constants or constructor defaults in a test; pin observable behavior instead. IDs and defaults belong in the coverage ledger or ADR.
- Do not derive the expected value with the same production helper under test (for example, comparing `SoundPattern::from_bytes` output to itself). Build the expectation independently in the test.
- Mock only external boundaries (audio device, filesystem, terminal). Do not reimplement production semantics in a mock and then assert the mock's behavior.
- Integration tests cover cross-layer flows; test logic in the unit module beside the code. Share fixture builders under `tests/common/` instead of copying them.
- Prefer observable state (tiles, messages, files, rendered cells) over private fields where practical.
- Golden or hash tests must state whether they are reference/oracle output or port-side goldens, and document how to regenerate them.
- Split a `#[cfg(test)]` module by domain when it outgrows its file; keep production files readable.

## Documentation
- Update `docs/architecture.md` for structural changes and keep contributor-facing guidance accurate.
- Add an ADR under `docs/adr/` for public APIs, file-format changes, core dependencies, or licensing changes.
- Keep durable implementation traps in `docs/gotchas.md`; record lasting architectural decisions in `docs/adr/`.
