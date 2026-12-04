# Bundled runtime resources

## Reconstruction resources (MIT)

- `ZZT.DAT` is copied byte-for-byte from the `RecOfZZT.zip` distribution of The
  Reconstruction of ZZT. It provides the About, Editor, Game, and other help
  resources used by the native release archives. SHA-256:
  `d500fbedbde8ad6081a611912db777c5645908f135f53782879267f61bb37293`.
- `DEMO.ZZT` is the official demonstration world from the pinned Reconstruction
  snapshot at `reference/reconstruction-of-zzt/RES/DEMO.ZZT`. Release workflows
  copy it directly into each native archive. The individual `.HLP` files from
  `reference/reconstruction-of-zzt/DOC/` are included as plain-file fallbacks.

The MIT license and Epic attribution for these Reconstruction resources are
included in the repository `NOTICE`.

## TOWN shareware resources

`TOWN.ZZT` and `TOWN.HI` are copied byte-for-byte from the user-supplied ZZT 3.2
package. The maintainer has confirmed distribution rights for these shareware
assets; copyright remains with Epic MegaGames. SHA-256 hashes:

- `TOWN.ZZT`: `6c016ccf16c671365ff24ac69319d5eddf4d8868228f60ae02c65d645526ea59`
- `TOWN.HI`: `9bce0130cd4104bede816bf05675242e8e63c33f08d6656f616396d0dcbbdf6f`

The original `zzt.zip` archive and DOS executable are not included in the app
packages. Registered-only worlds other than the shareware TOWN are also omitted.
