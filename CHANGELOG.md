# Changelog

All notable changes to `zzt-rust` are documented here. This project follows
[Semantic Versioning](https://semver.org/).

## [1.0.3] - 2026-12-10

### Added

- Packaged installs now fall back to the bundled `DEMO.ZZT` when the default
  `TOWN.ZZT` is missing, so a bare `zzt-rust` opens a playable world instead of a
  blank board (`DIV-249`, ADR 0074). A custom `zzt.cfg` world that is missing
  still opens the blank board, with a `stderr` note naming the missing file.
- `ZZT.DAT` and `*.HLP` resources now resolve from the executable's install
  directories (`<exe_dir>` and `../share/zzt-rust`) after the world and working
  directories, so `H` help and `!-file` links work for a world opened from
  anywhere (`DIV-250`, ADR 0074).
- Intel macOS (`x86_64-apple-darwin`) release archive alongside the existing
  Apple Silicon, Linux, and Windows archives.
- `flake.nix` for `nix run github:duhubz/zzt-rust` and `nix build`.

### Fixed

- Release CI now creates the cross-compile staging directory before packaging
  the Intel macOS archive.
- Debian `.deb` packaging accepts non-numeric `workflow_dispatch` refs (such as
  a branch name) instead of failing the dry run.

### Documentation

- ADR 0074, `DIV-249`/`DIV-250`, and README/packaging notes for the
  install-directory fallback.

**Full changelog:** <https://github.com/duhubz/zzt-rust/compare/v1.0.2...v1.0.3>

## [1.0.2] - 2026-12-09

### Fixed

- ALSA error-handler compatibility with Rust 1.88–1.98 (including Freedesktop
  SDK 25.08) and Debian `.deb` release uploads.

## [1.0.1] - 2026-12-09

### Added

- Linux freedesktop desktop entry, AppStream metadata, icons, and distribution
  packaging.

## [1.0.0] - 2026-12-09

### Added

- Initial release: full ZZT 3.2 gameplay, ZZT-OOP, world editor, native EGA
  window, terminal UI, and WebAssembly browser player.
