# Bundled runtime resources

- `ZZT.DAT` is copied byte-for-byte from the `RecOfZZT.zip` distribution of The
  Reconstruction of ZZT. It provides the About, Editor, Game, and other help
  resources used by the native release archives. SHA-256:
  `d500fbedbde8ad6081a611912db777c5645908f135f53782879267f61bb37293`.
- `DEMO.ZZT` is the official demonstration world from the pinned Reconstruction
  snapshot at `reference/reconstruction-of-zzt/RES/DEMO.ZZT`. Release workflows
  copy it directly into each native archive. The individual `.HLP` files from
  `reference/reconstruction-of-zzt/DOC/` are included as plain-file fallbacks.

These resources are MIT-licensed; the license and Epic attribution are included
in the repository `NOTICE`.

The original registered ZZT package in `zzt.zip` is not extracted or included in
these app packages.
