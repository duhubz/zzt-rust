# Documentation

Technical and contributor documentation for **zzt-port**.

## Core guides

- [`architecture.md`](architecture.md) — Components, module layout, data flow, and constraints.
- [`style.md`](style.md) — Rust conventions, testing, and documentation expectations.
- [`gotchas.md`](gotchas.md) — Durable ZZT 3.2 implementation traps and platform notes.

## Fidelity and verification

- [`reference-coverage.md`](reference-coverage.md) — Mapping from Reconstruction routines to port symbols and test citations.
- [`divergences.md`](divergences.md) — Known fidelity differences and their status.
- [`fidelity-decisions.md`](fidelity-decisions.md) — Rationale for safety, platform, format, input, and numerical decisions.
- [`spec/reference-resources.md`](spec/reference-resources.md) — External conformance resources and oracle notes.

## Technical specifications

- [`spec/world-format.md`](spec/world-format.md) — `.ZZT`, `.SAV`, and `.BRD` layouts and round-trip rules.
- [`spec/elements.md`](spec/elements.md) — Board elements, ticks, touches, and rendering.
- [`spec/oop.md`](spec/oop.md) — ZZT-OOP grammar, commands, conditions, and runtime semantics.
- [`spec/editor-fidelity.md`](spec/editor-fidelity.md) — Editor screen matrix and reference behavior.
- [`spec/title-screen-fidelity.md`](spec/title-screen-fidelity.md) — Title and monitor behavior.
- [`spec/phase-b.md`](spec/phase-b.md) — Current trace-state fixture and state-dump notes.
- [`spec/mutation-triage.md`](spec/mutation-triage.md) — Reference-cited regression-test conventions.

## Architecture decisions

[`adr/`](adr/) contains the durable decisions governing architecture, APIs, file compatibility, timing, rendering, audio, frontends, and bundled release assets (ADRs 0001–0073).
