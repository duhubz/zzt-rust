# Reference sources

## reconstruction-of-zzt

- Upstream: https://github.com/asiekierka/reconstruction-of-zzt
- Pinned commit: `ef32f440c07e5abe52b924e1ea6b0417f8f1ac6c` (2025-06-30)
- License: MIT; see `reconstruction-of-zzt/LICENSE.TXT`
- Contents: `SRC/` (Turbo Pascal engine source), `DOC/` (official help text),
  and `RES/DEMO.ZZT` (official demonstration world)
- Why: The original ZZT source was lost. The Reconstruction compiles
  byte-for-byte identically to ZZT 3.2, so it is the behavioral reference for
  this port.

## Rules

- Treat this tree as read-only; do not edit, format, or lint vendored files.
- Use it to confirm element IDs, board/world layout, ZZT-OOP semantics, timing,
  RNG, and edge cases.
- Cite the relevant file and symbol when a behavior is derived from the
  reference, both in code comments and in the test that pins it.
- Reimplement behavior in Rust; do not copy Pascal code line-for-line. See
  `NOTICE` for attribution.
- Keep this snapshot pinned. Update it deliberately and record the change in an
  ADR.
- Preserve upstream bytes: many DOS-era files use CRLF, and `.gitattributes`
  disables end-of-line normalization under `reference/`.

## External references

- [Wiki of ZZT](https://wiki.zzt.org/wiki/Main_Page) — technical documentation
  for the file format, elements, and ZZT-OOP. The
  [ZZT file format](https://wiki.zzt.org/wiki/ZZT_file_format) page is a useful
  cross-check. Content is CC BY-SA 4.0; cite or paraphrase rather than copying
  text into MIT-licensed files.
- [Museum of ZZT](https://museumofzzt.com/) — the main archive of ZZT worlds,
  tools, and articles. Useful for compatibility testing. Do not commit
  third-party worlds without checking their licensing; keep committed fixtures
  to the official `DEMO.ZZT` from the pinned Reconstruction unless permission is
  clear.

## Local compatibility worlds

Official ZZT v3.2 worlds can be downloaded from the Museum of ZZT:
<https://museumofzzt.com/zgames/z/zzt.zip>

Epic's 1997 ZZT license allows free distribution only as the complete,
unmodified package. Do not commit individual worlds. Extract them into
`test-worlds/` (gitignored) for local compatibility testing. `DEMO.ZZT` is
committed from the MIT-licensed Reconstruction and matches the Museum copy
(SHA-256 `B54610B5A52B125FA3083F38F6BEEC1CF2178655575FC0D60E999E2659253831`).

## Fixtures

`reconstruction-of-zzt/RES/DEMO.ZZT` is the official demonstration world and the
first compatibility fixture. Copy it into `tests/fixtures/` only if a test needs
a stable local copy; otherwise load it from this path.
