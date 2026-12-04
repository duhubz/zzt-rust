# 0059 - Asset lookup current-directory compatibility fallback

## Status

Accepted 2026-11-18 under the DIV parity plan's 2026-11-17 pre-approval.
Implements P6.2 (DIV-018, DIV-048). Both rows are `CLOSED`: the DOS
current-directory location is reachable, and the beside-world location remains
the port's preferred order as the pre-approved compatibility policy. This is a
lookup-order fallback, not a second mode.

## Context

`TextWindowOpenFile` resolves every in-game resource from the DOS current
directory. `ResourceDataFileName` is the bare `'ZZT.DAT'` set at startup
(`SRC/ZZT.PAS:151`), and the plain-file path is `Assign(tf, filename)` followed
by `Reset(tf)` (`SRC/TXTWIND.PAS:561-569`). The container is read first; a
matching entry wins over a plain file (`SRC/TXTWIND.PAS:544-570`). The same
routine serves help windows, `!-file` links, the startup About, and the editor
help (`SRC/GAME.PAS:1411-1414`, `SRC/EDITOR.PAS:896-898`).

The port resolves those resources beside the loaded world through
`zztdat::load_resource` (`src/zztdat.rs`) and `fsutil::asset_directory`
(`src/fsutil.rs`). A world that ships its assets in its own directory works, but
a world that expects `ZZT.DAT` or an `!-file` asset in the DOS working directory
could not find it. P6.1 classified DIV-018/DIV-048 as `FALLBACK` rows: the DOS
location should stay reachable without branching the loader.

## Decision

- Add `fsutil::asset_directories(world_path, working_directory)`, returning the
  world's asset directory first and the working directory second. A world that
  already lives in the working directory is searched once.
- `zztdat::load_resource` keeps its signature and delegates to
  `load_resource_in(world_path, Path::new("."), ...)`; the latter takes the
  working directory as an injectable parameter so tests can pin the fallback
  without changing the process working directory.
- Lookup order: `ZZT.DAT` beside the world, then `ZZT.DAT` in the working
  directory, then a plain file beside the world, then a plain file in the
  working directory. This preserves the reference DAT-before-plain priority
  (`SRC/TXTWIND.PAS:544-570`) while keeping the beside-world location first.
- `*`-prefixed names still skip the container (`SRC/TXTWIND.PAS:535-540`) and
  use the same plain-file order.
- A matching container entry remains authoritative for that name: an unreadable
  entry yields no lines and does not fall back to a plain file
  (`SRC/TXTWIND.PAS:561-595`). A container without the entry falls through to
  the next container or plain file.
- An unreadable or non-regular plain candidate is treated as absent in that
  directory and the lookup continues; a directory or device cannot block the
  reader.
- Writes do not change. Saves, `.HI` files, and printed help stay beside the
  world (DIV-049/DIV-073 keep their own packets and policies).

## Consequences

- A world that keeps `ZZT.DAT`, `ABOUT.HLP`, `GAME.HLP`, `editor.hlp`, or an
  `!-file` asset in the working directory now finds it, matching the DOS
  location. When the same name exists in both directories, the beside-world
  copy wins; that ordering is the pre-approved compatibility policy, not a
  reference claim.
- Existing worlds and tests keep their beside-world behavior; no `.ZZT`,
  `.SAV`, `.HI`, CLI, or trace-hash change.
- The fallback reads only regular files and still ignores empty resources, so it
  adds no new write path or data-loss risk.
- DIV-018 and DIV-048 are `CLOSED`; the lookup-order policy is recorded in
  `docs/divergences.md`. DIV-072's case-insensitive matching note now covers the
  working-directory fallback too.

## Alternatives considered

- **Search the working directory first.** Rejected: it would let an unrelated
  working directory shadow a world's own assets, contradicting the plan's
  "beside-world default stays first" policy.
- **Add a global DOS-faithful mode.** Rejected by the plan: one code path, no
  second test matrix, and no accidental data loss.
- **Change the process working directory for tests.** Rejected: tests run in
  parallel, so an injectable working directory keeps them deterministic.
