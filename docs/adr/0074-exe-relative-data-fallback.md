# 0074 - Executable-relative data fallback for packaged installs

- Status: accepted
- Date: 2026-12-10
- Owners: zzt-port contributors

## Context

The reference `GameConfigure` reads `zzt.cfg` from the DOS current directory and
defaults the startup world to `TOWN` (`SRC/ZZT.PAS:67`, `150`). `WorldLoad`
resolves that name relative to the current directory and appends `.ZZT`
(`SRC/GAME.PAS:711`); a failed load calls `WorldCreate` and opens a blank board
(`SRC/GAME.PAS:1493`, ADR 0065). `TextWindowOpenFile` resolves `ZZT.DAT` and
plain `!-file` resources from the DOS current directory
(`SRC/TXTWIND.PAS:544-570`).

Distro packages cannot ship the shareware `TOWN.ZZT` (DFSG, Fedora, and Flathub
policy; ADR 0073), so a packaged install with no user files previously landed on
a blank board, and `H` silently did nothing because `ZZT.DAT`/`*.HLP` were only
searched beside the world and in the working directory. A desktop entry that
passes an absolute world path fixed the world but not the help files.

## Decision

- Compute executable-relative program data directories once from
  `current_exe()`:
  - `<exe_dir>` (release archives put the assets beside the binary), and
  - `<exe_dir>/../share/zzt-rust` (`/usr/bin` -> `/usr/share`, `/app/bin` ->
    `/app/share`, `$out/bin` -> `$out/share`).
- Canonicalize `current_exe()` before taking the parent, so a symlinked launcher
  resolves the real install prefix. Keep only existing directories and
  deduplicate them.
- Append those directories as the **last** resource lookup step, after the
  beside-world and working-directory locations (DIV-250). `.SAV` enumeration and
  `.HI`/world-reload lookup stay user-content-only (DIV-049, ADR 0060).
- For the no-argument launch only, when the configured world is the default
  `TOWN` and it is missing, start the bundled `DEMO.ZZT` from those directories
  (DIV-249). Print a one-line `stderr` note naming the missing world and the
  file used.
- A custom `zzt.cfg` world that is missing still uses the blank `WorldCreate`
  board, with a `stderr` note, so a typo is never silently replaced by the demo.
  `--edit`, `--play`, `--board`, and explicit world paths keep their current
  behavior.

Local files keep the existing precedence: a `zzt.cfg`, `TOWN.ZZT`, or
`ZZT.DAT`/`*.HLP` beside the world or in the working directory always wins.

## Consequences

- A packaged install with no user files opens a playable world (`DEMO.ZZT`)
  instead of a blank board, and `H`/`!-file` help works for a world opened from
  anywhere.
- Release archives behave as before: `TOWN.ZZT` in their own folder (or the
  working directory) still wins; the new directories only fill the gaps.
- The lookup stays read-only and only reads regular files, so it adds no write
  path or data-loss risk.
- The wasm browser player is unchanged: `fsutil`/`zztdat` are desktop-only and
  the web frontend loads worlds from bytes.
- Recorded as DIV-249 and DIV-250 (`PLATFORM`) in `docs/divergences.md`.

## Alternatives considered

- **Per-package wrappers.** Duplicates shell logic across deb, Flatpak, and Nix,
  and fixes the world but not the help files. The existing Nix wrapper is
  removed once this lands.
- **Do nothing and document it.** Leaves the primary "open a downloaded world"
  flow with dead help keys.
- **Auto-load any `*.ZZT` alphabetically.** Unpredictable in multi-world
  folders, masks missing configured worlds, and scans the home directory when
  the packaged launcher's working directory is `$HOME`.
- **Auto-load when exactly one `*.ZZT` exists.** Still guesses; the bundled-demo
  rule is deterministic and an explicit path already covers the single-world
  case.
- **Bundle `TOWN.ZZT`.** Legally permitted but rejected by distro policy.
- **A `ZZT_RUST_DATA_DIR` environment variable.** Adds configuration surface;
  executable-relative discovery needs no setup and can be added later as an
  override.
