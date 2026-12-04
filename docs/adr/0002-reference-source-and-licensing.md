# 0002 — Use The Reconstruction of ZZT as the reference and license the port MIT

- Status: accepted
- Date: 2026-11-03
- Owners: zzt-port contributors

## Context
The original ZZT source was lost. The Reconstruction of ZZT reverse-engineers ZZT
3.2 and builds byte-for-byte identically to the original executable. Faithfulness
requires a trustworthy behavioral reference. The Reconstruction is MIT-licensed,
with attribution to Epic MegaGames.

## Decision
Vendor a read-only snapshot of the Reconstruction (commit `ef32f440`) under
`reference/reconstruction-of-zzt/` and use it as the behavioral spec. License the
Rust port under MIT and include the upstream MIT notice plus Epic attribution in
`NOTICE`. Reimplement behavior in Rust rather than translating Pascal line-for-line.

## Consequences
- The reference is available offline and pinned for reproducible behavior checks.
- MIT compatibility lets us distribute the port and derivative work with attribution.
- Vendored code must stay read-only and is excluded from formatting, lint, and secret scans.
- Updating the snapshot requires a deliberate commit and a new ADR entry.

## Alternatives considered
- Git submodule — clean tree, but adds clone/init friction and a network dependency.
- Links only — no vendored code, but unreliable offline and easy to drift.
- Behavioral-reference-only licensing — safer for close translation, but leaves the port license undefined.
