# 0017 — Startup configuration and the default world

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
The port required an explicit world path and printed a usage error with no
arguments. ZZT 3.2 always runs `GameConfigure` before parsing arguments: it reads
`zzt.cfg`, defaults `StartupWorldFileName` to `TOWN`, lets the config file
override the world, and disables the editor when the world name starts with `*`
(`SRC/ZZT.PAS:55-127`, `150`, `154-155`). The title loop loads that world with
`WorldLoad(name, '.ZZT', true)` (`SRC/GAME.PAS:1490-1494`). DOS filenames are
case-insensitive, so the reference finds `town.zzt` for `TOWN` (`GAME.PAS:844-855`).

## Decision
- Add a terminal-free `startup` module with `StartupConfig` and two operations:
  - `load(dir)` reads `zzt.cfg` case-insensitively, ignoring an absent or
    unreadable file like the reference `IOResult` check. The first line is the
    world (a leading `*` disables the editor) and the second is the registration
    name; an empty world line falls back to `TOWN`.
  - `resolve_world(dir, config)` matches `<stem>.ZZT` case-insensitively and
    returns a typed `WorldNotFound` error when absent. A path-bearing configured
    name resolves beside that path, since `WorldLoad` concatenates the name and
    `.ZZT` and opens it relative to the working directory (`GAME.PAS:711`).
- Accept CRLF, LF, and CR line endings, strip a UTF-8 BOM, and trim surrounding
  ASCII whitespace. This is a robustness divergence from the reference's
  verbatim `Readln`.
- Append `.ZZT` unconditionally, matching the reference (`GAME.PAS:711`). A
  configured `TOWN.ZZT` therefore resolves `TOWN.ZZT.ZZT`, not `TOWN.ZZT`
  (DIV-059, P4.8).
- Follow symlinked config and world files; startup files are not confined to the
  working directory.
- Sanitize control characters in the `WorldNotFound` name and directory (and
  the `ReadDir` directory) when constructing errors, so a crafted `zzt.cfg`
  cannot inject terminal escape sequences. This stores those fields as
  sanitized `String`s instead of `PathBuf`s, a small breaking change to the
  public `StartupError` enum so any consumer printing it is safe.
- Run config loading for every launch, like `GameConfigure` before
  `ParseArguments`: an explicit path still overrides the configured world, but
  the editor gate applies to the menu.
- Resolve an explicit command-line world name like `ParseArguments`/`WorldLoad`:
  strip a trailing three-character extension (`ZZT.PAS:47-50`) and resolve
  `<stem>.ZZT` case-insensitively (`GAME.PAS:711`), so `zzt-port DEMO` loads
  `DEMO.ZZT`. `.SAV` arguments still resume directly as a port extension.
- Thread `editor_enabled` into `TitleMenu` through a setter; `can_edit()` and
  the `E` handler honor it, so the command is hidden and reports
  `The editor is disabled` (`GAME.PAS:1478-1481`, `1650-1654`).
- Add additive TUI entry points (`run_world_with_editor`,
  `run_world_playing_with_editor`); the existing `run_world` and
  `run_world_playing` keep their signatures and enable the editor.
- Keep `--edit` available as an explicit port extension even when `zzt.cfg`
  disables the menu editor.
- Do not implement `WorldCreate` for a missing startup world. The reference
  creates an empty world (`GAME.PAS:1493`); the port reports an actionable error
  because world creation is not part of the current engine/editor API.
- Defer the interactive configuration screen, sound configuration, the order
  form/registration message, and the `/T`/`/R` switches. `ResetConfig` is an
  unused remnant in the reference (`GAMEVARS.PAS:211`), and input/video hardware
  configuration has no modern equivalent.

## Consequences
- `zzt-port` with no arguments opens the menu on `TOWN.ZZT` or the world named in
  `zzt.cfg`; explicit names such as `DEMO` resolve `DEMO.ZZT`, matching the
  reference command-line behavior. Because the append is unconditional, an
  existing `zzt.cfg` that names `TOWN.ZZT` must be changed to `TOWN` to load
  `TOWN.ZZT` (DIV-059).
- A `*` prefix in `zzt.cfg` hides the editor command; the config registration
  name is parsed and retained for a future banner but is not displayed.
- Startup resolution is deterministic and testable without a terminal.
- Missing startup worlds fail with a clear message and a non-zero exit instead
  of silently creating a world.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Require an explicit path forever — rejected because it diverges from the
  reference startup experience and the project goal of running existing worlds.
- Resolve the world with the OS path lookup only — rejected because Linux and
  macOS filesystems are case-sensitive while DOS worlds commonly use uppercase
  names.
- Accept a configured `.ZZT` extension — removed in P4.8: it was a port
  tolerance that made `TOWN.ZZT` resolve differently from the reference's
  unconditional append (`GAME.PAS:711`, DIV-059).
- Create an empty world when `TOWN.ZZT` is missing — rejected for now because the
  port has no `WorldCreate` equivalent and silently starting an empty editor
  world would hide a missing-file error.
- Change `TitleMenu::new` to take the editor flag — rejected to avoid breaking
  existing callers and tests; a setter keeps the change additive.
