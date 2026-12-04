# 0073 — Bundle sample and shareware TOWN assets in native releases

- Status: accepted
- Date: 2026-12-04
- Owners: zzt-port contributors

## Context

Native release archives need a ready-to-play world and the optional help
resources used by the title, editor, and gameplay screens. Without a startup
world, the port intentionally falls back to a blank `WorldCreate` world.

The MIT-licensed Reconstruction distribution provides `DEMO.ZZT`, `ZZT.DAT`,
and the help files in `DOC/`. The maintainer has confirmed distribution rights
for the shareware `TOWN.ZZT` world and its `TOWN.HI` score table.

## Decision

- Package unmodified `TOWN.ZZT` and `TOWN.HI` from the supplied ZZT 3.2 package.
- Package `ZZT.DAT` from `RecOfZZT.zip` and `DEMO.ZZT` plus `DOC/*.HLP` from
  the pinned Reconstruction snapshot; their MIT notice and Epic attribution
  are included in `NOTICE`.
- Do not package the original DOS executable, registered-only worlds, or the
  original `zzt.zip` archive in the platform-specific app archives. The
  user-supplied archives remain local and ignored.

## Consequences

- The native release starts on the bundled Town world by default; `DEMO.ZZT` is
  available as a second sample via `zzt-port DEMO.ZZT`.
- `TOWN.HI` supplies the initial high-score table and may be updated by the app.
- Original ZZT and Reconstruction assets remain byte-for-byte unchanged.
