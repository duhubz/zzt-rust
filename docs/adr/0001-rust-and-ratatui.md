# 0001 — Use Rust and Cargo; plan ratatui for the TUI

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
ZZT is a DOS-era tile game with a 60x25 board rendered in an 80x25 terminal, a
binary world format, and a custom scripting language. The port must run on
Windows, macOS, and Linux with a terminal UI and stay faithful to ZZT 3.2
behavior. The engine is not performance-bound; compatibility and correctness
dominate.

## Decision
Implement the port in Rust (stable, 2024 edition) with Cargo. Plan to use
`ratatui` with `crossterm` for the terminal frontend; add them to `Cargo.toml`
when the TUI milestone begins so the initial scaffold stays dependency-free.
Organize the crate by domain: `engine`, `world`, `oop`, `tui`, and `editor`.

## Consequences
- Memory safety and strong typing help with binary parsing and state machines.
- Cargo provides reproducible builds and one gate for fmt, clippy, check, test, and build.
- Rust has a steeper learning curve than TypeScript or Python; contributions need Rust familiarity.
- `ratatui`/`crossterm` keep rendering cross-platform, but they are added with the TUI; sound and low-level timing need small adapters.
- Follow-up: add dependencies incrementally and keep `Cargo.lock` committed.

## Alternatives considered
- TypeScript + Node — fast iteration and easy TUI, but weaker binary parsing and distribution.
- Go — simple builds and distribution, but a smaller TUI/parsing ecosystem.
- Python — fastest prototyping, but the weakest distribution and long-run performance.
