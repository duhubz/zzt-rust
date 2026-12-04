# 0060 - `.SAV`/`.HI` load current-directory compatibility fallback

## Status

Accepted 2026-11-18 under the DIV parity plan's 2026-11-17 pre-approval.
Implements P6.3 (DIV-049). The row is `CLOSED`: `.SAV` and `.HI` reads try the
beside-world location first and then the DOS working-directory stand-in, while
writes stay beside the world. This is a lookup-order fallback, not a second
mode, and it does not change the `.SAV`/`.HI` byte layouts.

## Context

The reference builds saved-game and high-score file names from the loaded world
and reads them from the DOS current directory:

- `GameWorldLoad('.SAV')` scans `*.SAV` with `FindFirst('*' + extension, ...)`
  and loads the selection through `WorldLoad(entryName, '.SAV')`, whose
  `Assign(f, filename + extension)` resolves against the current directory
  (`SRC/GAME.PAS:844-855`, `866`, `711-712`, `1659-1665`).
- `HighScoresLoad` assigns `World.Info.Name + '.HI'` and reads it from the same
  current directory (`SRC/EDITOR.PAS:943-954`).
- Pressing `P` on a saved game reloads `WorldLoad(World.Info.Name, '.ZZT')`
  from the current directory (`SRC/GAME.PAS:1636-1637`, `711`).
- `GameWorldSave` and `HighScoresSave` write `<name>.SAV` and
  `<World.Info.Name>.HI` in the current directory
  (`SRC/GAME.PAS:775`, `SRC/EDITOR.PAS:961`).

The port resolves those files beside the loaded world (`tui::save_game`,
`tui::high_scores::high_score_path`), which keeps a world and its sidecars
together. A world whose `.SAV`/`.HI` files live in the DOS working directory
could not find them. P6.1 classified DIV-049 as a `FALLBACK` row: the DOS
location should stay reachable without branching the loader.

## Decision

- `tui::high_scores::high_score_load_paths(world_path, world_name,
  working_directory)` returns the beside-world `.HI` first and the same file
  name in the working directory second. A world that already lives in the
  working directory is searched once.
- `tui::high_scores::load_high_scores` loads the first candidate that exists.
  A candidate that exists but cannot be read yields the reference default table
  (empty names, score `-1`) instead of falling through, matching the reference's
  single `IOResult` check (`SRC/EDITOR.PAS:945-954`).
- `tui::menu::saved_game_entries` lists `*.SAV` beside the world first and falls
  back to the working-directory listing when the beside-world location has no
  saved games (`SRC/GAME.PAS:844-855`, `1659-1665`). The chosen entry keeps the
  path it was listed from, so the restore loads the right file.
- `tui::menu::world_zzt_path` resolves `<World.Info.Name>.ZZT` beside the saved
  game first, then in the working directory, keeping the existing case-
  insensitive extension match and `.HI`-style name sanitization
  (`SRC/GAME.PAS:1636-1637`, `844-855`).
- Production callers pass `Path::new(".")` as the DOS working-directory
  stand-in. The helpers take the directory as a parameter so tests can pin the
  fallback without changing the process working directory.
- Writes do not change: `saved_game_path` and `high_score_path` still resolve
  beside the world, so a session cannot write into an unrelated working
  directory. The `.SAV` and `.HI` byte layouts and the two-byte `.SAV` board
  lengths are unchanged.

## Consequences

- A world that keeps its saved games or high-score table in the working
  directory now finds them, matching the DOS location. When both directories
  have a candidate, the beside-world copy wins; that ordering is the
  pre-approved compatibility policy, not a reference claim.
- Existing worlds and tests keep their beside-world behavior. No `.ZZT`,
  `.SAV`, `.HI`, CLI, or trace-hash change.
- The fallback adds no new write path and no data-loss risk; a corrupt
  beside-world `.HI` stays authoritative and resets the table like the
  reference.
- DIV-049 is `CLOSED`; the rationale and test citations are recorded in
  `docs/divergences.md`.

## Alternatives considered

- **Read from the working directory first.** Rejected: an unrelated working
  directory could shadow a world's own saved games or high scores, contradicting
  the plan's "beside-world default stays first" policy.
- **Write to the working directory like DOS.** Rejected: it would let a session
  write into an unrelated directory and lose the world-sidecar pairing the port
  documents (DIV-049 keeps writes beside the world).
- **Add a global DOS-faithful mode.** Rejected by the plan: one code path, no
  second test matrix, and no accidental data loss.
- **Change the process working directory for tests.** Rejected: tests run in
  parallel, so an injectable working directory keeps them deterministic.
